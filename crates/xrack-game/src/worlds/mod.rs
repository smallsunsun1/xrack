//! Independent game worlds on one owner thread. Each mount owns its entire
//! session, including the ECS schedule, AI caches, event streams and physics.
//! A PhysicsSpace only partitions solvers inside one such world.
mod mailbox;
mod parallel;
pub use parallel::ParallelSession;
mod session;
mod suspension;
pub use suspension::SuspendedWorld;
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod tests;
use crate::{GameError, SceneStatus, play::SceneWorld, session::FramePlan};
pub(crate) use mailbox::Event;
use mailbox::Message;
pub use mailbox::{PostError, WorldSender};
pub use session::WorldSession;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    sync::mpsc,
    time::Duration,
};
use xrack_ecs::{Resource, World};

/// Opaque, process-local identity. Never serialized or reused after reload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldId(u64);

#[derive(Resource, Clone, Copy)]
struct Context {
    id: WorldId,
    ai: bool,
}
impl WorldId {
    pub fn of(world: &World) -> Option<Self> {
        world.resource::<Context>().map(|c| c.id)
    }
    fn allocate() -> Result<Self, GameError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map(Self)
            .map_err(|_| GameError::Host("World identities exhausted".into()))
    }
}
pub fn ai_enabled(world: &World) -> bool {
    world.resource::<Context>().is_none_or(|c| c.ai)
}

/// A failed world is paused. Its siblings still get their scheduled ticks.
#[derive(Debug, Default)]
pub struct WorldReport {
    pub steps: u32,
    pub dropped: Duration,
    pub events: usize,
    pub accepted: usize,
    pub rejected: Vec<(crate::GameplayCommand, String)>,
    pub error: Option<GameError>,
}

struct Pending {
    id: WorldId,
    plan: Result<FramePlan, GameError>,
    mail: Vec<Message>,
}

struct Slot<S: WorldSession> {
    scope: xrack_runtime::SceneScope,
    session: S,
    sender: WorldSender,
    receiver: Option<mpsc::Receiver<Message>>,
    rate: u16,
    fraction: u8,
    remainder: Duration,
    closed: bool,
}

