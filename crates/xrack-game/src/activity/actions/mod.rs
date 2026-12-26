//! Scene-authored actions. Physical devices update the existing replay mixer
//! between ticks. Only the mapping crosses a scene, save or editor boundary.
mod bindings;
mod recording;
#[cfg(test)]
mod tests;

use super::{BindingConflict, Component, Entity, Reflect, World};
pub use bindings::{ActionBinding, MovementAxis, PadButton};
pub use recording::{InputPlayback, InputRecorder, InputRecording};
use xrack_runtime::{
    GamepadEvent, Vector3D,
    native::input::{Mixer, normalize, normalize_key},
    world::{GameInputFrame, GameInputSource},
};

#[derive(Clone, Default)]
struct Live {
    mixer: Mixer,
    keys: [i64; 2],
    touch: i64,
    sampled: GameInputFrame,
    recorded: Option<GameInputFrame>,
    cancelled: i64,
    dirty: bool,
}

/// One local player's action table. Bits follow the authored order and can
/// travel in a GameInputFrame. Scripts address actions by stable name.
#[derive(Clone, Component, Reflect)]
pub struct InputActions {
    #[inspect(label = "Stick dead zone %", min = 0, max = 95)]
    dead_zone: u8,
    bindings: Vec<ActionBinding>,
    #[ecs(skip)]
    live: Option<Box<Live>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionChanged {
    pub actor: Entity,
    pub name: String,
    pub down: bool,
}

impl Default for InputActions {
    fn default() -> Self {
        Self {
            dead_zone: 18,
            bindings: bindings::defaults(),
            live: None,
        }
    }
}

impl InputActions {
    pub const MAX_ACTIONS: usize = 63;

    pub fn new(bindings: Vec<ActionBinding>, dead_zone: u8) -> Result<Self, &'static str> {
        let table = Self {
            bindings,
            dead_zone,
            live: None,
        };
        table.validate()?;
        Ok(table)
    }

    pub fn bindings(&self) -> &[ActionBinding] {
        &self.bindings
    }
    pub fn dead_zone(&self) -> u8 {
        self.dead_zone
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.dead_zone > 95 || self.bindings.len() > Self::MAX_ACTIONS {
            return Err("Expected up to 63 actions and a dead zone from 0 to 95 percent");
        }
        bindings::validate(&self.bindings)
    }

