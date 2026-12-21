//! Normalize Linux gamepad events to XRack's positional buttons and axes.
#[cfg(target_os = "linux")]
mod evdev;

#[cfg(target_os = "linux")]
pub(crate) use evdev::Monitor;

use xrack_runtime::{GamepadEvent, Vector3D};

const BUTTONS: [u16; 16] = [
    0x130, 0x131, 0x134, 0x133, 0x136, 0x137, 0x13d, 0x13e, 0x13b, 0x13a, 0x220, 0x221, 0x222,
    0x223, 0x138, 0x139,
];

const LEFT_X: usize = 0;
const LEFT_Y: usize = 1;
const LEFT_Z: usize = 2;
const RIGHT_X: usize = 3;
const RIGHT_Y: usize = 4;
const RIGHT_Z: usize = 5;
const GAS: usize = 9;
const BRAKE: usize = 10;
const HAT_X: usize = 16;
const HAT_Y: usize = 17;
const UPPER_RIGHT: usize = 18;
const UPPER_LEFT: usize = 19;
const LOWER_RIGHT: usize = 20;
const LOWER_LEFT: usize = 21;
const AXIS_SLOTS: usize = LOWER_LEFT + 1;
const TRACKED_AXES: [usize; 14] = [
    LEFT_X,
    LEFT_Y,
    LEFT_Z,
    RIGHT_X,
    RIGHT_Y,
    RIGHT_Z,
    GAS,
    BRAKE,
    HAT_X,
    HAT_Y,
    UPPER_RIGHT,
    UPPER_LEFT,
    LOWER_RIGHT,
    LOWER_LEFT,
];

const SYN: u16 = 0;
const KEY: u16 = 1;
const ABS: u16 = 3;
const REPORT: u16 = 0;
const DROPPED: u16 = 3;
const EVENT_HEADER: usize = 2 * size_of::<std::ffi::c_long>();
const EVENT_BYTES: usize = EVENT_HEADER + 8;

fn accepts_device(has_key: impl Fn(u16) -> bool, has_axis: impl Fn(usize) -> bool) -> bool {
    let has_face_button = BUTTONS[..4].iter().copied().any(&has_key);
    let has_directions = has_axis(LEFT_X) && has_axis(LEFT_Y)
        || has_axis(HAT_X) && has_axis(HAT_Y)
        || BUTTONS[10..14].iter().copied().any(has_key);
    has_face_button && has_directions
}

#[derive(Clone, Copy)]
struct Axis {
    min: i32,
    max: i32,
    value: i32,
}

impl Axis {
    fn new(min: i32, max: i32, value: i32) -> Option<Self> {
        (min < max).then_some(Self { min, max, value })
    }

    fn centered(self) -> f64 {
        let (min, max) = (i64::from(self.min), i64::from(self.max));
        let center = if min < 0 && max > 0 {
            0
        } else {
            min + (max - min + 1) / 2
        };
        let delta = i64::from(self.value.clamp(self.min, self.max)) - center;
        let span = if delta < 0 {
            center - min
        } else {
            max - center
        };
        delta as f64 / span.max(1) as f64
    }

    fn pressure(self) -> f64 {
        let min = f64::from(self.min);
        (f64::from(self.value.clamp(self.min, self.max)) - min) / (f64::from(self.max) - min)
    }
}

#[derive(Default)]
struct PadState {
    buttons: i64,
    axes: [Option<Axis>; AXIS_SLOTS],
}

impl PadState {
    fn button(&mut self, code: u16, pressed: bool) {
        if let Some(bit) = BUTTONS.iter().position(|native| *native == code) {
            let flag = 1 << bit;
            if pressed {
                self.buttons |= flag;
            } else {
                self.buttons &= !flag;
            }
        }
    }

