//! Exclusive interactions and resumable story tracks. Leases use live
//! generation-checked handles and are reacquired after loading a checkpoint.
mod actions;
mod character;
pub use character::CharacterController3D;
mod input;
mod story;
mod timer;
use crate::{
    FixedTime, Plugin,
    partition::{PersistentId, SimStep},
};
pub use actions::{
    ActionBinding, ActionChanged, InputActions, InputPlayback, InputRecorder, InputRecording,
    MovementAxis, PadButton,
};
pub use input::{ActionMap, BindingConflict, ControlFrame, PlayerControls, RoutedFrame};
use std::collections::BTreeMap;
pub use timer::{ActorTimer, TimerElapsed};
use xrack_ecs::{Component, Entity, Reflect, Resource, Schedule, World};
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum InputContext {
    Walk,
    Drive,
    Passenger,
    Interaction,
    Cinematic,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct Slot {
    pub target: Entity,
    pub index: u16,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lease {
    pub user: Entity,
    pub slot: Slot,
    pub context: InputContext,
    generation: u64,
}
#[derive(Resource, Default)]
pub struct ControlDeck {
    serial: u64,
    occupied: BTreeMap<Slot, Lease>,
    stack: BTreeMap<Entity, Vec<Lease>>,
    driving: BTreeMap<Entity, Lease>,
}
impl ControlDeck {
    /// Layer a temporary action over the current input target. The previous
    /// reservation remains held while a camera sequence owns input.
    pub fn enter(
        &mut self,
        w: &World,
        user: Entity,
        slot: Slot,
        context: InputContext,
    ) -> Option<Lease> {
        if self.occupied.contains_key(&slot) || !w.contains(user) || !w.contains(slot.target) {
            return None;
        }
        if context == InputContext::Drive
            && self
                .occupied
                .values()
                .any(|l| l.context == InputContext::Drive && l.slot.target == slot.target)
        {
            return None;
        }
        self.serial = self.serial.checked_add(1)?;
        let lease = Lease {
            user,
            slot,
            context,
            generation: self.serial,
        };
        self.occupied.insert(slot, lease);
        self.stack.entry(user).or_default().push(lease);
        Some(lease)
    }
    /// Request a slot from the deck installed by ActivityPlugin.
    pub fn acquire(
        w: &mut World,
        user: Entity,
        slot: Slot,
        context: InputContext,
    ) -> Option<Lease> {
        let mut deck = w.remove_resource::<Self>()?;
        deck.prune(w);
        let result = deck.enter(w, user, slot, context);
        w.insert_resource(deck);
        result
    }
    /// Only the active driver can write inputs. The activity step clears
    /// latched inputs when control is interrupted, released or despawned.
    pub fn drive(w: &mut World, lease: Lease, throttle: f64, steering: f64, brake: f64) -> bool {
        if !w.contains(lease.user)
            || !w.has::<crate::physics::Vehicle>(lease.slot.target)
            || lease.context != InputContext::Drive
            || ![throttle, steering, brake].iter().all(|v| v.is_finite())
        {
            return false;
        }
        let Some(deck) = w.resource_mut::<Self>() else {
            return false;
        };
        if deck.active(lease.user) != Some(lease) {
            return false;
        }
        deck.driving.insert(lease.slot.target, lease);
        let Some(v) = w.get_mut::<crate::physics::Vehicle>(lease.slot.target) else {
            return false;
        };
        v.throttle = throttle.clamp(-1., 1.);
        v.steering = steering.clamp(-1., 1.);
        v.brake = brake.clamp(0., 1.);
        true
    }
    fn neutralize(&mut self, w: &mut World) {
        let stack = &self.stack;
        self.driving.retain(|&target, lease| {
            if stack.get(&lease.user).and_then(|s| s.last()) == Some(lease) {
                return true;
            }
            if let Some(v) = w.get_mut::<crate::physics::Vehicle>(target) {
                v.throttle = 0.;
                v.steering = 0.;
                v.brake = 0.;
            }
            false
        });
    }
    pub fn active(&self, user: Entity) -> Option<Lease> {
        self.stack.get(&user)?.last().copied()
    }
    pub fn occupant(&self, slot: Slot) -> Option<Entity> {
        self.occupied.get(&slot).map(|v| v.user)
    }
    /// Verify the exact lease, including generation, before relinquishing it.
    pub fn release(&mut self, v: Lease) -> bool {
        if self.occupied.get(&v.slot) != Some(&v) {
            return false;
        }
        self.occupied.remove(&v.slot);
        if let Some(stack) = self.stack.get_mut(&v.user) {
            stack.retain(|&held| held != v);
            if stack.is_empty() {
                self.stack.remove(&v.user);
            }
        }
        true
    }
    pub fn prune(&mut self, w: &World) {
        let expired = self
            .occupied
            .values()
            .filter(|l| !w.contains(l.user) || !w.contains(l.slot.target))
            .copied()
            .collect::<Vec<_>>();
        for v in expired {
            self.release(v);
        }
    }
}

#[derive(Default, Clone, Reflect)]
pub struct Fact {
    pub key: String,
    pub value: i64,
}
#[derive(Default, Resource, Clone, Reflect)]
pub struct Facts {
    pub entries: Vec<Fact>,
}
impl Facts {
    pub fn value(&self, key: &str) -> i64 {
        self.entries
            .iter()
            .find(|v| v.key == key)
            .map_or(0, |v| v.value)
    }
    pub fn set(&mut self, key: &str, value: i64) {
        if let Some(v) = self.entries.iter_mut().find(|v| v.key == key) {
            v.value = value;
        } else {
            self.entries.push(Fact {
                key: key.into(),
                value,
            })
        }
    }
}
#[derive(Clone, Reflect, Default, PartialEq, Eq, Debug)]
pub enum Cue {
    #[default]
    Wait,
    Dialogue(String),
    /// A blocking choice. next and otherwise hold the two destinations.
    Choice {
        prompt: String,
        accept: String,
        decline: String,
    },
    Camera(String),
    Action(String),
    Award {
        key: String,
        amount: i64,
    },
}
#[derive(Clone, Default, Reflect)]
pub struct Beat {
    /// Non-empty conditions wait for the threshold, or take the optional
    /// alternative. All jump indices are one-based and strictly forward.
    pub condition: String,
    pub minimum: i64,
    pub otherwise: u32,
    pub cue: Cue,
    pub duration: u32,
    pub next: u32,
}
#[derive(Clone, Default, Component, Reflect)]
pub struct Sequence {
    pub beats: Vec<Beat>,
    pub cursor: u32,
    pub remaining: u32,
    pub paused: bool,
    pub skip: bool,
    pub cancelled: bool,
    pub awaiting_choice: bool,
}
#[derive(Debug, Clone)]
pub struct Started {
    pub actor: Entity,
    pub beat: u32,
    pub cue: Cue,
}
impl Sequence {
    pub fn valid(&self) -> bool {
        (!self.awaiting_choice || self.remaining == 0 && self.choice().is_some())
            && self.beats.len() <= 4096
            && self.cursor as usize <= self.beats.len()
            && (self.remaining == 0
                || self
                    .beats
                    .get(self.cursor as usize)
                    .is_some_and(|b| self.remaining <= b.duration))
            && self.beats.iter().enumerate().all(|(i, b)| {
                [b.otherwise, b.next]
                    .iter()
                    .all(|&n| n == 0 || (n as usize > i + 1 && n as usize <= self.beats.len() + 1))
                    && match &b.cue {
                        Cue::Choice {
                            prompt,
                            accept,
                            decline,
                        } => {
                            b.duration == 0
                                && b.condition.is_empty()
                                && b.next != 0
                                && b.otherwise != 0
                                && b.next != b.otherwise
                                && [prompt, accept, decline]
                                    .iter()
                                    .all(|s| !s.trim().is_empty())
                                && prompt.chars().count() <= 160
                                && accept.chars().count() <= 36
                                && decline.chars().count() <= 36
                        }
                        _ => true,
                    }
                    && !matches!(&b.cue,Cue::Award{key,..}if key.trim().is_empty())
            })
    }
    pub fn choice(&self) -> Option<(&str, &str, &str)> {
        if !self.awaiting_choice || self.finished() {
            return None;
        }
        let Cue::Choice {
            prompt,
            accept,
            decline,
        } = &self.beats.get(self.cursor as usize)?.cue
        else {
            return None;
        };
        Some((prompt, accept, decline))
    }
    /// The observed beat guards against double clicks and stale UI commands.
    /// Effects at the destination execute on the next simulation step.
    pub fn choose(&mut self, beat: u32, accept: bool) -> Result<(), &'static str> {
        if !self.valid() || self.choice().is_none() || self.cursor != beat || self.paused {
            return Err("Dialogue choice expired or paused");
        }
        let step = &self.beats[self.cursor as usize];
        self.cursor = if accept { step.next } else { step.otherwise } - 1;
        self.awaiting_choice = false;
        self.skip = false;
        Ok(())
    }
    pub fn finished(&self) -> bool {
        self.cancelled || self.cursor as usize >= self.beats.len()
    }
    /// Called with elapsed simulation ticks. Skipping consumes cosmetic
    /// waits while honoring conditions and applying each award exactly once.
    pub fn advance(&mut self, ticks: u64, facts: &mut Facts, emit: impl FnMut(u32, &Cue)) {
        self.advance_inner(ticks, facts, false, emit)
    }
    /// Dialogue-only pulses cannot award items or execute actor actions.
    pub fn advance_dialogue(&mut self, ticks: u64, facts: &mut Facts, emit: impl FnMut(u32, &Cue)) {
        self.advance_inner(ticks, facts, true, emit)
    }
    fn advance_inner(
        &mut self,
        mut ticks: u64,
        facts: &mut Facts,
        dialogue_only: bool,
        mut emit: impl FnMut(u32, &Cue),
    ) {
        if self.paused || self.awaiting_choice || self.finished() || !self.valid() {
            return;
        }
        let skip = std::mem::take(&mut self.skip);
        while let Some(b) = self.beats.get(self.cursor as usize) {
            if dialogue_only && matches!(b.cue, Cue::Award { .. } | Cue::Action(_)) {
                break;
            }
            if self.remaining == 0 {
                if !b.condition.is_empty() && facts.value(&b.condition) < b.minimum {
                    if b.otherwise == 0 {
                        break;
                    }
                    self.cursor = b.otherwise - 1;
                    continue;
                }
                if matches!(b.cue, Cue::Choice { .. }) {
                    self.awaiting_choice = true;
                    emit(self.cursor, &b.cue);
                    return;
                }
                if let Cue::Award { key, amount } = &b.cue {
                    facts.set(key, facts.value(key).saturating_add(*amount));
                }
                if !skip || matches!(b.cue, Cue::Award { .. }) {
                    emit(self.cursor, &b.cue)
                }
                self.remaining = b.duration;
            }
            let delay = u64::from(self.remaining);
            if !skip && ticks < delay {
                self.remaining -= ticks as u32;
                break;
            }
            ticks = ticks.saturating_sub(delay);
            self.remaining = 0;
            self.cursor = if b.next == 0 {
                self.cursor + 1
            } else {
                b.next - 1
            };
            if !skip && ticks == 0 && delay > 0 {
                break;
            }
        }
    }
}
pub struct ActivityPlugin;
impl Plugin for ActivityPlugin {
    fn build(self, w: &mut World, s: &mut Schedule) {
        if w.resource::<Facts>().is_none() {
            w.insert_resource(Facts::default());
        }
        if w.resource::<ControlDeck>().is_none() {
            w.insert_resource(ControlDeck::default());
        }
        crate::objectives::install_quests(s);
        s.system(
            "activity.input",
            &[],
            xrack_ecs::System::write(|w, _| actions::sample(w)).in_stage(xrack_ecs::Stage::Input),
        );
        s.system(
            "activity.character",
            &[],
            xrack_ecs::System::write(|w, _| character::drive(w))
                .in_stage(xrack_ecs::Stage::PreUpdate),
        );
        s.add("activity.advance", &[], |w, _| {
            if let Some(mut controls) = w.remove_resource::<ControlDeck>() {
                controls.prune(w);
                controls.neutralize(w);
                w.insert_resource(controls);
            }
            let Some(&time) = w.resource::<FixedTime>() else {
                return;
            };
            timer::advance_timers(w, time.tick);
            crate::atlas::advance_sprites(w, time.tick);
            let mut order = w
                .ordered::<Sequence>()
                .map(|(e, _)| (w.get::<PersistentId>(e).copied(), e))
                .collect::<Vec<_>>();
            order.sort_by_key(|v| v.0);
            let Some(mut facts) = w.remove_resource::<Facts>() else {
                return;
            };
            for (key, e) in order {
                if !crate::play::LocalStep::active(w, e) {
                    continue;
                }
                let dt = if key.is_some() {
                    let Some(v) = w.get::<SimStep>(e).filter(|v| v.tick == time.tick) else {
                        continue;
                    };
                    v.elapsed
                } else {
                    1
                };
                let mut events = Vec::new();
                let dt = dt.saturating_mul(u64::from(crate::play::LocalStep::count(w, e)));
                if let Some(seq) = w.get_mut::<Sequence>(e) {
                    seq.advance(dt, &mut facts, |beat, c| {
                        events.push(Started {
                            actor: e,
                            beat,
                            cue: c.clone(),
                        })
                    });
                }
                for event in events {
                    w.send(event);
                }
            }
            w.insert_resource(facts);
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revoked_driver_cannot_leave_throttle_latched() -> Result<(), crate::GameError> {
        use crate::physics::Vehicle;
        let mut app = crate::GameApp::new(std::time::Duration::from_millis(10))?;
        app.add_plugin(ActivityPlugin)?;
        let driver = app.world.spawn((Sequence::default(),));
        let other = app.world.spawn((Sequence::default(),));
        let car = app.world.spawn((Vehicle::default(),));
        let seat = Slot {
            target: car,
            index: 0,
        };
        let lease =
            ControlDeck::acquire(&mut app.world, driver, seat, InputContext::Drive).unwrap();
        assert!(
            ControlDeck::acquire(
                &mut app.world,
                other,
                Slot { index: 1, ..seat },
                InputContext::Drive
            )
            .is_none()
        );
        assert!(ControlDeck::drive(&mut app.world, lease, 1., 0., 0.));
        app.step()?;
        assert_eq!(app.world.get::<Vehicle>(car).unwrap().throttle, 1.);
        app.world.despawn(driver);
        app.step()?;
        assert_eq!(app.world.get::<Vehicle>(car).unwrap().throttle, 0.);
        assert!(!ControlDeck::drive(&mut app.world, lease, 1., 0., 0.));
        assert!(ControlDeck::acquire(&mut app.world, other, seat, InputContext::Drive).is_some());
        Ok(())
    }
    #[test]
    fn preemption_and_generational_lease() {
        let mut deck = ControlDeck::default();
        let mut w = World::new();
        let [a, b, target, camera] = std::array::from_fn(|_| w.spawn((Sequence::default(),)));
        let slot = Slot { target, index: 0 };
        let old = deck.enter(&w, a, slot, InputContext::Drive).unwrap();
        assert!(deck.enter(&w, b, slot, InputContext::Drive).is_none());
        deck.enter(
            &w,
            a,
            Slot {
                target: camera,
                index: 0,
            },
            InputContext::Cinematic,
        )
        .unwrap();
        w.despawn(camera);
        deck.prune(&w);
        assert_eq!(deck.active(a), Some(old));
        assert!(deck.release(old));
        deck.enter(&w, a, slot, InputContext::Drive).unwrap();
        assert!(!deck.release(old));
        assert_eq!(deck.occupant(slot), Some(a));
    }
    #[test]
    fn resume_in_the_middle_of_an_award_then_skip() -> Result<(), Box<dyn std::error::Error>> {
        use xrack_ecs::Inspection;
        let mut f = Facts::default();
        let mut t = Sequence {
            beats: vec![
                Beat {
                    condition: "ready".into(),
                    minimum: 1,
                    cue: Cue::Award {
                        key: "count".into(),
                        amount: 3,
                    },
                    duration: 10,
                    ..Default::default()
                },
                Beat {
                    cue: Cue::Camera("close".into()),
                    duration: 3,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        t.advance(3, &mut f, |_, _| panic!());
        f.set("ready", 1);
        t.advance(2, &mut f, |_, _| {});
        assert_eq!(t.remaining, 8);
        let mut t = Sequence::from_fields(&Inspection::collect(&t).stored)?;
        t.skip = true;
        t.advance(1, &mut f, |_, _| panic!());
        assert!(t.finished());
        assert_eq!(f.value("count"), 3);
        t.beats[0].next = 1;
        assert!(!t.valid());
        Ok(())
    }
}

#[test]
fn branching_dialogue_survives_save_and_requires_explicit_choice()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let mut seq = Sequence {
        beats: vec![
            Beat {
                cue: Cue::Choice {
                    prompt: "Cross the ford?".into(),
                    accept: "Cross".into(),
                    decline: "Detour".into(),
                },
                next: 2,
                otherwise: 3,
                ..Default::default()
            },
            Beat {
                cue: Cue::Award {
                    key: "ford".into(),
                    amount: 1,
                },
                next: 4,
                ..Default::default()
            },
            Beat {
                cue: Cue::Award {
                    key: "detour".into(),
                    amount: 1,
                },
                ..Default::default()
            },
        ],
        skip: true,
        ..Default::default()
    };
    assert!(seq.valid());
    let mut facts = Facts::default();
    let mut starts = 0;
    seq.advance(100, &mut facts, |_, _| starts += 1);
    assert_eq!(starts, 1);
    assert_eq!(seq.choice().unwrap().0, "Cross the ford?");
    for accept in [true, false] {
        let mut copy = Sequence::from_fields(&Inspection::collect(&seq).stored)?;
        let mut facts = Facts::default();
        copy.advance(50, &mut facts, |_, _| panic!("Repeated dialogue"));
        assert!(copy.choose(1, accept).is_err());
        copy.choose(0, accept)?;
        assert!(copy.choose(0, accept).is_err());
        copy.advance(10, &mut facts, |_, _| {});
        assert_eq!(facts.value("ford"), i64::from(accept));
        assert_eq!(facts.value("detour"), i64::from(!accept));
        assert!(copy.finished());
    }
    Ok(())
}
