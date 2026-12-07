use std::time::{Duration, Instant};
use xrack_runtime::{GamepadEvent, Vector3D};

const SLOTS: usize = 4;
const ACTIVE_INTERVAL: Duration = Duration::from_millis(8);
const DISCOVERY_INTERVAL: Duration = Duration::from_millis(250);
const TRIGGER_THRESHOLD: u8 = 30;

// The layout is shared with XINPUT_GAMEPAD in the Windows SDK.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    left_x: i16,
    left_y: i16,
    right_x: i16,
    right_y: i16,
}

#[repr(C)]
#[derive(Default)]
struct RawState {
    packet: u32,
    gamepad: RawGamepad,
}

impl RawGamepad {
    fn snapshot(self, slot: usize) -> GamepadEvent {
        // XInput A/B/X/Y, shoulders, sticks, start/back, then the D-pad.
        const BUTTONS: [u16; 14] = [
            0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0040, 0x0080, 0x0010, 0x0020, 0x0001,
            0x0002, 0x0004, 0x0008,
        ];
        let mut buttons = 0;
        for (bit, native) in BUTTONS.into_iter().enumerate() {
            if self.buttons & native != 0 {
                buttons |= 1 << bit;
            }
        }
        if self.left_trigger > TRIGGER_THRESHOLD {
            buttons |= 1 << 14;
        }
        if self.right_trigger > TRIGGER_THRESHOLD {
            buttons |= 1 << 15;
        }
        let device = slot as i64 + 1;
        GamepadEvent {
            device,
            connected: true,
            left_stick: Vector3D::new(axis(self.left_x), -axis(self.left_y), 0.0),
            right_stick: Vector3D::new(axis(self.right_x), -axis(self.right_y), 0.0),
            buttons,
            left_trigger: f64::from(self.left_trigger) / 255.0,
            right_trigger: f64::from(self.right_trigger) / 255.0,
        }
    }
}

fn axis(raw: i16) -> f64 {
    let limit = if raw < 0 { 32768.0 } else { 32767.0 };
    f64::from(raw) / limit
}

#[derive(Default)]
struct Slot {
    snapshot: Option<GamepadEvent>,
    next: Option<Instant>,
}

#[derive(Default)]
struct Controllers {
    slots: [Slot; SLOTS],
}

impl Controllers {
    fn poll(
        &mut self,
        now: Instant,
        mut read: impl FnMut(u32) -> Option<RawGamepad>,
    ) -> ([Option<GamepadEvent>; SLOTS], Instant) {
        let mut deadline = now + DISCOVERY_INTERVAL;
        let mut changes = [None; SLOTS];
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(next) = slot.next
                && now < next
            {
                deadline = deadline.min(next);
                continue;
            }
            let snapshot = read(index as u32).map(|sample| sample.snapshot(index));
            if snapshot != slot.snapshot {
                changes[index] = snapshot.or_else(|| {
                    slot.snapshot
                        .map(|old| GamepadEvent::disconnected(old.device))
                });
                slot.snapshot = snapshot;
            }
            let next = now
                + if slot.snapshot.is_some() {
                    ACTIVE_INTERVAL
                } else {
                    DISCOVERY_INTERVAL
                };
            deadline = deadline.min(next);
            slot.next = Some(next);
        }
        (changes, deadline)
    }

    fn release(self) -> impl Iterator<Item = GamepadEvent> {
        self.slots
            .into_iter()
            .filter_map(|slot| slot.snapshot)
            .map(|snapshot| GamepadEvent::disconnected(snapshot.device))
    }
}

#[cfg(target_os = "windows")]
pub(crate) use system::Monitor;

