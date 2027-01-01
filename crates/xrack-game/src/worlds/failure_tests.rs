use super::*;
use crate::{
    FixedTime, GameApp, GameHost, GameSession, ScenePhase, SimulationState,
    map::{ObjectLayer, WorldMap},
    network::{AuthoritativeServer, SubmitError},
    replication::{NetId, StateFrame},
    save::SceneSave,
};
use std::{cell::Cell, num::NonZeroUsize};
use xrack_ecs::{ComputeBudget, Registry};

type Test = Result<(), Box<dyn std::error::Error>>;
const DT: Duration = Duration::from_millis(20);

#[derive(Resource)]
struct PartialWrite(u64);
struct Fault(u64);
impl GameHost for Fault {
    fn physics(&mut self, world: &mut World, time: FixedTime) -> Result<(), GameError> {
        world.insert_resource(PartialWrite(time.tick));
        if time.tick == self.0 {
            return Err(GameError::Host("physics failure".into()));
        }
        Ok(())
    }
}

#[test]
fn failed_step_cannot_advance_or_publish_partial_work() -> Test {
    let pool = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    for parallel in [false, true] {
        let mut worlds = WorldSet::new();
        let bad = worlds.mount(GameApp::with_host(DT, Fault(2))?)?;
        let good = worlds.mount(GameApp::with_host(DT, Fault(100))?)?;
        let sender = worlds.sender(bad)?;
        let token = worlds.token(bad)?;
        let good_token = worlds.token(good)?;
        let report = if parallel {
            worlds.advance_parallel(DT * 3, &pool)
        } else {
            worlds.advance(DT * 3)
        };
        assert_eq!(report[&good].steps, 3);
        assert_eq!(report[&bad].steps, 1);
        assert!(report[&bad].error.is_some());
        let app = worlds.get(bad).unwrap();
        assert_eq!(
            app.simulation_state(),
            SimulationState::Failed { attempted_tick: 2 }
        );
        assert_eq!(app.scene_status().phase(), ScenePhase::Failed);
        assert_eq!(app.time().tick, 1);
        assert_eq!(*app.world.resource::<FixedTime>().unwrap(), app.time());
        assert_eq!(app.world.resource::<PartialWrite>().unwrap().0, 2);
        assert!(StateFrame::<u8>::capture(&app.world, 1, 1, |_| Some(1)).is_err());
        assert!(
            SceneSave::capture(
                &WorldMap::new([1, 1], [1, 1])?,
                &ObjectLayer::default(),
                &app.world,
                &Registry::default(),
                app.time()
            )
            .is_err()
        );
        let called = Cell::new(false);
        assert!(
            worlds
                .hibernate(bad, |_| {
                    called.set(true);
                    Ok(())
                })
                .is_err()
        );
        assert!(!called.get());
        assert!(worlds.pause(bad, false).is_err());
        assert!(worlds.step(bad).is_err());
        assert!(worlds.world_mut(bad).is_none());
        assert_eq!(sender.send(1i32), Err(PostError::Closed));
        assert!(!token.is_alive() && good_token.is_alive());
        assert!(worlds.token(bad).is_err());
        assert!(worlds.retain(bad, ()).is_err());
        assert!(worlds.set_rate(bad, 125).is_err());
        assert!(worlds.set_ai_enabled(bad, false).is_err());
        assert_eq!(worlds.advance(DT)[&good].steps, 1);
        let fresh = worlds.replace(bad, || {
            GameApp::with_host(DT, Fault(20)).map_err(std::io::Error::other)
        })?;
        assert_eq!(worlds.advance(DT)[&fresh].steps, 1);
    }
    Ok(())
}

#[test]
fn admission_failure_disallows_reentry_and_reuse_as_a_new_world() -> Test {
    let mut app = GameApp::new(DT)?;
    let result = app.step_with(|w, _| {
        w.insert_resource(PartialWrite(1));
        Err(GameError::Host("admission failure".into()))
    });
    assert!(result.is_err());
    app.pause(false);
    assert!(app.paused());
    assert!(app.advance(DT).is_err());
    assert!(app.run_steps(1, |_, _| panic!("uncommitted tick")).is_err());
    assert!(app.drive_to(2, 2).is_err());
    assert!(GameApp::from_world(DT, (), app.world).is_err());
    Ok(())
}

