use super::*;
use crate::{FixedTime, GameApp, GameHost, GameSession, ScenePhase};
use std::{
    num::NonZeroUsize,
    sync::{Arc, atomic::AtomicUsize},
};
use xrack_ecs::{Stage, System};

type Test = Result<(), Box<dyn std::error::Error>>;
const DT: Duration = Duration::from_millis(20);
#[derive(Default, Resource)]
struct Log(Vec<(u64, i32)>);
fn app(delta: Duration) -> Result<GameApp, GameError> {
    let mut app = GameApp::new(delta)?;
    app.world.insert_resource(Log::default());
    app.schedule.system(
        "receive",
        &[],
        System::write(|world, _| {
            let tick = world.resource::<FixedTime>().unwrap().tick;
            let entries = world.current_events::<i32>().to_vec();
            let log = world.resource_mut::<Log>().unwrap();
            log.0.extend(entries.into_iter().map(|n| (tick, n)));
        })
        .in_stage(Stage::Input),
    );
    Ok(app)
}
fn log(set: &WorldSet<GameApp>, id: WorldId) -> &[(u64, i32)] {
    &set.get(id).unwrap().world.resource::<Log>().unwrap().0
}

#[test]
fn independent_clocks_backpressure_and_generations() -> Test {
    let mut set = WorldSet::with_capacity(NonZeroUsize::new(2).unwrap());
    let left = set.mount(app(DT)?)?;
    let right = set.mount(app(DT / 2)?)?;
    let status = set.status(left).unwrap();
    let sender = set.sender(left)?;
    assert_eq!(WorldId::of(&set.get(left).unwrap().world), Some(left));
    set.set_rate(left, 150)?;
    set.pause(left, true)?;
    assert_eq!(status.phase(), ScenePhase::Suspended);
    let tx = sender.clone();
    std::thread::spawn(move || {
        tx.send(1).unwrap();
        tx.send(2).unwrap();
    })
    .join()
    .unwrap();
    assert_eq!(sender.send(3), Err(PostError::Full));
    let report = set.advance(DT);
    assert_eq!((report[&left].steps, report[&right].steps), (0, 2));
    assert!(log(&set, right).is_empty());
    assert!(
        set.replace(left, || Err(std::io::Error::other("invalid scene")))
            .is_err()
    );
    assert_eq!(set.step(left)?.steps, 1);
    assert_eq!(log(&set, left), [(1, 1), (1, 2)]);
    assert!(set.get(left).unwrap().is_paused());
    set.pause(left, false)?;
    assert_eq!(set.advance(DT)[&left].steps, 1);
    assert_eq!(set.advance(DT)[&left].steps, 2);
    sender.send(40)?;
    let next = set.replace(left, || app(DT).map_err(std::io::Error::other))?;
    assert_ne!(next, left);
    assert_eq!(status.phase(), ScenePhase::Disposed);
    assert!(!status.acknowledge_frame());
    assert_eq!(sender.send(50), Err(PostError::Closed));
    assert!(set.step(left).is_err());
    set.advance(DT);
    assert!(log(&set, next).is_empty());
    assert_eq!(set.get(right).unwrap().clock().tick, 8);
    let mut other = WorldSet::new();
    assert_ne!(other.mount(app(DT)?)?, next);
    assert!(other.sender(next).is_err());
    let tx = set.sender(next)?;
    drop(set);
    assert_eq!(tx.send(4), Err(PostError::Closed));
    Ok(())
}

#[derive(Resource)]
struct Peer(WorldSender);
#[test]
fn explicit_forwarding_waits_for_next_host_frame_in_either_direction() -> Test {
    let mut set = WorldSet::new();
    let mut make = || -> Result<_, GameError> {
        let mut session = app(DT)?;
        session.schedule.system(
            "relay",
            &[],
            System::write(|w, _| {
                for n in w.current_events::<i16>() {
                    w.resource::<Peer>().unwrap().0.send(i32::from(*n)).unwrap();
                }
            }),
        );
        set.mount(session)
    };
    let left = make()?;
    let right = make()?;
    let l = set.sender(left)?;
    let r = set.sender(right)?;
    set.world_mut(left)
        .unwrap()
        .insert_resource(Peer(r.clone()));
    set.world_mut(right)
        .unwrap()
        .insert_resource(Peer(l.clone()));
    l.send(17i16)?;
    r.send(42i16)?;
    set.advance(DT * 2);
    assert!(log(&set, left).is_empty() && log(&set, right).is_empty());
    set.advance(DT);
    assert_eq!(log(&set, left), [(3, 42)]);
    assert_eq!(log(&set, right), [(3, 17)]);
    Ok(())
}

struct Host {
    fail: bool,
    stops: Arc<AtomicUsize>,
}
impl GameHost for Host {
    fn physics(&mut self, _: &mut World, _: FixedTime) -> Result<(), GameError> {
        if self.fail {
            Err(GameError::Host("test fault".into()))
        } else {
            Ok(())
        }
    }
    fn shutdown(&mut self) {
        self.stops.fetch_add(1, Ordering::Relaxed);
    }
}
#[test]
fn failures_and_shutdown_are_local_and_catchup_is_bounded() -> Test {
    let stops = Arc::new(AtomicUsize::new(0));
    let make = |fail| {
        GameApp::with_host(
            DT,
            Host {
                fail,
                stops: stops.clone(),
            },
        )
    };
    let mut set = WorldSet::new();
    let bad = set.mount(make(true)?)?;
    let mut good = make(false)?;
    good.set_max_steps(3);
    let ok = set.mount(good)?;
    let report = set.advance(DT * 7);
    assert!(report[&bad].error.is_some());
    assert!(set.get(bad).unwrap().is_paused());
    assert_eq!(report[&ok].steps, 3);
    assert_eq!(report[&ok].dropped, DT * 4);
    assert_eq!(set.advance(DT)[&ok].steps, 1);
    set.unload(bad)?;
    assert!(set.unload(bad).is_err());
    assert_eq!(stops.load(Ordering::Relaxed), 1);
    drop(set);
    assert_eq!(stops.load(Ordering::Relaxed), 2);
    Ok(())
}