    fn snapshot(&self, device: i64) -> GamepadEvent {
        let axis = |index: usize| self.axes[index].map_or(0.0, Axis::centered);
        let trigger = |indices: [usize; 3], flag: i64| {
            indices
                .into_iter()
                .find_map(|index| self.axes[index])
                .map_or(
                    if self.buttons & flag != 0 { 1.0 } else { 0.0 },
                    Axis::pressure,
                )
        };
        let left_trigger = trigger([LOWER_LEFT, LEFT_Z, BRAKE], 1 << 14);
        let right_trigger = trigger([LOWER_RIGHT, RIGHT_Z, GAS], 1 << 15);
        let pressed_axis =
            |index: usize| self.axes[index].is_some_and(|axis| axis.pressure() > 30.0 / 255.0);
        let mut buttons = self.buttons;
        for (down, bit) in [
            (pressed_axis(UPPER_LEFT), 4),
            (pressed_axis(UPPER_RIGHT), 5),
            (axis(HAT_Y) < 0.0, 10),
            (axis(HAT_Y) > 0.0, 11),
            (axis(HAT_X) < 0.0, 12),
            (axis(HAT_X) > 0.0, 13),
            (left_trigger > 30.0 / 255.0, 14),
            (right_trigger > 30.0 / 255.0, 15),
        ] {
            if down {
                buttons |= 1 << bit;
            }
        }
        GamepadEvent {
            device,
            connected: true,
            left_stick: Vector3D::new(axis(LEFT_X), axis(LEFT_Y), 0.0),
            right_stick: Vector3D::new(axis(RIGHT_X), axis(RIGHT_Y), 0.0),
            buttons,
            left_trigger,
            right_trigger,
        }
    }
}

#[derive(Clone, Copy)]
struct Event {
    kind: u16,
    code: u16,
    value: i32,
}

fn decode_event(bytes: &[u8]) -> Option<Event> {
    let fields = bytes.get(EVENT_HEADER..)?;
    if fields.len() != 8 {
        return None;
    }
    Some(Event {
        kind: u16::from_ne_bytes([fields[0], fields[1]]),
        code: u16::from_ne_bytes([fields[2], fields[3]]),
        value: i32::from_ne_bytes([fields[4], fields[5], fields[6], fields[7]]),
    })
}

#[derive(Default)]
enum Sync {
    #[default]
    InOrder,
    WaitingForReport,
    Draining,
}

struct Decoder {
    state: PadState,
    current: GamepadEvent,
    sync: Sync,
}

impl Decoder {
    fn new(device: i64, state: PadState) -> Self {
        let current = state.snapshot(device);
        Self {
            state,
            current,
            sync: Sync::InOrder,
        }
    }

    fn apply(&mut self, event: Event) -> Option<GamepadEvent> {
        match (&self.sync, event.kind, event.code) {
            (Sync::Draining, _, _) => {}
            (Sync::WaitingForReport, SYN, REPORT) => self.sync = Sync::Draining,
            (Sync::WaitingForReport, _, _) => {}
            (Sync::InOrder, SYN, DROPPED) => self.sync = Sync::WaitingForReport,
            (Sync::InOrder, SYN, REPORT) => return self.publish(),
            (Sync::InOrder, KEY, _) => self.state.button(event.code, event.value != 0),
            (Sync::InOrder, ABS, code) => {
                if let Some(Some(axis)) = self.state.axes.get_mut(usize::from(code)) {
                    axis.value = event.value;
                }
            }
            _ => {}
        }
        None
    }

    fn publish(&mut self) -> Option<GamepadEvent> {
        let snapshot = self.state.snapshot(self.current.device);
        (std::mem::replace(&mut self.current, snapshot) != snapshot).then_some(snapshot)
    }

    fn needs_resync(&self) -> bool {
        matches!(self.sync, Sync::Draining)
    }

    fn resync(&mut self, state: PadState) -> Option<GamepadEvent> {
        self.state = state;
        self.sync = Sync::InOrder;
        self.publish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: u16, code: usize, value: i32) -> Event {
        Event {
            kind,
            code: code as u16,
            value,
        }
    }

