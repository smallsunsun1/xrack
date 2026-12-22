//! Per-player context routing for the same button frames consumed by XRack replay.
use super::{ControlDeck, InputContext, Lease};
use std::collections::BTreeMap;
use xrack_ecs::Entity;
use xrack_runtime::{
    native::input::Mixer,
    world::{GameInputFrame, GameInputSource},
};

/// One physical bit maps to one action. Several physical inputs can hold
/// the same action without releasing it when just one device disconnects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionMap {
    keys: BTreeMap<i64, i64>,
    movement: bool,
    look: bool,
}
impl ActionMap {
    pub fn new(
        movement: bool,
        look: bool,
        bindings: impl IntoIterator<Item = (i64, i64)>,
    ) -> Result<Self, &'static str> {
        let mut keys = BTreeMap::new();
        for (physical, action) in bindings {
            if physical <= 0
                || action <= 0
                || physical.count_ones() != 1
                || action.count_ones() != 1
            {
                return Err("Expected positive single-bit controls and actions");
            }
            if keys.insert(physical, action).is_some() {
                return Err("Duplicate physical control");
            }
        }
        Ok(Self {
            keys,
            movement,
            look,
        })
    }
    fn map(&self, mask: i64) -> i64 {
        self.keys.iter().fold(
            0,
            |bits, (&src, &dest)| if mask & src != 0 { bits | dest } else { bits },
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ControlFrame {
    pub user: Entity,
    /// No lease means the user's normal walking context.
    pub lease: Option<Lease>,
    pub input: GameInputFrame,
}
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedFrame {
    /// Dispatch to the previous owner first. Held actions release exactly once.
    pub cancelled: Option<ControlFrame>,
    pub current: ControlFrame,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u32,
    contexts: Vec<Context>,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    context: InputContext,
    movement: bool,
    look: bool,
    bindings: Vec<(i64, i64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingConflict {
    Reject,
    Replace,
    Swap,
}

/// Keep one instance per local player. Recreate it when that entity retires.
pub struct PlayerControls {
    user: Entity,
    maps: BTreeMap<InputContext, ActionMap>,
    devices: Mixer,
    previous: Option<Lease>,
    raw: i64,
    held: i64,
    muted: i64,
    remapped: bool,
}
impl PlayerControls {
    pub fn new(user: Entity) -> Self {
        Self {
            user,
            maps: BTreeMap::new(),
            devices: Mixer::default(),
            previous: None,
            raw: 0,
            held: 0,
            muted: 0,
            remapped: false,
        }
    }
    /// Move one physical input to another key. Multiple physical keys
    /// bound to the same action remain independent. Return the displaced
    /// action, if any, and flush held inputs through the usual handoff.
    pub fn rebind(
        &mut self,
        context: InputContext,
        from: i64,
        to: i64,
        policy: BindingConflict,
    ) -> Result<Option<i64>, &'static str> {
        if to <= 0 || to.count_ones() != 1 {
            return Err("Expected a positive single-bit input");
        }
        let mut map = self
            .maps
            .get(&context)
            .ok_or("Missing input context")?
            .clone();
        let action = map.keys.remove(&from).ok_or("Unbound input")?;
        if from == to {
            return Ok(None);
        }
        let displaced = map.keys.insert(to, action);
        if let Some(prior) = displaced {
            match policy {
                BindingConflict::Reject => return Err("Input is already bound"),
                BindingConflict::Swap => {
                    map.keys.insert(from, prior);
                }
                BindingConflict::Replace => {}
            }
        }
        self.bind(context, map);
        Ok(displaced)
    }
    pub fn bindings(&self, context: InputContext) -> impl Iterator<Item = (i64, i64)> + '_ {
        self.maps
            .get(&context)
            .into_iter()
            .flat_map(|m| m.keys.iter().map(|(&src, &dest)| (src, dest)))
    }
    pub fn bind(&mut self, context: InputContext, map: ActionMap) {
        if self.maps.get(&context) == Some(&map) {
            return;
        }
        if self
            .previous
            .map_or(InputContext::Walk, |lease| lease.context)
            == context
        {
            self.remapped = true;
        }
        self.maps.insert(context, map);
    }
    /// Portable bindings only. Device identities, held buttons, and ECS
    /// leases are specific to this play session.
    pub fn save_profile(&self) -> std::io::Result<Vec<u8>> {
        let contexts = self
            .maps
            .iter()
            .map(|(&context, map)| Context {
                context,
                movement: map.movement,
                look: map.look,
                bindings: map.keys.iter().map(|(&a, &b)| (a, b)).collect(),
            })
            .collect();
        Ok(serde_json::to_vec(&Profile {
            version: 1,
            contexts,
        })?)
    }
    /// Stage and validate every binding before changing the active map.
    pub fn load_profile(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let invalid = |msg| std::io::Error::new(std::io::ErrorKind::InvalidData, msg);
        if bytes.len() > 32 * 1024 {
            return Err(invalid("Input profile exceeds 32 KiB"));
        }
        let profile: Profile = serde_json::from_slice(bytes)?;
        if profile.version != 1 {
            return Err(invalid("Unsupported input profile version"));
        }
        let mut next = BTreeMap::new();
        for ctx in profile.contexts {
            let map = ActionMap::new(ctx.movement, ctx.look, ctx.bindings).map_err(invalid)?;
            if next.insert(ctx.context, map).is_some() {
                return Err(invalid("Duplicate input context"));
            }
        }
        let active = self
            .previous
            .map_or(InputContext::Walk, |lease| lease.context);
        self.remapped |= self.maps.get(&active) != next.get(&active);
        self.maps = next;
        Ok(())
    }
    /// Window focus loss discards pending taps and axes and cancels the
    /// previous owner's held actions on the next consume.
    pub fn release_all(&mut self) {
        self.devices = Mixer::default();
        self.remapped = true;
        self.muted = 0;
    }
    pub fn submit(&mut self, source: GameInputSource) -> bool {
        self.devices.submit(source)
    }
    pub fn disconnect(&mut self, id: &str) -> bool {
        self.devices.disconnect(id, false)
    }

    /// Call once per fixed step after pruning the deck. A new control target
    /// never inherits held buttons from the old one. Axes follow live values.
    /// An unmapped context suppresses all input.
    pub fn consume(&mut self, deck: &ControlDeck) -> RoutedFrame {
        let lease = deck.active(self.user);
        let context = lease.map_or(InputContext::Walk, |v| v.context);
        let frame = self.devices.consume();
        let mut cancelled = None;
        if self.previous != lease || self.remapped {
            if self.held != 0 {
                cancelled = Some(ControlFrame {
                    user: self.user,
                    lease: self.previous,
                    input: GameInputFrame {
                        released: self.held,
                        ..Default::default()
                    },
                });
            }
            self.muted |= self.raw;
            self.held = 0;
            self.remapped = false;
            self.previous = lease;
        }
        // A release followed by a fresh press within the same step re-arms
        // the button without waiting for an intermediate empty frame.
        self.muted &= frame.held & !frame.released;
        let continuous = self.raw & frame.held & !frame.released & !self.muted;
        self.raw = frame.held;
        let mut input = GameInputFrame::default();
        if let Some(map) = self.maps.get(&context) {
            if map.movement {
                input.movement = frame.movement;
            }
            if map.look {
                input.look = frame.look;
            }
            input.held = map.map(frame.held & !self.muted);
            // Preserve a complete tap or a release/repress in a single tick
            // unless another binding held the action throughout.
            let both = map.map(frame.pressed & frame.released & !self.muted)
                & !map.map(continuous)
                & !(input.held ^ self.held);
            input.pressed = (input.held & !self.held) | both;
            input.released = (self.held & !input.held) | both;
        }
        self.held = input.held;
        RoutedFrame {
            cancelled,
            current: ControlFrame {
                user: self.user,
                lease,
                input,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::{Sequence, Slot};
    use xrack_ecs::World;
    use xrack_runtime::Vector3D;
    fn source(id: &str, buttons: i64) -> GameInputSource {
        GameInputSource {
            id: id.into(),
            input: GameInputFrame {
                held: buttons,
                movement: Vector3D::new(1., 0., 0.),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn switching_control_context_does_not_turn_a_held_key_into_an_action() {
        let mut world = World::new();
        let [user, car, cam] = std::array::from_fn(|_| world.spawn((Sequence::default(),)));
        let mut deck = ControlDeck::default();
        let mut p = PlayerControls::new(user);
        p.bind(
            InputContext::Walk,
            ActionMap::new(true, true, [(1, 4)]).unwrap(),
        );
        p.bind(
            InputContext::Drive,
            ActionMap::new(true, false, [(1, 8)]).unwrap(),
        );
        assert!(p.submit(source("keyboard", 1)));
        assert_eq!(p.consume(&deck).current.input.pressed, 4);
        let drive = deck
            .enter(
                &world,
                user,
                Slot {
                    target: car,
                    index: 0,
                },
                InputContext::Drive,
            )
            .unwrap();
        let frame = p.consume(&deck);
        assert_eq!(frame.cancelled.unwrap().input.released, 4);
        assert_eq!(frame.current.input.held, 0);
        assert_eq!(frame.current.lease, Some(drive));
        assert!(p.submit(source("keyboard", 0)));
        assert!(p.submit(source("keyboard", 1)));
        assert_eq!(p.consume(&deck).current.input.pressed, 8);
        let cut = deck
            .enter(
                &world,
                user,
                Slot {
                    target: cam,
                    index: 0,
                },
                InputContext::Cinematic,
            )
            .unwrap();
        let frame = p.consume(&deck);
        assert_eq!(frame.cancelled.unwrap().lease, Some(drive));
        assert_eq!(frame.current.input, GameInputFrame::default());
        assert!(deck.release(cut));
        assert_eq!(p.consume(&deck).current.input.held, 0);
        assert!(p.disconnect("keyboard"));
        assert_eq!(p.consume(&deck).current.input.released, 0);
    }
    #[test]
    fn rebinding_held_inputs_is_atomic_and_persistent() {
        let mut w = World::default();
        let id = w.spawn((Sequence::default(),));
        let mut p = PlayerControls::new(id);
        let ctx = InputContext::Walk;
        p.bind(ctx, ActionMap::new(true, false, [(1, 4), (2, 8)]).unwrap());
        let before = p.save_profile().unwrap();
        assert!(p.rebind(ctx, 1, 2, BindingConflict::Reject).is_err());
        assert!(p.rebind(ctx, 1, 3, BindingConflict::Replace).is_err());
        assert_eq!(p.save_profile().unwrap(), before);
        let deck = ControlDeck::default();
        assert!(p.submit(source("keyboard", 1)));
        assert_eq!(p.consume(&deck).current.input.pressed, 4);
        assert_eq!(p.rebind(ctx, 1, 2, BindingConflict::Swap), Ok(Some(8)));
        let frame = p.consume(&deck);
        assert_eq!(frame.cancelled.unwrap().input.released, 4);
        assert_eq!(frame.current.input.pressed, 0);
        let mut copy = PlayerControls::new(id);
        copy.load_profile(&p.save_profile().unwrap()).unwrap();
        assert_eq!(copy.bindings(ctx).collect::<Vec<_>>(), vec![(1, 8), (2, 4)]);
    }
    #[test]
    fn profiles_do_not_persist_holds_and_bad_edits_are_atomic() {
        let mut world = World::new();
        let mut p = PlayerControls::new(world.spawn((Sequence::default(),)));
        let d = ControlDeck::default();
        p.bind(
            InputContext::Walk,
            ActionMap::new(true, true, [(1, 8)]).unwrap(),
        );
        p.submit(source("pad", 1));
        p.consume(&d);
        let bytes = p.save_profile().unwrap();
        let mut q = PlayerControls::new(world.spawn((Sequence::default(),)));
        q.load_profile(&bytes).unwrap();
        assert_eq!(q.consume(&d).current.input, GameInputFrame::default());
        assert_eq!(p.consume(&d).current.input.held, 8);
        p.submit(source("pad", 0));
        p.submit(source("pad", 1));
        let pressed = p.consume(&d).current.input;
        assert_eq!((pressed.held, pressed.pressed, pressed.released), (8, 8, 8));
        let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        v["contexts"][0]["bindings"][0][1] = 3.into();
        assert!(p.load_profile(&serde_json::to_vec(&v).unwrap()).is_err());
        assert_eq!(p.save_profile().unwrap(), bytes);
        p.release_all();
        let f = p.consume(&d);
        assert_eq!(f.cancelled.unwrap().input.released, 8);
        assert_eq!(f.current.input, GameInputFrame::default());
    }

    #[test]
    fn remap_taps_and_two_devices_share_action_edges() {
        let mut world = World::new();
        let mut p = PlayerControls::new(world.spawn((Sequence::default(),)));
        let d = ControlDeck::default();
        assert!(ActionMap::new(false, false, [(1, 2), (1, 4)]).is_err());
        assert!(ActionMap::new(false, false, [(3, 1)]).is_err());
        p.bind(
            InputContext::Walk,
            ActionMap::new(false, false, [(1, 8), (2, 8)]).unwrap(),
        );
        assert!(p.submit(source("pad", 1)) && p.submit(source("keys", 2)));
        assert_eq!(p.consume(&d).current.input.pressed, 8);
        assert!(p.disconnect("pad"));
        assert_eq!(p.consume(&d).current.input.released, 0);
        p.bind(
            InputContext::Walk,
            ActionMap::new(false, false, [(2, 4)]).unwrap(),
        );
        let r = p.consume(&d);
        assert_eq!(r.cancelled.unwrap().input.released, 8);
        assert_eq!(r.current.input.held, 0);
        assert!(p.disconnect("keys"));
        p.consume(&d);
        assert!(p.submit(source("keys", 2)) && p.submit(source("keys", 0)));
        let f = p.consume(&d).current.input;
        assert_eq!((f.pressed, f.released, f.held), (4, 4, 0));
        assert_eq!(p.consume(&d).current.input, GameInputFrame::default());
    }
}
