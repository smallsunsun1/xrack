//! A fixed-step barrier separates parallel ECS work from owner-thread hosts.
use super::*;
use crate::{FixedTime, GameApp, GameHost, RunningGame, play::tick};
use xrack_ecs::ComputeBudget;

/// Host hooks run on the caller. Only borrowed ECS columns, schedules and
/// transform caches enter the shared pool. One state value per due tick.
pub trait ParallelSession: WorldSession {
    type Boundary;
    fn begin_tick(&mut self, next: FixedTime) -> Result<Self::Boundary, GameError>;
    fn end_tick(&mut self, next: FixedTime, state: Self::Boundary) -> Result<(), GameError>;
    fn abort_tick(&mut self) {}
}
impl<H: GameHost> ParallelSession for GameApp<H> {
    type Boundary = ();
    fn begin_tick(&mut self, _: FixedTime) -> Result<(), GameError> {
        Ok(())
    }
    fn end_tick(&mut self, _: FixedTime, (): ()) -> Result<(), GameError> {
        Ok(())
    }
}
impl ParallelSession for RunningGame {
    type Boundary = ();
    fn begin_tick(&mut self, _: FixedTime) -> Result<(), GameError> {
        Ok(())
    }
    fn end_tick(&mut self, _: FixedTime, (): ()) -> Result<(), GameError> {
        Ok(())
    }
}
impl ParallelSession for SceneWorld {
    type Boundary = Vec<crate::navigation::SlideCollision>;
    fn begin_tick(&mut self, _: FixedTime) -> Result<Self::Boundary, GameError> {
        tick::prepare_scene(self).map(|(_, slides)| slides)
    }
    fn end_tick(&mut self, next: FixedTime, slides: Self::Boundary) -> Result<(), GameError> {
        tick::finish_scene(self, next, slides)
    }
    fn abort_tick(&mut self) {
        self.cancel_recording();
        self.take_control();
    }
}

struct Turn<'a, S: ParallelSession> {
    slot: &'a mut Slot<S>,
    steps: u32,
    report: WorldReport,
    committed: Option<FixedTime>,
    boundary: Option<(FixedTime, S::Boundary)>,
    error: Option<GameError>,
}

impl<S: ParallelSession> Turn<'_, S> {
    fn start(&mut self) -> Result<(), GameError> {
        let session = &mut self.slot.session;
        let next = session.app_mut().validate_tick()?;
        self.committed = Some(session.clock());
        self.boundary = Some((next, session.begin_tick(next)?));
        Ok(())
    }
    fn finish(&mut self) -> Result<(), GameError> {
        let Some((next, data)) = self.boundary.take() else {
            return Ok(());
        };
        let outcome = self.slot.session.end_tick(next, data);
        crate::session::after_simulation(outcome, || {
            self.slot.session.app().ensure_committed()?;
            if self.slot.session.clock() != next {
                return Err(GameError::Host(
                    "Parallel world did not advance one fixed tick".into(),
                ));
            }
            self.committed = None;
            self.report.steps += 1;
            self.steps -= 1;
            if self.slot.session.is_paused() {
                self.steps = 0;
            }
            Ok(())
        })
    }
}

fn run_stage<S: ParallelSession>(turns: &mut [Turn<'_, S>], budget: &ComputeBudget, pre: bool) {
    let mut work = turns
        .iter_mut()
        .filter_map(|turn| {
            if turn.error.is_some() {
                return None;
            }
            let (next, _) = turn.boundary.as_ref()?;
            Some((
                turn.slot.session.app_mut().ecs_tick(),
                *next,
                &mut turn.error,
            ))
        })
        .collect::<Vec<_>>();
    budget.for_each_scoped(&mut work, |(ecs, next, error)| {
        let result = if pre {
            ecs.before_physics(*next)
        } else {
            ecs.after_physics()
        };
        **error = result.err();
    });
}

impl<S: ParallelSession> WorldSet<S> {
    /// Advance due worlds in lockstep waves using the same mailbox snapshot
    /// and per-world catch-up budgets as advance(). Order within a world is
    /// unchanged. Explicit cross-world sends are visible next host frame.
    pub fn advance_parallel(
        &mut self,
        elapsed: Duration,
        budget: &ComputeBudget,
    ) -> BTreeMap<WorldId, WorldReport> {
        budget.run(|| self.advance_in_budget(elapsed, budget))
    }
    fn advance_in_budget(
        &mut self,
        elapsed: Duration,
        budget: &ComputeBudget,
    ) -> BTreeMap<WorldId, WorldReport> {
        let pending = self.prepare_batch(elapsed);
        if budget.participants() < 2
            || pending
                .iter()
                .filter(|p| p.plan.as_ref().is_ok_and(|p| p.steps > 0))
                .take(2)
                .count()
                < 2
        {
            return self.run_serial(pending);
        }
        let mut turns = self
            .slots
            .iter_mut()
            .zip(pending)
            .map(|((&id, slot), p)| {
                debug_assert_eq!(id, p.id);
                let mut report = WorldReport::default();
                let mut steps = 0;
                let result = p.plan.map(|plan| {
                    report.dropped = plan.dropped;
                    steps = plan.steps;
                    if steps > 0 {
                        slot.deliver(p.mail, &mut report);
                    }
                });
                if let Err(e) = result {
                    slot.fail(&mut report, e);
                    steps = 0;
                }
                Turn {
                    slot,
                    steps,
                    report,
                    committed: None,
                    boundary: None,
                    error: None,
                }
            })
            .collect::<Vec<_>>();
        while turns.iter().any(|t| t.steps > 0) {
            for turn in &mut turns {
                if turn.steps > 0 {
                    turn.error = turn.start().err();
                }
            }
            run_stage(&mut turns, budget, true);
            for turn in &mut turns {
                if turn.error.is_none()
                    && let Some((next, _)) = turn.boundary.as_ref()
                {
                    let app = turn.slot.session.app_mut();
                    turn.error = app.host.physics(&mut app.world, *next).err();
                }
            }
            run_stage(&mut turns, budget, false);
            for turn in &mut turns {
                if let Some(cause) = turn.error.take().or_else(|| turn.finish().err()) {
                    turn.boundary = None;
                    if let Some(previous) = turn.committed.take() {
                        turn.slot.session.app_mut().fail_tick(previous);
                        turn.slot.session.abort_tick();
                    }
                    turn.slot.fail(&mut turn.report, cause);
                    turn.steps = 0;
                }
            }
        }
        turns
            .into_iter()
            .map(|t| (t.slot.sender.id(), t.report))
            .collect()
    }
}