    #[test]
    fn filters_keyboard_and_combines_digital_and_analog_gamepad_controls() {
        assert!(accepts_device(
            |key| key == 0x130,
            |axis| axis == HAT_X || axis == HAT_Y
        ));
        assert!(!accepts_device(
            |key| key == 0x30,
            |axis| axis == LEFT_X || axis == LEFT_Y
        ));
        assert!(!accepts_device(|key| key == 0x130, |_| false));
        assert!(TRACKED_AXES.into_iter().all(|index| index < AXIS_SLOTS));

        let mut state = PadState::default();
        state.button(0x134, true);
        state.button(0x133, true);
        state.button(0x139, true);
        state.button(0x220, true);
        state.axes[LEFT_X] = Axis::new(-32768, 32767, -32768);
        state.axes[LEFT_Y] = Axis::new(0, 255, 128);
        state.axes[RIGHT_Y] = Axis::new(-1, 1, 1);
        state.axes[HAT_X] = Axis::new(-1, 1, 1);
        state.axes[LEFT_Z] = Axis::new(0, 255, 220);
        state.axes[LOWER_LEFT] = Axis::new(0, 100, 50);
        state.axes[UPPER_RIGHT] = Axis::new(0, 255, 200);
        let snapshot = state.snapshot(3);
        assert_eq!(snapshot.left_stick, Vector3D::new(-1.0, 0.0, 0.0));
        assert_eq!(snapshot.right_stick, Vector3D::new(0.0, 1.0, 0.0));
        assert_eq!(snapshot.left_trigger, 0.5);
        assert_eq!(snapshot.right_trigger, 1.0);
        assert_eq!(snapshot.buttons, 4 | 8 | 32 | 1024 | 8192 | 16384 | 32768);
    }

    #[test]
    fn preserves_reports_and_rebuilds_state_after_a_dropped_frame() {
        let mut state = PadState::default();
        state.axes[LEFT_X] = Axis::new(-10, 10, 0);
        let mut decoder = Decoder::new(2, state);
        assert!(decoder.apply(event(KEY, 0x130, 1)).is_none());
        assert!(decoder.apply(event(ABS, LEFT_X, 9)).is_none());
        let pressed = decoder.apply(event(SYN, REPORT.into(), 0)).unwrap();
        assert_eq!(pressed.buttons, 1);
        assert_eq!(pressed.left_stick.x, 0.9);
        decoder.apply(event(KEY, 0x130, 0));
        let released = decoder.apply(event(SYN, REPORT.into(), 0)).unwrap();
        assert_eq!(released.buttons, 0);

        decoder.apply(event(SYN, DROPPED.into(), 0));
        decoder.apply(event(KEY, 0x130, 1));
        assert!(!decoder.needs_resync());
        assert!(decoder.apply(event(SYN, REPORT.into(), 0)).is_none());
        assert!(decoder.needs_resync());
        decoder.apply(event(KEY, 0x130, 1));
        assert!(decoder.apply(event(SYN, REPORT.into(), 0)).is_none());
        let synchronized = decoder.resync(PadState::default()).unwrap();
        assert_eq!(synchronized.buttons, 0);
        assert_eq!(synchronized.left_stick, Vector3D::default());
        decoder.apply(event(KEY, 0x131, 1));
        assert_eq!(
            decoder.apply(event(SYN, REPORT.into(), 0)).unwrap().buttons,
            2
        );
    }

    #[test]
    fn a_single_byte_read_can_contain_both_button_edges() {
        let mut buffer = Vec::new();
        for (kind, code, value) in [
            (KEY, 0x130_u16, 1_i32),
            (SYN, REPORT, 0),
            (KEY, 0x130, 0),
            (SYN, REPORT, 0),
        ] {
            buffer.extend([0; EVENT_HEADER]);
            buffer.extend(kind.to_ne_bytes());
            buffer.extend(code.to_ne_bytes());
            buffer.extend(value.to_ne_bytes());
        }
        let mut decoder = Decoder::new(1, PadState::default());
        let events: Vec<_> = buffer
            .chunks_exact(EVENT_BYTES)
            .filter_map(decode_event)
            .filter_map(|event| decoder.apply(event))
            .map(|snapshot| snapshot.buttons)
            .collect();
        assert_eq!(events, [1, 0]);
        assert!(decode_event(&buffer[..EVENT_BYTES - 1]).is_none());
    }
}
