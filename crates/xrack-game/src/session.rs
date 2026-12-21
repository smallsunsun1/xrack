//! Fixed-tick contract for a headless app, a native runtime or an authored
//! session. The owner controls the meaning of a step and the checkpoint data.
use crate::{FixedTime, GameApp, GameError, GameHost};

pub trait GameSession {
    fn clock(&self) -> FixedTime;
    fn is_paused(&self) -> bool;
    fn set_paused(&mut self, paused: bool);
    /// One explicit debugger or replay step, even on a paused session.
    fn fixed_step(&mut self) -> Result<(), GameError>;

    fn step_checked(&mut self) -> Result<FixedTime, GameError> {
        let mut expected = self.clock();
        expected.tick = expected
            .tick
            .checked_add(1)
            .ok_or_else(|| GameError::Host("Simulation tick overflow".into()))?;
        self.fixed_step()?;
        if self.clock() != expected {
            return Err(GameError::Host(format!(
                "Expected clock {expected:?}, got {:?}",
                self.clock()
            )));
        }
        Ok(expected)
    }

    /// Drive a host to an absolute tick. Check the entire catch-up request
    /// before dispatching input. Honor breakpoints between committed steps.
    fn drive_to(&mut self, target: u64, limit: u32) -> Result<u32, GameError> {
        let remaining = target.saturating_sub(self.clock().tick);
        if remaining > u64::from(limit) {
            return Err(GameError::Host("Excessive simulation catch-up".into()));
        }
        let mut completed = 0;
        while self.clock().tick < target && !self.is_paused() {
            self.step_checked()?;
            completed += 1;
        }
        Ok(completed)
    }
}

impl<H: GameHost> GameSession for GameApp<H> {
    fn clock(&self) -> FixedTime {
        self.time()
    }
    fn is_paused(&self) -> bool {
        self.paused()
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