    /// Change one logical key without invalidating the current profile on
    /// failure. Empty removes the slot. A new key always needs a fresh press.
    pub fn rebind_key(
        &mut self,
        name: &str,
        alternate: bool,
        key: &str,
        conflict: BindingConflict,
    ) -> Result<(), &'static str> {
        let key = normalize_key(key);
        let index = self.index(name).ok_or("Unknown input action")?;
        let mut draft = self.bindings.clone();
        let old = draft[index].key_mut(alternate);
        if normalize_key(old) == key {
            return Ok(());
        }
        let old = std::mem::take(old);
        if !key.is_empty() {
            for action in &mut draft {
                for slot in [&mut action.key, &mut action.alternate] {
                    if normalize_key(slot) == key {
                        match conflict {
                            BindingConflict::Reject => return Err("Key is already bound"),
                            BindingConflict::Swap => *slot = old.clone(),
                            BindingConflict::Replace => slot.clear(),
                        }
                    }
                }
            }
        }
        *draft[index].key_mut(alternate) = key;
        bindings::validate(&draft)?;
        self.release_all();
        self.bindings = draft;
        Ok(())
    }

    pub fn rebind_button(
        &mut self,
        name: &str,
        button: PadButton,
        conflict: BindingConflict,
    ) -> Result<(), &'static str> {
        let index = self.index(name).ok_or("Unknown input action")?;
        let old = self.bindings[index].button;
        if old == button {
            return Ok(());
        }
        if button != PadButton::None
            && let Some(other) = self.bindings.iter().position(|v| v.button == button)
        {
            self.bindings[other].button = match conflict {
                BindingConflict::Reject => return Err("Gamepad button is already bound"),
                BindingConflict::Replace => PadButton::None,
                BindingConflict::Swap => old,
            };
        }
        self.release_all();
        self.bindings[index].button = button;
        Ok(())
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.bindings
            .iter()
            .take(Self::MAX_ACTIONS)
            .position(|b| b.name == name)
    }
    pub fn has_action(&self, name: &str) -> bool {
        self.index(name).is_some()
    }
    pub fn frame(&self) -> GameInputFrame {
        self.live
            .as_ref()
            .map(|v| v.sampled.clone())
            .unwrap_or_default()
    }
    /// For a host's pre-step movement and navigation phase. Script queries
    /// continue to see the last completed sample until the Input stage.
    pub fn pending_movement(&self) -> [f64; 2] {
        self.live.as_ref().map_or([0.; 2], |live| {
            let axis = live
                .recorded
                .as_ref()
                .unwrap_or_else(|| live.mixer.pending())
                .movement;
            [axis.x, axis.z]
        })
    }
    fn active(&self, name: &str, field: impl FnOnce(&GameInputFrame) -> i64) -> bool {
        self.live.as_ref().is_some_and(|v| {
            self.index(name)
                .is_some_and(|index| field(&v.sampled) & (1i64 << index) != 0)
        })
    }
    pub fn held(&self, name: &str) -> bool {
        self.active(name, |f| f.held)
    }
    /// Strength in the completed input frame. A direction projects the
    /// mixed XZ vector. A non-directional binding is a digital button.
    pub fn strength(&self, name: &str) -> f64 {
        let Some((index, live)) = self.index(name).zip(self.live.as_ref()) else {
            return 0.;
        };
        let frame = &live.sampled;
        if frame.held & (1i64 << index) == 0 {
            return 0.;
        }
        let direction = self.bindings[index].direction;
        if direction == MovementAxis::None {
            return 1.;
        }
        let (x, z) = direction.vector();
        (frame.movement.x * x + frame.movement.z * z).clamp(0., 1.)
    }
    pub fn axis(&self, negative: &str, positive: &str) -> f64 {
        self.strength(positive) - self.strength(negative)
    }
    /// The input mixer already applied each device's radial dead zone.
    pub fn vector(&self, left: &str, right: &str, up: &str, down: &str) -> [f64; 2] {
        let x = self.axis(left, right);
        let z = self.axis(up, down);
        let scale = x.hypot(z).max(1.);
        [x / scale, z / scale]
    }
    pub fn just_pressed(&self, name: &str) -> bool {
        self.active(name, |f| f.pressed)
    }
    pub fn just_released(&self, name: &str) -> bool {
        self.active(name, |f| f.released)
    }

    /// Use the same key spelling as FocusScope. Repeat events are ignored
    /// by window hosts so a lost focus cannot silently re-arm controls.
    pub fn key(&mut self, key: &str, down: bool) -> bool {
        if key.is_empty() {
            return false;
        }
        let key = normalize_key(key);
        let Some((index, alternate)) = self
            .bindings
            .iter()
            .take(Self::MAX_ACTIONS)
            .enumerate()
            .find_map(|(i, b)| b.slot(&key).map(|slot| (i, slot)))
        else {
            return false;
        };
        let live = self.live.get_or_insert_with(Default::default);
        let mut next = live.keys;
        set(&mut next[alternate], index, down);
        let held = next[0] | next[1];
        if live.keys != next
            && !submit(
                live,
                &self.bindings,
                "keyboard".into(),
                held,
                Vector3D::default(),
                Vector3D::default(),
            )
        {
            return false;
        }
        live.keys = next;
        true
    }

    /// A touch overlay or accessibility adapter can drive the same action
    /// without impersonating a keyboard. Other sources keep their holds.
    pub fn action(&mut self, name: &str, down: bool) -> bool {
        let Some(index) = self.index(name) else {
            return false;
        };
        let live = self.live.get_or_insert_with(Default::default);
        let mut next = live.touch;
        set(&mut next, index, down);
        if live.touch != next
            && !submit(
                live,
                &self.bindings,
                "touch".into(),
                next,
                Vector3D::default(),
                Vector3D::default(),
            )
        {
            return false;
        }
        live.touch = next;
        true
    }

    /// Supply an already dead-zone-adjusted virtual joystick. Keep the
    /// position independent of touch buttons and physical controllers.
    pub fn stick(&mut self, [x, z]: [f64; 2]) -> bool {
        if !x.hypot(z).is_finite() {
            return false;
        }
        let live = self.live.get_or_insert_with(Default::default);
        submit(
            live,
            &self.bindings,
            "stick".into(),
            0,
            normalize(Vector3D::new(x, 0., z), 0.),
            Vector3D::default(),
        )
    }

    /// Replace one remote player's complete held state. Validate both digital
    /// buttons and directions implied by the stick before changing the mixer.
    /// A separate source keeps local keyboard and touch holds independent.
    pub fn remote(&mut self, allowed: &[String], held: &[String], [x, z]: [f64; 2]) -> bool {
        if ![x, z].iter().all(|v| v.is_finite() && v.abs() <= 1.) || held.len() > Self::MAX_ACTIONS
        {
            return false;
        }
        let mut mask = 0i64;
        for name in held {
            let Some(i) = self.index(name) else {
                return false;
            };
            let bit = 1i64 << i;
            if mask & bit != 0 || !allowed.contains(name) {
                return false;
            }
            mask |= bit;
        }
        let stick = normalize(Vector3D::new(x, 0., z), 0.);
        let mut movement = false;
        for b in self.bindings.iter().take(Self::MAX_ACTIONS) {
            let (dx, dz) = b.direction.vector();
            if dx * stick.x + dz * stick.z > 0. {
                if !allowed.contains(&b.name) {
                    return false;
                }
                movement = true;
            }
        }
        if (x != 0. || z != 0.) && !movement {
            return false;
        }
        let live = self.live.get_or_insert_with(Default::default);
        submit(
            live,
            &self.bindings,
            "network".into(),
            mask,
            stick,
            Vector3D::default(),
        )
    }

    pub fn release_remote(&mut self) {
        if let Some(live) = self.live.as_mut()
            && live.mixer.disconnect("network", false)
        {
            live.dirty = true;
        }
    }

    /// The left stick and digital directions produce XZ movement. The right
    /// stick produces XY look. Dead zones are radial and remap the full range.
    pub fn gamepad(&mut self, event: GamepadEvent) -> bool {
        let id = format!("pad:{}", event.device);
        if !event.connected {
            let Some(live) = self.live.as_mut() else {
                return false;
            };
            if !live.mixer.disconnect(&id, false) {
                return false;
            }
            live.dirty = true;
            return true;
        }
        let left = event.left_stick;
        let right = event.right_stick;
        if event.buttons < 0
            || [left.x, left.y, right.x, right.y]
                .iter()
                .any(|v| !v.is_finite())
        {
            return false;
        }
        let dead = f64::from(self.dead_zone.min(95)) * 0.01;
        let movement = normalize(Vector3D::new(left.x, 0., left.y), dead);
        let look = normalize(Vector3D::new(right.x, right.y, 0.), dead);
        let mut held = 0;
        for (i, b) in self.bindings.iter().take(Self::MAX_ACTIONS).enumerate() {
            if event.buttons & b.button.mask() != 0 {
                held |= 1i64 << i;
            }
        }
        let live = self.live.get_or_insert_with(Default::default);
        submit(live, &self.bindings, id, held, movement, look)
    }

    /// Discard unconsumed edges immediately. Release previously sampled
    /// actions exactly once at the next step, even across repeated pauses.
    pub fn release_all(&mut self) {
        if let Some(live) = self.live.as_mut() {
            let cancelled = live.cancelled | live.sampled.held;
            **live = Live {
                cancelled,
                dirty: cancelled != 0,
                ..Default::default()
            };
        }
    }

    fn needs_sample(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|v| v.dirty || (v.sampled.pressed | v.sampled.released) != 0)
    }

    pub fn consume(&mut self) -> GameInputFrame {
        let Some(live) = self.live.as_mut() else {
            return GameInputFrame::default();
        };
        if let Some(input) = live.recorded.take() {
            **live = Live {
                cancelled: input.held,
                dirty: input.held != 0
                    || input.movement != Vector3D::default()
                    || input.look != Vector3D::default(),
                sampled: input.clone(),
                ..Default::default()
            };
            return input;
        }
        let mut input = live.mixer.consume();
        input.released |= std::mem::take(&mut live.cancelled);
        live.sampled = input.clone();
        live.dirty = false;
        input
    }
}