#[test]
fn failed_network_stream_uses_the_same_commit_boundary() -> Test {
    let mut server = AuthoritativeServer::<u32, _>::new(GameApp::with_host(DT, Fault(1))?, 12, 4);
    let id = NetId(1);
    assert!(server.join(id));
    assert_eq!(server.submit(id, 12, 1, 1), Ok(()));
    assert!(server.step().is_err());
    assert_eq!(server.tick(), 0);
    assert!(server.step().is_err());
    assert_eq!(server.submit(id, 12, 1, 2), Err(SubmitError::Failed));
    assert!(server.snapshot(|_, _| Some(0u8)).is_err());
    Ok(())
}

#[derive(Resource)]
struct Invalid(bool);
struct Guard;
impl GameHost for Guard {
    fn validate_tick(&self, world: &World, _: FixedTime) -> Result<(), GameError> {
        if world.resource::<Invalid>().is_some_and(|v| v.0) {
            return Err(GameError::InvalidStep);
        }
        Ok(())
    }

    fn physics(&mut self, _: &mut World, _: FixedTime) -> Result<(), GameError> {
        Ok(())
    }
}

#[test]
fn standalone_admission_rejects_elapsed_time_before_changing_interpolation() -> Test {
    let mut app = GameApp::with_host(DT, Guard)?;
    assert_eq!(app.advance(DT / 4)?.alpha, 0.25);
    app.world.insert_resource(Invalid(true));
    let elapsed = DT * 3 / 4 + Duration::from_millis(4);
    assert!(app.advance(elapsed).is_err());
    assert_eq!(app.time().tick, 0);
    assert_eq!(app.alpha(), 0.25);
    assert!(!app.failed());
    app.world.insert_resource(Invalid(false));
    let retried = app.advance(elapsed)?;
    assert_eq!(retried.steps, 1);
    assert!((retried.alpha - 0.2).abs() < 1e-12);
    Ok(())
}

#[test]
fn rejected_preflight_keeps_mailbox_and_fraction_until_retry() -> Test {
    let pool = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    for mode in 0..3 {
        let mut worlds = WorldSet::with_capacity(NonZeroUsize::new(1).unwrap());
        let id = worlds.mount(GameApp::with_host(DT, Guard)?)?;
        let a = worlds.mount(GameApp::with_host(DT, Guard)?)?;
        let b = worlds.mount(GameApp::with_host(DT, Guard)?)?;
        let sender = worlds.sender(id)?;
        let token = worlds.token(id)?;
        worlds.set_rate(id, 125)?;
        let partial = Duration::from_nanos(1);
        worlds.advance(partial);
        let phase = (worlds.slots[&id].fraction, worlds.slots[&id].remainder);
        worlds.world_mut(id).unwrap().insert_resource(Invalid(true));
        sender.send(41_i32)?;
        let rejected = match mode {
            0 => worlds.step(id)?,
            1 => worlds.advance(DT).remove(&id).unwrap(),
            _ => worlds.advance_parallel(DT, &pool).remove(&id).unwrap(),
        };
        assert_eq!(rejected.steps, 0);
        assert!(rejected.error.is_some());
        assert_eq!(rejected.events, 0);
        assert_eq!(
            phase,
            (worlds.slots[&id].fraction, worlds.slots[&id].remainder)
        );
        assert_eq!(sender.send(42_i32), Err(PostError::Full));
        assert!(token.is_alive());
        if mode != 0 {
            assert_eq!(worlds.get(a).unwrap().time().tick, 1);
            assert_eq!(worlds.get(b).unwrap().time().tick, 1);
        }
        worlds
            .world_mut(id)
            .unwrap()
            .insert_resource(Invalid(false));
        worlds.pause(id, false)?;
        let retried = match mode {
            0 => worlds.step(id)?,
            1 => worlds.advance(DT).remove(&id).unwrap(),
            _ => worlds.advance_parallel(DT, &pool).remove(&id).unwrap(),
        };
        assert_eq!((retried.steps, retried.events), (1, 1));
        assert_eq!(worlds.world(id).unwrap().current_events::<i32>(), [41]);
        assert_eq!(worlds.step(id)?.events, 0);
    }
    Ok(())
}