impl<S: WorldSession> Slot<S> {
    fn new(mut session: S, capacity: usize) -> Result<Self, GameError> {
        session.app().ensure_committed()?;
        session.app_mut().schedule.validate()?;
        if session.clock().delta.is_zero() {
            return Err(GameError::InvalidStep);
        }
        let id = WorldId::allocate()?;
        session
            .app_mut()
            .world
            .insert_resource(Context { id, ai: true });
        let (sender, receiver) = mailbox::channel(id, capacity);
        Ok(Self {
            scope: xrack_runtime::SceneScope::new(),
            session,
            sender,
            receiver: Some(receiver),
            rate: 100,
            fraction: 0,
            remainder: Duration::ZERO,
            closed: false,
        })
    }
    fn close(&mut self) -> Result<(), GameError> {
        if !self.closed {
            self.session.set_paused(true);
            self.session.shutdown_world()?;
            self.closed = true;
            self.scope.clear();
        }
        Ok(())
    }
    fn plan(&mut self, elapsed: Duration) -> Result<FramePlan, GameError> {
        if self.session.is_paused() {
            return Ok(FramePlan {
                steps: 0,
                remainder: self.remainder,
                dropped: Duration::ZERO,
            });
        }
        // Carry the sub-nanosecond fraction so splitting a host frame doesn't
        // change the number of ticks, even at a non-integral playback speed.
        let scaled = elapsed.as_nanos() * u128::from(self.rate) + u128::from(self.fraction);
        let nanos = scaled / 100;
        let elapsed = Duration::new(
            (nanos / 1_000_000_000)
                .try_into()
                .map_err(|_| GameError::InvalidStep)?,
            (nanos % 1_000_000_000) as u32,
        );
        let plan = FramePlan::new(
            self.session.clock().delta,
            self.remainder,
            elapsed,
            self.session.app().max_steps(),
        )?;
        if plan.steps > 0 {
            // Do this before taking a mailbox snapshot or advancing the
            // fractional clock. A rejected frame can be retried after repair.
            self.session.app_mut().validate_tick()?;
        }
        self.fraction = (scaled % 100) as u8;
        self.remainder = plan.remainder;
        Ok(plan)
    }
    fn snapshot(&self) -> Vec<Message> {
        self.receiver
            .iter()
            .flat_map(mpsc::Receiver::try_iter)
            .take(self.sender.capacity())
            .collect()
    }
    fn run(
        &mut self,
        steps: u32,
        post: Vec<Message>,
        report: &mut WorldReport,
    ) -> Result<(), GameError> {
        if steps == 0 {
            return Ok(());
        }
        self.deliver(post, report);
        for _ in 0..steps {
            crate::session::after_simulation(self.session.step_checked().map(drop), || {
                report.steps += 1;
                Ok(())
            })?;
            if self.session.is_paused() {
                break;
            }
        }
        Ok(())
    }
    fn deliver(&mut self, post: Vec<Message>, report: &mut WorldReport) {
        for message in post {
            match message {
                Message::Event(event) => {
                    self.session.app_mut().incoming.push(event);
                    report.events += 1;
                }
                Message::Command(cmd) => match self.session.issue_world_command(&cmd) {
                    Ok(()) => report.accepted += 1,
                    Err(e) => report.rejected.push((cmd, e.to_string())),
                },
            }
        }
    }
    fn fail(&mut self, report: &mut WorldReport, error: GameError) {
        if self.session.app().failed() {
            // Retire all sender clones and queued mail without unloading
            // the world. A debugger may still inspect the failed instance.
            self.receiver = None;
            self.scope.clear();
        }
        self.session.set_paused(true);
        report.error = Some(error);
    }
}
impl<S: WorldSession> Drop for Slot<S> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Mounts advance in creation order. External producers can only send to
/// the specific mount whose sender they were handed.
pub struct WorldSet<S: WorldSession = SceneWorld> {
    slots: BTreeMap<WorldId, Slot<S>>,
    capacity: usize,
}
impl<S: WorldSession> Default for WorldSet<S> {
    fn default() -> Self {
        Self::new()
    }
}
fn missing() -> GameError {
    GameError::Host("World is not mounted in this set".into())
}

