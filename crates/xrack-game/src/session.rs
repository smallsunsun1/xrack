//! Fixed-tick contract for a headless app, a native runtime or an authored
//! session. The owner controls the meaning of a step and the checkpoint data.
use crate::{FixedTime, GameApp, GameError, GameHost};

use std::time::Duration;

/// Integer fixed-step planning for native and browser hosts. Only the host
/// clock is reset on suspension. Fractional time survives a stalled frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePlan {
    pub steps: u32,
    pub remainder: Duration,
    pub dropped: Duration,
}
impl FramePlan {
    pub fn new(
        delta: Duration,
        lag: Duration,
        elapsed: Duration,
        limit: u32,
    ) -> Result<Self, GameError> {
        if delta.is_zero() || lag >= delta || limit == 0 {
            return Err(GameError::InvalidStep);
        }
        let total = lag.saturating_add(elapsed);
        let nanos = total.as_nanos();
        let steps = (nanos / delta.as_nanos()).min(u128::from(limit)) as u32;
        let rest = nanos % delta.as_nanos();
        let remainder = Duration::new((rest / 1_000_000_000) as u64, (rest % 1_000_000_000) as u32);
        Ok(Self {
            steps,
            remainder,
            dropped: total - remainder - delta * steps,
        })
    }
    pub fn player(clock: FixedTime, lag: Duration, elapsed: Duration) -> Result<Self, GameError> {
        const LIMIT: u32 = 8;
        let accepted = elapsed.min(clock.delta.saturating_mul(LIMIT));
        let mut plan = Self::new(clock.delta, lag, accepted, LIMIT)?;
        plan.dropped += elapsed - accepted;
        Ok(plan)
    }
}
impl FixedTime {
    pub fn next_tick(self) -> Result<Self, GameError> {
        if self.delta.is_zero() {
            return Err(GameError::InvalidStep);
        }
        Ok(Self {
            tick: self
                .tick
                .checked_add(1)
                .ok_or_else(|| GameError::Host("Simulation tick overflow".into()))?,
            ..self
        })
    }
    pub fn elapsed_ms(self) -> u64 {
        (self.delta.as_nanos().saturating_mul(self.tick.into()) / 1_000_000)
            .min(u128::from(u64::MAX)) as u64
    }
}

/// Complete simulation bookkeeping before returning a deferred presentation
/// error. A failure in a simulation callback takes precedence because the
/// caller must then retire the incomplete world.
#[doc(hidden)]
#[inline]
pub fn after_simulation<T>(
    result: Result<(), GameError>,
    commit: impl FnOnce() -> Result<T, GameError>,
) -> Result<T, GameError> {
    match result {
        Ok(()) => commit(),
        Err(error @ GameError::Presentation(_)) => {
            commit()?;
            Err(error)
        }
        Err(error) => Err(error),
    }
}

pub trait GameSession {
    fn clock(&self) -> FixedTime;
    fn simulation_state(&self) -> crate::SimulationState;
    fn is_paused(&self) -> bool {
        self.simulation_state() != crate::SimulationState::Running
    }
    fn set_paused(&mut self, paused: bool);
    /// One explicit debugger or replay step, even on a paused session.
    fn fixed_step(&mut self) -> Result<(), GameError>;

    fn step_checked(&mut self) -> Result<FixedTime, GameError> {
        self.simulation_state().ensure_committed()?;
        let expected = self.clock().next_tick()?;
        after_simulation(self.fixed_step(), || {
            self.simulation_state().ensure_committed()?;
            if self.clock() != expected {
                return Err(GameError::Host(format!(
                    "Expected clock {expected:?}, got {:?}",
                    self.clock()
                )));
            }
            Ok(expected)
        })
    }

    /// Wall-clock hosts honor pause and breakpoints between committed ticks.
    /// Consumers such as audio see every step, including a final paused step.
    fn run_steps(
        &mut self,
        count: u32,
        committed: impl FnMut(&mut Self, FixedTime),
    ) -> Result<u32, GameError>
    where
        Self: Sized,
    {
        run_batch(self, count, committed)
    }
    /// Drive a host to an absolute tick. Check the entire catch-up request
    /// before dispatching input. Honor breakpoints between committed steps.
    fn drive_to(&mut self, target: u64, limit: u32) -> Result<u32, GameError> {
        let remaining = target.saturating_sub(self.clock().tick);
        if remaining > u64::from(limit) {
            return Err(GameError::Host("Excessive simulation catch-up".into()));
        }
        run_batch(self, remaining as u32, |_, _| {})
    }
}

fn run_batch<S: GameSession + ?Sized>(
    session: &mut S,
    count: u32,
    mut committed: impl FnMut(&mut S, FixedTime),
) -> Result<u32, GameError> {
    session.simulation_state().ensure_committed()?;
    session
        .clock()
        .tick
        .checked_add(u64::from(count))
        .ok_or_else(|| GameError::Host("Simulation tick overflow".into()))?;
    let mut completed = 0;
    while completed < count && !session.is_paused() {
        after_simulation(session.step_checked().map(drop), || {
            let clock = session.clock();
            committed(session, clock);
            completed += 1;
            Ok(())
        })?;
    }
    Ok(completed)
}
impl GameSession for crate::RunningGame {
    fn clock(&self) -> FixedTime {
        self.app.time()
    }
    fn simulation_state(&self) -> crate::SimulationState {
        self.app.simulation_state()
    }
    fn set_paused(&mut self, paused: bool) {
        self.app.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), GameError> {
        self.app.step()
    }
}