#[cfg(target_os = "windows")]
mod system {
    use super::*;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS, FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    };

    type GetState = unsafe extern "system" fn(u32, *mut RawState) -> u32;

    struct XInput {
        module: HMODULE,
        get_state: GetState,
    }

    impl XInput {
        fn open(name: &str) -> Option<Self> {
            let name: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
            // XInput is an OS component. Restrict resolution to the system directory.
            let module =
                unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if module.is_null() {
                return None;
            }
            let address = unsafe { GetProcAddress(module, c"XInputGetState".as_ptr().cast()) };
            if let Some(address) = address {
                // XInputGetState uses the Windows system ABI and writes an XINPUT_STATE.
                let get_state = unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(address)
                };
                Some(Self { module, get_state })
            } else {
                unsafe { FreeLibrary(module) };
                None
            }
        }

        fn read(&self, slot: u32) -> Option<RawGamepad> {
            let mut state = RawState::default();
            // The module remains loaded for the duration of this call.
            let status = unsafe { (self.get_state)(slot, &mut state) };
            (status == ERROR_SUCCESS).then_some(state.gamepad)
        }
    }

    impl Drop for XInput {
        fn drop(&mut self) {
            unsafe { FreeLibrary(self.module) };
        }
    }

    pub(crate) struct Monitor {
        input: XInput,
        controllers: Controllers,
    }

    impl Monitor {
        pub(crate) fn new() -> Option<Self> {
            let input = ["xinput1_4.dll", "xinput9_1_0.dll"]
                .into_iter()
                .find_map(XInput::open)?;
            Some(Self {
                input,
                controllers: Controllers::default(),
            })
        }

        pub(crate) fn poll(
            &mut self,
            now: Instant,
        ) -> (impl Iterator<Item = GamepadEvent> + use<>, Instant) {
            let (changes, deadline) = self.controllers.poll(now, |slot| self.input.read(slot));
            (changes.into_iter().flatten(), deadline)
        }

        pub(crate) fn stop(self) -> impl Iterator<Item = GamepadEvent> {
            self.controllers.release()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xinput_layout_and_rack_axes_and_button_positions_match() {
        assert_eq!(std::mem::size_of::<RawGamepad>(), 12);
        assert_eq!(std::mem::offset_of!(RawGamepad, left_x), 4);
        assert_eq!(std::mem::offset_of!(RawGamepad, right_y), 10);
        assert_eq!(std::mem::size_of::<RawState>(), 16);
        assert_eq!(std::mem::offset_of!(RawState, gamepad), 4);

        let expected = RawGamepad {
            buttons: 0xff,
            left_trigger: TRIGGER_THRESHOLD,
            right_trigger: u8::MAX,
            left_x: i16::MIN,
            left_y: i16::MAX,
            right_x: i16::MAX,
            right_y: i16::MIN,
        }
        .snapshot(1);
        assert_eq!(expected.device, 2);
        assert_eq!(expected.left_stick, Vector3D::new(-1.0, -1.0, 0.0));
        assert_eq!(expected.right_stick, Vector3D::new(1.0, 1.0, 0.0));
        assert_eq!(expected.left_trigger, 30.0 / 255.0);
        assert_eq!(expected.right_trigger, 1.0);
        assert_eq!(expected.buttons, 0xbfc0);
        assert_eq!(
            RawGamepad {
                buttons: 0xf300,
                ..RawGamepad::default()
            }
            .snapshot(0)
            .buttons,
            0x3f
        );
    }

    #[test]
    fn active_slots_sample_quickly_and_discovery_does_not_spin() {
        let now = Instant::now();
        let mut controllers = Controllers::default();
        let pressed = RawGamepad {
            buttons: 0x1000,
            ..RawGamepad::default()
        };
        let (first, deadline) = controllers.poll(now, |slot| (slot == 1).then_some(pressed));
        assert_eq!(first, [None, Some(pressed.snapshot(1)), None, None]);
        assert_eq!(deadline, now + ACTIVE_INTERVAL);
        let (early, _) = controllers.poll(now, |_| panic!("polled before deadline"));
        assert_eq!(early, [None; SLOTS]);
        let (unchanged, deadline) = controllers.poll(deadline, |slot| {
            assert_eq!(slot, 1, "vacant slots retain the slower interval");
            Some(pressed)
        });
        assert_eq!(unchanged, [None; SLOTS]);
        let (released, deadline) = controllers.poll(deadline, |_| Some(RawGamepad::default()));
        assert_eq!(released[1], Some(RawGamepad::default().snapshot(1)));
        let (disconnected, _) = controllers.poll(deadline, |_| None);
        assert_eq!(disconnected[1], Some(GamepadEvent::disconnected(2)));
        let (reconnected, _) = controllers.poll(now + DISCOVERY_INTERVAL, |slot| {
            (slot == 0).then_some(pressed)
        });
        assert_eq!(reconnected[0], Some(pressed.snapshot(0)));
        assert_eq!(
            controllers.release().collect::<Vec<_>>(),
            [GamepadEvent::disconnected(1)]
        );
    }
}
