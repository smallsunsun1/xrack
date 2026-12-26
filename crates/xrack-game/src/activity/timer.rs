//! Fixed-step actor timers. Serialize progress with the owning entity.
//! Coalesce elapsed periods when a streamed actor resumes a reduced tick.
use super::{Component, Entity, PersistentId, Reflect, SimStep, World};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Component, Reflect)]
pub struct ActorTimer {
    /// Zero stops the timer. A positive interval schedules a repeat.
    pub remaining: u32,
    pub interval: u32,
    pub fired: u32,
    pub paused: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerElapsed {
    pub actor: Entity,
    pub count: u32,
    pub total: u32,
}
impl ActorTimer {
    pub fn start(&mut self, ticks: u32, repeat: bool) -> Result<(), &'static str> {
        if ticks == 0 {
            return Err("Timer duration must be positive");
        }
        *self = Self {
            remaining: ticks,
            interval: if repeat { ticks } else { 0 },
            ..Default::default()
        };
        Ok(())
    }
    pub fn stop(&mut self) {
        self.remaining = 0;
        self.interval = 0;
        self.paused = false;
    }
    pub fn advance(&mut self, ticks: u64) -> u32 {
        if self.remaining == 0 || self.paused || ticks == 0 {
            return 0;
        }
        let Some(extra) = ticks.checked_sub(u64::from(self.remaining)) else {
            self.remaining -= ticks as u32;
            return 0;
        };
        let n = if self.interval == 0 {
            self.remaining = 0;
            1
        } else {
            let period = u64::from(self.interval);
            self.remaining = self.interval - (extra % period) as u32;
            (extra / period + 1).min(u64::from(u32::MAX)) as u32
        };
        self.fired = self.fired.saturating_add(n);
        n
    }
}
pub(super) fn advance_timers(world: &mut World, tick: u64) {
    let mut due = world
        .ordered::<ActorTimer>()
        .filter_map(|(actor, timer)| {
            if !crate::play::LocalStep::active(world, actor) || timer.remaining == 0 || timer.paused
            {
                return None;
            }
            let id = world.get::<PersistentId>(actor).copied();
            let elapsed = if id.is_some() {
                world
                    .get::<SimStep>(actor)
                    .filter(|s| s.tick == tick)?
                    .elapsed
            } else {
                1
            };
            Some((
                id,
                actor,
                elapsed.saturating_mul(u64::from(crate::play::LocalStep::count(world, actor))),
            ))
        })
        .collect::<Vec<_>>();
    due.sort_by_key(|row| row.0);
    for (_, actor, dt) in due {
        if let Some(timer) = world.get_mut::<ActorTimer>(actor) {
            let count = timer.advance(dt);
            let total = timer.fired;
            if count > 0 {
                world.send(TimerElapsed {
                    actor,
                    count,
                    total,
                });
            }
        }
    }
}
#[test]
fn reduced_ticks_preserve_phase_and_stop_after_one_shot() {
    let mut t = ActorTimer::default();
    t.start(5, true).unwrap();
    assert_eq!(t.advance(17), 3);
    assert_eq!(t.remaining, 3);
    t.paused = true;
    assert_eq!(t.advance(50), 0);
    let prior = t;
    assert!(t.start(0, false).is_err());
    assert_eq!(t, prior);
    t.paused = false;
    assert_eq!(t.advance(3), 1);
    assert_eq!((t.remaining, t.fired), (5, 4));
    t.start(1, false).unwrap();
    assert_eq!(t.advance(u64::MAX), 1);
    assert_eq!(t.advance(500), 0);
    t.start(1, true).unwrap();
    assert_eq!(t.advance(u64::MAX), u32::MAX);
    t.stop();
    assert_eq!(t.advance(1), 0);
}