impl<H: GameHost> GameSession for GameApp<H> {
    fn clock(&self) -> FixedTime {
        self.time()
    }
    fn simulation_state(&self) -> crate::SimulationState {
        GameApp::simulation_state(self)
    }
    fn set_paused(&mut self, paused: bool) {
        self.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), GameError> {
        self.step()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn frame_planning_keeps_phase_and_breakpoints_stop_a_batch() {
        let dt = Duration::from_millis;
        let mut app = GameApp::new(dt(20)).unwrap();
        let plan = FramePlan::player(app.clock(), dt(15), dt(235)).unwrap();
        assert_eq!(
            (plan.steps, plan.remainder, plan.dropped),
            (8, dt(15), dt(75))
        );
        let mut ticks = Vec::new();
        assert_eq!(
            app.run_steps(plan.steps, |s, t| {
                ticks.push(t.tick);
                if t.tick == 2 {
                    s.set_paused(true);
                }
            })
            .unwrap(),
            2
        );
        assert_eq!(ticks, [1, 2]);
        assert_eq!(app.step_checked().unwrap().elapsed_ms(), 60);
        assert!(FramePlan::new(dt(0), dt(0), dt(30), 1).is_err());
        let mut end = GameApp::resume_world(
            FixedTime {
                tick: u64::MAX - 1,
                delta: dt(20),
            },
            (),
            xrack_ecs::World::new(),
        )
        .unwrap();
        assert!(end.run_steps(2, |_, _| panic!()).is_err());
        assert_eq!(end.time().tick, u64::MAX - 1);
    }

    #[test]
    fn bounded_drive_respects_pause_and_explicit_steps() {
        let mut game = GameApp::new(Duration::from_millis(20)).unwrap();
        assert!(game.drive_to(6, 5).is_err());
        assert_eq!(game.clock().tick, 0);
        assert_eq!(game.drive_to(3, 5).unwrap(), 3);
        game.set_paused(true);
        assert_eq!(game.drive_to(4, 1).unwrap(), 0);
        assert_eq!(game.step_checked().unwrap().tick, 4);
        assert!(game.is_paused());
        game.set_paused(false);
        assert_eq!(game.drive_to(2, 1).unwrap(), 0);
        assert_eq!(game.drive_to(5, 1).unwrap(), 1);
    }
}

/// One dedicated Tokio blocking task owns a simulation. Only inputs and
/// output snapshots cross the thread boundary. A second command is refused
/// until the host collects the first one, including after a wait timeout.
#[cfg(not(target_arch = "wasm32"))]
pub struct StepWorker<I, O> {
    requests: std::sync::mpsc::SyncSender<I>,
    replies: std::sync::mpsc::Receiver<std::io::Result<O>>,
    pending: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl<I: Send + 'static, O: Send + 'static> StepWorker<I, O> {
    /// Drop the worker before shutting down the host runtime. Construction
    /// happens on the worker so the state itself can contain thread-local data.
    pub fn spawn<S: 'static>(
        runtime: &tokio::runtime::Handle,
        build: impl FnOnce() -> std::io::Result<S> + Send + 'static,
        mut step: impl FnMut(&mut S, I) -> std::io::Result<O> + Send + 'static,
    ) -> Self {
        let (requests, input) = std::sync::mpsc::sync_channel(1);
        let (output, replies) = std::sync::mpsc::sync_channel(1);
        runtime.spawn_blocking(move || {
            let Ok(first) = input.recv() else {
                return;
            };
            let mut state = match build() {
                Ok(state) => state,
                Err(e) => {
                    let _ = output.send(Err(e));
                    return;
                }
            };
            for command in std::iter::once(first).chain(input) {
                let result = step(&mut state, command);
                let failed = result.is_err();
                if output.send(result).is_err() || failed {
                    break;
                }
            }
        });
        Self {
            requests,
            replies,
            pending: false,
        }
    }

    pub fn submit(&mut self, input: I) -> Result<(), std::sync::mpsc::TrySendError<I>> {
        if self.pending {
            return Err(std::sync::mpsc::TrySendError::Full(input));
        }
        self.requests.try_send(input)?;
        self.pending = true;
        Ok(())
    }

    /// A zero timeout polls without blocking. Never replace a late frame
    /// with an older snapshot. On a timeout the request remains pending.
    pub fn receive(&mut self, timeout: std::time::Duration) -> std::io::Result<Option<O>> {
        use std::sync::mpsc::RecvTimeoutError;
        if !self.pending {
            return Ok(None);
        }
        match self.replies.recv_timeout(timeout) {
            Ok(result) => {
                self.pending = false;
                result.map(Some)
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                self.pending = false;
                Err(std::io::Error::other("Simulation worker stopped"))
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn worker_keeps_one_inflight_step_and_owns_local_state() -> std::io::Result<()> {
    use std::{io, rc::Rc, time::Duration};
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let mut worker = StepWorker::spawn(
        runtime.handle(),
        || Ok(Rc::new(10u32)),
        |counter, amount: u32| {
            *Rc::make_mut(counter) += amount;
            Ok(**counter)
        },
    );
    worker.submit(2).unwrap();
    assert!(matches!(
        worker.submit(3),
        Err(std::sync::mpsc::TrySendError::Full(3))
    ));
    assert_eq!(worker.receive(Duration::from_secs(2))?, Some(12));
    worker.submit(5).unwrap();
    assert_eq!(worker.receive(Duration::from_secs(2))?, Some(17));
    assert_eq!(worker.receive(Duration::ZERO)?, None);
    let mut bad = StepWorker::spawn(
        runtime.handle(),
        || Err::<(), _>(io::Error::other("build failed")),
        |_, ()| Ok(()),
    );
    bad.submit(()).unwrap();
    assert_eq!(
        bad.receive(Duration::from_secs(2)).unwrap_err().to_string(),
        "build failed"
    );
    Ok(())
}