impl<S: WorldSession> WorldSet<S> {
    pub fn new() -> Self {
        Self {
            slots: BTreeMap::new(),
            capacity: 256,
        }
    }
    pub fn with_capacity(capacity: std::num::NonZeroUsize) -> Self {
        Self {
            slots: BTreeMap::new(),
            capacity: capacity.get(),
        }
    }
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    pub fn ids(&self) -> impl ExactSizeIterator<Item = WorldId> + '_ {
        self.slots.keys().copied()
    }
    pub fn mount(&mut self, session: S) -> Result<WorldId, GameError> {
        let slot = Slot::new(session, self.capacity)?;
        let id = slot.sender.id();
        self.slots.insert(id, slot);
        Ok(id)
    }
    pub fn get(&self, id: WorldId) -> Option<&S> {
        self.slots.get(&id).map(|s| &s.session)
    }
    pub fn world(&self, id: WorldId) -> Option<&World> {
        Some(&self.get(id)?.app().world)
    }
    /// Owner-thread setup between frames. Use a sender instead for asynchronous work.
    pub fn world_mut(&mut self, id: WorldId) -> Option<&mut World> {
        let app = self.slots.get_mut(&id)?.session.app_mut();
        app.ensure_committed().ok()?;
        Some(&mut app.world)
    }
    pub fn status(&self, id: WorldId) -> Option<SceneStatus> {
        Some(self.get(id)?.app().scene_status())
    }
    /// A failed tick, unload, replacement or hibernation cancels workers
    /// for this mount without invalidating other mounts of the same asset.
    pub fn token(&self, id: WorldId) -> Result<xrack_runtime::SceneToken, GameError> {
        let slot = self.slots.get(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        Ok(slot.scope.token())
    }
    pub fn retain<T: 'static>(&mut self, id: WorldId, lease: T) -> Result<(), GameError> {
        let slot = self.slots.get_mut(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        slot.scope.retain(lease);
        Ok(())
    }
    pub fn sender(&self, id: WorldId) -> Result<WorldSender, GameError> {
        let slot = self.slots.get(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        Ok(slot.sender.clone())
    }
    pub fn pause(&mut self, id: WorldId, paused: bool) -> Result<(), GameError> {
        let s = &mut self.slots.get_mut(&id).ok_or_else(missing)?.session;
        if !paused {
            s.app().ensure_committed()?;
        }
        if s.is_paused() != paused {
            s.set_paused(paused);
        }
        Ok(())
    }
    /// Autonomous decisions only. Explicit orders and actions already in
    /// flight continue to use the world's regular simulation clock.
    pub fn set_ai_enabled(&mut self, id: WorldId, enabled: bool) -> Result<(), GameError> {
        let s = &mut self.slots.get_mut(&id).ok_or_else(missing)?.session;
        s.app().ensure_committed()?;
        s.app_mut()
            .world
            .resource_mut::<Context>()
            .ok_or_else(missing)?
            .ai = enabled;
        Ok(())
    }
    pub fn set_rate(&mut self, id: WorldId, percent: u16) -> Result<(), GameError> {
        if !(1..=400).contains(&percent) {
            return Err(GameError::Host(
                "World rate must be 1 to 400 percent. Use pause to suspend.".into(),
            ));
        }
        let slot = self.slots.get_mut(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        slot.rate = percent;
        Ok(())
    }
    /// Explicit debugger step. An already paused world stays paused.
    pub fn step(&mut self, id: WorldId) -> Result<WorldReport, GameError> {
        let slot = self.slots.get_mut(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        let mut report = WorldReport::default();
        let result = slot
            .session
            .app_mut()
            .validate_tick()
            .and_then(|_| slot.run(1, slot.snapshot(), &mut report));
        if let Err(error) = result {
            slot.fail(&mut report, error);
        }
        Ok(report)
    }
    /// Freeze all due inboxes before running any schedule. A send during
    /// this pass becomes eligible only on the next host advance.
    pub fn advance(&mut self, elapsed: Duration) -> BTreeMap<WorldId, WorldReport> {
        let pending = self.prepare_batch(elapsed);
        self.run_serial(pending)
    }
    fn prepare_batch(&mut self, elapsed: Duration) -> Vec<Pending> {
        self.slots
            .iter_mut()
            .map(|(&id, s)| {
                let plan = s.plan(elapsed);
                let mail = if plan.as_ref().is_ok_and(|p| p.steps > 0) {
                    s.snapshot()
                } else {
                    Vec::new()
                };
                Pending { id, plan, mail }
            })
            .collect()
    }
    fn run_serial(&mut self, pending: Vec<Pending>) -> BTreeMap<WorldId, WorldReport> {
        let mut reports = BTreeMap::new();
        for Pending { id, plan, mail } in pending {
            let Some(slot) = self.slots.get_mut(&id) else {
                continue;
            };
            let mut report = WorldReport::default();
            let result = plan.and_then(|p| {
                report.dropped = p.dropped;
                slot.run(p.steps, mail, &mut report)
            });
            if let Err(error) = result {
                slot.fail(&mut report, error);
            }
            reports.insert(id, report);
        }
        reports
    }
    /// Prepare and validate before retiring the current mount. A failed
    /// prepare leaves its identity, pending mail and progress untouched.
    pub fn replace(
        &mut self,
        id: WorldId,
        prepare: impl FnOnce() -> std::io::Result<S>,
    ) -> Result<WorldId, GameError> {
        if !self.slots.contains_key(&id) {
            return Err(missing());
        }
        let next = Slot::new(
            prepare().map_err(|e| GameError::Host(e.to_string()))?,
            self.capacity,
        )?;
        let new_id = next.sender.id();
        self.unload(id)?;
        self.slots.insert(new_id, next);
        Ok(new_id)
    }
    pub fn unload(&mut self, id: WorldId) -> Result<(), GameError> {
        self.slots.get_mut(&id).ok_or_else(missing)?.close()?;
        self.slots.remove(&id);
        Ok(())
    }
}
