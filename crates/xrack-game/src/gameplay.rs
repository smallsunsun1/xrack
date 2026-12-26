//! Fixed-step gameplay primitives. No wall clock or scene dependencies.
use std::collections::BTreeMap;
use xrack_ecs::{Component, Entity, System, Write};

/// Fixed-step countdown for temporary entities. Register Self::system once
/// in the schedule that advances the simulation clock, never in a draw pass.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifetime {
    remaining: u32,
    despawn: bool,
}

/// Published once when the countdown reaches zero. For automatic despawn,
/// the handle identifies the old entity and can already be stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expired(pub Entity);

impl Lifetime {
    /// Expire after this many steps (at least one), leaving cleanup to the game.
    pub fn notify_after(ticks: u32) -> Self {
        Self {
            remaining: ticks.max(1),
            despawn: false,
        }
    }
    /// As above, also despawn at the end of the system's wave.
    pub fn despawn_after(ticks: u32) -> Self {
        Self {
            despawn: true,
            ..Self::notify_after(ticks)
        }
    }
    pub fn remaining(self) -> u32 {
        self.remaining
    }
    pub fn system() -> System {
        System::par_each::<(Write<Self>,)>(|id, (mut life,), out| {
            if life.remaining == 0 {
                return;
            }
            life.remaining -= 1;
            if life.remaining == 0 {
                out.send(Expired(id));
                if life.despawn {
                    out.despawn(id);
                }
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ability {
    pub cost: u32,
    pub cooldown: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastError {
    Disabled,
    CoolingDown,
    InsufficientMana,
}
impl Ability {
    pub fn check(self, mana: u32, remaining: u32, enabled: bool) -> Result<(), CastError> {
        use xrack_runtime::world::CastGate;
        match xrack_runtime::native::gameplay::check(
            enabled,
            remaining.into(),
            1,
            mana.into(),
            self.cost.into(),
        ) {
            CastGate::Disabled | CastGate::Empty => Err(CastError::Disabled),
            CastGate::CoolingDown => Err(CastError::CoolingDown),
            CastGate::Insufficient => Err(CastError::InsufficientMana),
            CastGate::Ready => Ok(()),
        }
    }
    /// Validate range and target in the game before committing either cost.
    pub fn commit(
        self,
        mana: &mut u32,
        remaining: &mut u32,
        enabled: bool,
    ) -> Result<(), CastError> {
        self.check(*mana, *remaining, enabled)?;
        *mana -= self.cost;
        *remaining = self.cooldown;
        Ok(())
    }
}

pub use xrack_runtime::native::gameplay::{Effect, Stacking};
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Effects<K>(BTreeMap<K, Effect>);
impl<K> Default for Effects<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}
impl<K: Ord + Copy> Effects<K> {
    pub fn get(&self, key: K) -> Option<Effect> {
        self.0.get(&key).copied()
    }
    pub fn apply(&mut self, key: K, strength: u32, ticks: u32, policy: Stacking) {
        let incoming = Effect {
            strength,
            remaining: ticks,
        };
        if let Some(merged) = incoming.merge(self.get(key), policy) {
            self.0.insert(key, merged);
        }
    }
    pub fn remove(&mut self, key: K) -> Option<Effect> {
        self.0.remove(&key)
    }
    pub fn consume(&mut self, key: K, amount: u32) -> u32 {
        let Some(effect) = self.0.get_mut(&key) else {
            return 0;
        };
        let used = effect.strength.min(amount);
        effect.strength -= used;
        if effect.strength == 0 {
            self.0.remove(&key);
        }
        used
    }
    /// Expire effects in key order. Call at the same phase every tick.
    pub fn advance(&mut self, ticks: u32, mut expired: impl FnMut(K)) {
        self.0.retain(|&key, effect| {
            if effect.advance(ticks) {
                expired(key);
                false
            } else {
                true
            }
        })
    }
}

pub use xrack_runtime::native::behavior::{Behavior, Outcome};

/// Count events, or use observe() to wait for an uninterrupted condition.
/// Completion is latched until reset so a reward cannot be issued twice.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    target: u32,
    progress: u32,
}
impl Trigger {
    pub fn new(target: u32) -> Self {
        Self {
            target: target.max(1),
            progress: 0,
        }
    }
    pub fn progress(self) -> u32 {
        self.progress
    }
    pub fn target(self) -> u32 {
        self.target
    }
    pub fn done(self) -> bool {
        self.progress == self.target
    }
    pub fn reset(&mut self) {
        self.progress = 0
    }
    pub fn credit(&mut self, count: u32) -> bool {
        if self.done() {
            return false;
        }
        self.progress = self.progress.saturating_add(count).min(self.target);
        self.done()
    }
    pub fn observe(&mut self, active: bool) -> bool {
        if !active && !self.done() {
            self.reset();
            return false;
        }
        self.credit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cast_is_atomic() {
        let a = Ability {
            cost: 18,
            cooldown: 20,
        };
        let (mut mana, mut remaining) = (22, 0);
        assert_eq!(
            a.commit(&mut mana, &mut remaining, false),
            Err(CastError::Disabled)
        );
        a.commit(&mut mana, &mut remaining, true).unwrap();
        assert_eq!(
            a.commit(&mut mana, &mut remaining, true),
            Err(CastError::CoolingDown)
        );
        assert_eq!((mana, remaining), (4, 20));
        remaining = 0;
        assert_eq!(
            a.commit(&mut mana, &mut remaining, true),
            Err(CastError::InsufficientMana)
        );
        assert_eq!((mana, remaining), (4, 0));
    }
    #[test]
    fn timed_strength_and_deterministic_expiry() {
        let mut e = Effects::default();
        e.apply(2, 55, 80, Stacking::Replace);
        e.apply(2, 9, 30, Stacking::Strongest);
        assert_eq!(e.consume(2, 10), 10);
        assert_eq!(
            e.get(2),
            Some(Effect {
                strength: 45,
                remaining: 80
            })
        );
        e.apply(1, 8, 80, Stacking::Replace);
        e.apply(1, 8, 80, Stacking::Add { cap: 12 });
        assert_eq!(e.get(1).unwrap().strength, 12);
        let mut expired = vec![];
        e.advance(79, |k| expired.push(k));
        assert!(expired.is_empty());
        e.advance(1, |k| expired.push(k));
        assert_eq!(expired, [1, 2]);
        assert_eq!(e.consume(1, 9), 0);
    }
    #[test]
    fn selectors_preempt_and_triggers_do_not_repeat() {
        use Behavior::*;
        use Outcome::*;
        let tree = Selector(vec![Sequence(vec![Leaf(1), Leaf(2)]), Leaf(3)]);
        let mut trace = vec![];
        assert_eq!(
            tree.tick(|&k| {
                trace.push(k);
                if k == 1 { Failure } else { Running }
            }),
            Running
        );
        assert_eq!(trace, [1, 3]);
        trace.clear();
        assert_eq!(
            tree.tick(|&k| {
                trace.push(k);
                Success
            }),
            Success
        );
        assert_eq!(trace, [1, 2]);
        let mut t = Trigger::new(2);
        for active in [true, false, true] {
            assert!(!t.observe(active))
        }
        assert!(t.observe(true));
        assert!(!t.observe(false) && !t.credit(u32::MAX));
        t.reset();
        assert!(t.credit(3));
    }
}
