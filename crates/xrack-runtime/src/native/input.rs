//! Input device aggregation. Preserve the first device on equal magnitudes
//! and latch button edges until the next simulation step consumes them.
use crate::{Vector3D, world::*};

/// Logical key identity shared by FocusScope and fixed-step input maps.
pub fn normalize_key(key: &str) -> String {
    if key == " " {
        "Space".into()
    } else if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        key.to_ascii_lowercase()
    } else {
        key.to_owned()
    }
}

fn strength(axis: Vector3D) -> f64 {
    axis.x.hypot(axis.y).hypot(axis.z)
}
pub fn normalize(axis: Vector3D, dead: f64) -> Vector3D {
    let m = strength(axis);
    let factor = if m > dead {
        (m.min(1.) - dead) / ((1. - dead) * m)
    } else {
        0.
    };
    Vector3D::new(axis.x * factor, axis.y * factor, axis.z * factor)
}
pub fn buttons(data: PadBindings, buttons: i64, muted: i64) -> i64 {
    let active = buttons.max(0) & !muted.max(0);
    data.bindings
        .iter()
        .filter(|b| {
            (1..=32768).contains(&b.button)
                && b.button.count_ones() == 1
                && b.action > 0
                && b.action.count_ones() == 1
                && b.button & active != 0
        })
        .fold(0, |mask, b| mask | b.action)
}
#[derive(Clone, Default)]
pub struct Mixer {
    devices: Vec<GameInputDevice>,
    output: MixerOutput,
}

impl Mixer {
    fn refresh(&mut self, id: &str, pressed: i64, released: i64) {
        let mut other = 0;
        let mut held = 0;
        let frame = &mut self.output.frame;
        frame.movement = Default::default();
        frame.look = Default::default();
        self.output.movement_source.clear();
        self.output.look_source.clear();
        let (mut movement, mut look) = (0., 0.);
        for d in &self.devices {
            if d.id != id {
                other |= d.held;
            }
            held |= d.held;
            let m = strength(d.movement);
            if m > movement {
                movement = m;
                frame.movement = d.movement;
                self.output.movement_source.clone_from(&d.id);
            }
            let l = strength(d.look);
            if l > look {
                look = l;
                frame.look = d.look;
                self.output.look_source.clone_from(&d.id);
            }
        }
        frame.pressed |= (!frame.held & held) | (pressed & !other);
        frame.released |= (frame.held & !held) | (released & !other);
        frame.held = held;
    }
    pub fn submit(&mut self, source: GameInputSource) -> bool {
        let GameInputSource {
            id,
            input,
            dead_zone,
        } = source;
        if id.is_empty()
            || !(0.0..1.).contains(&dead_zone)
            || !strength(input.movement).is_finite()
            || !strength(input.look).is_finite()
            || input.held < 0
            || input.pressed < 0
            || input.released < 0
        {
            return false;
        }
        let device = GameInputDevice {
            id: id.clone(),
            movement: normalize(input.movement, dead_zone),
            look: normalize(input.look, dead_zone),
            held: input.held,
        };
        if let Some(old) = self.devices.iter_mut().find(|p| p.id == id) {
            if *old == device && input.pressed == 0 && input.released == 0 {
                return true;
            }
            *old = device;
        } else if self.devices.len() < 32 {
            self.devices.push(device);
        } else {
            return false;
        }
        self.refresh(&id, input.pressed, input.released);
        true
    }
    pub fn disconnect(&mut self, id: &str, keep_axes: bool) -> bool {
        let Some(i) = self.devices.iter().position(|d| d.id == id) else {
            return false;
        };
        if keep_axes {
            self.devices[i].held = 0;
        } else {
            self.devices.remove(i);
        }
        self.refresh(id, 0, 0);
        true
    }
    /// Inspect the next fixed-step sample without consuming button edges.
    pub fn pending(&self) -> &GameInputFrame {
        &self.output.frame
    }
    pub fn consume(&mut self) -> GameInputFrame {
        let result = self.output.frame.clone();
        self.output.frame.pressed = 0;
        self.output.frame.released = 0;
        result
    }
}
pub fn mix(mixer: &mut Mixer, op: MixerOp, source: GameInputSource) -> MixerOutput {
    let ok = match op {
        MixerOp::Submit => mixer.submit(source),
        MixerOp::Disconnect => mixer.disconnect(&source.id, false),
        MixerOp::Release => mixer.disconnect(&source.id, true),
        MixerOp::Consume => true,
        MixerOp::Reset => {
            *mixer = Default::default();
            true
        }
    };
    let mut result = mixer.output.clone();
    result.ok = ok;
    if op == MixerOp::Consume {
        result.frame = mixer.consume();
    }
    result
}