fn set(bits: &mut i64, index: usize, down: bool) {
    let mask = 1i64 << index;
    if down {
        *bits |= mask;
    } else {
        *bits &= !mask;
    }
}

fn submit(
    live: &mut Live,
    bindings: &[ActionBinding],
    id: String,
    mut held: i64,
    stick: Vector3D,
    look: Vector3D,
) -> bool {
    let mut digital = Vector3D::default();
    let mut analog = Vector3D::default();
    for (i, binding) in bindings.iter().take(InputActions::MAX_ACTIONS).enumerate() {
        let d = binding.direction.vector();
        let bit = 1i64 << i;
        if held & bit != 0 {
            digital.x += d.0;
            digital.z += d.1;
        }
        let strength = stick.x * d.0 + stick.z * d.1;
        if strength > 0. {
            held |= bit;
            analog.x += d.0 * strength;
            analog.z += d.1 * strength;
        }
    }
    let movement = if digital.x != 0. || digital.z != 0. {
        digital
    } else {
        analog
    };
    let accepted = live.mixer.submit(GameInputSource {
        id,
        dead_zone: 0.,
        input: GameInputFrame {
            held,
            movement,
            look,
            ..Default::default()
        },
    });
    live.dirty |= accepted;
    accepted
}

/// Sample once per fixed step. Like GameInputFrame, coalesce repeated
/// transitions within a step to at most one press and one release per action.
pub(super) fn sample(world: &mut World) {
    let changed = world
        .ordered::<InputActions>()
        .filter_map(|(id, v)| v.needs_sample().then_some(id))
        .collect::<Vec<_>>();
    let mut events = Vec::new();
    for actor in changed {
        let Some(input) = world.get_mut::<InputActions>(actor) else {
            continue;
        };
        let frame = input.consume();
        for (i, binding) in input
            .bindings
            .iter()
            .take(InputActions::MAX_ACTIONS)
            .enumerate()
        {
            let bit = 1i64 << i;
            let down = frame.held & bit != 0;
            for state in [!down, down] {
                let mask = if state { frame.pressed } else { frame.released };
                if mask & bit != 0 {
                    events.push(ActionChanged {
                        actor,
                        name: binding.name.clone(),
                        down: state,
                    });
                }
            }
        }
    }
    for event in events {
        world.send(event);
    }
}