pub fn movement(
    stick: Vector3D,
    buttons: i64,
    mode: GamepadMovement,
    dpad: bool,
    dead: f64,
) -> Vector3D {
    use GamepadMovement::*;
    let (mut x, mut y) = (stick.x, if mode == Horizontal { 0. } else { stick.y });
    if dpad && x.hypot(y) <= dead {
        let bit = |mask: i64| f64::from(u8::from(buttons >= 0 && buttons & mask != 0));
        x = bit(8192) - bit(4096);
        y = bit(2048) - bit(1024);
    }
    match mode {
        Horizontal => Vector3D::new(x, 0., 0.),
        XY => Vector3D::new(x, y, 0.),
        XZ => Vector3D::new(x, 0., y),
        Disabled => Default::default(),
    }
}

pub fn intersection(a: i64, b: i64) -> i64 {
    a & b & 65535
}

#[derive(Default)]
pub struct PlayerRouter {
    devices: Vec<RoutedGamepad>,
}
impl PlayerRouter {
    pub fn player_for(&self, device: i64) -> i64 {
        self.devices
            .iter()
            .find(|r| r.device == device)
            .map_or(0, |r| r.player)
    }
    pub fn device_for(&self, player: i64) -> i64 {
        self.devices
            .iter()
            .find(|r| r.player == player && player > 0)
            .map_or(0, |r| r.device)
    }
    pub fn vacancy(&self, limit: i64) -> i64 {
        (1..=limit.min(self.devices.len() as i64 + 1))
            .find(|&p| self.device_for(p) == 0)
            .unwrap_or(0)
    }
    fn assign(&mut self, index: usize, player: i64, limit: i64, result: &mut PadUpdate) {
        if player <= 0 || player > limit {
            return;
        }
        let used = self.device_for(player);
        let r = &mut self.devices[index];
        if used != 0 && used != r.device {
            return;
        }
        result.accepted = true;
        if used == r.device {
            return;
        }
        result.disconnect = r.player;
        result.device = r.device;
        r.player = player;
        r.slot = player.to_string();
        r.muted = r.buttons;
        result.deliver = player;
        result.output = GamepadSnapshot {
            device: r.device,
            connected: true,
            ..Default::default()
        };
        result.changed = true;
    }
}
fn valid_pad(s: &GamepadSnapshot) -> bool {
    s.device > 0
        && (0..=65535).contains(&s.buttons)
        && [s.left_stick, s.right_stick]
            .iter()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite())
        && (0.0..=1.).contains(&s.left_trigger)
        && (0.0..=1.).contains(&s.right_trigger)
}
pub fn route(router: &mut PlayerRouter, input: PadRoute) -> PadUpdate {
    let mut out = PadUpdate::default();
    match input.op {
        PadRouteOp::Assign => {
            if let Some(i) = router.devices.iter().position(|r| r.device == input.device) {
                router.assign(i, input.player, input.limit, &mut out)
            }
        }
        PadRouteOp::Release => {
            if let Some(row) = router
                .devices
                .iter_mut()
                .find(|r| input.player > 0 && r.player == input.player)
            {
                out.disconnect = row.player;
                out.device = row.device;
                row.player = 0;
                row.slot.clear();
                row.muted = row.buttons;
                out.changed = true;
                out.accepted = true;
            }
        }
        PadRouteOp::Submit => {
            let mut s = input.snapshot;
            let index = router.devices.iter().position(|r| r.device == s.device);
            if !s.connected {
                let Some(i) = index else { return out };
                let old = router.devices.remove(i);
                out.disconnect = old.player;
                out.device = old.device;
                out.changed = true;
            } else if !valid_pad(&s) {
                return out;
            } else if let Some(i) = index {
                let row = &mut router.devices[i];
                let join = input.join;
                let joining = (1..=32768).contains(&join)
                    && join.count_ones() == 1
                    && s.buttons & join != 0
                    && row.buttons & join == 0;
                out.changed = row.buttons != s.buttons;
                row.buttons = s.buttons;
                row.muted = intersection(row.muted, s.buttons);
                if row.player != 0 {
                    s.buttons -= row.muted;
                    out.deliver = row.player;
                    out.output = s;
                } else if joining {
                    let available = router.vacancy(input.limit);
                    router.assign(i, available, input.limit, &mut out);
                }
            } else {
                router.devices.push(RoutedGamepad {
                    id: s.device.to_string(),
                    device: s.device,
                    buttons: s.buttons,
                    ..Default::default()
                });
                out.changed = true;
            }
            out.accepted = true;
        }
    }
    if out.changed {
        out.devices = router.devices.clone();
    }
    out
}
