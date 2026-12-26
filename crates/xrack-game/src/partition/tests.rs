use super::*;
use crate::{
    GameApp,
    replication::{NetId, StateFrame},
};
use xrack_ecs::Reflect;
#[derive(Component, Clone, Debug, Default, Reflect)]
struct Status {
    n: u32,
}
const A: PersistentId = PersistentId(17);
const B: PersistentId = PersistentId((1 << 32) + 17);
fn catalog() -> io::Result<WorldPartition> {
    let mut p = WorldPartition::new("regions-v1");
    for (key, x) in [(A, 0), (B, 1)] {
        p.insert(
            key,
            WorldPosition::new([x, 0], [1., 0., 0.])?,
            Default::default(),
        )?;
    }
    p.seal()?;
    Ok(p)
}
fn only(x: i64) -> StreamingSource {
    StreamingSource {
        center: [x, 0],
        full: 0,
        reduced: 0,
        background: 0,
        retain: 0,
    }
}
fn entity(p: &WorldPartition, id: PersistentId) -> Entity {
    let Resolution::Active(e) = p.resolve(id) else {
        panic!("object missing")
    };
    e
}
fn frame(
    p: &mut WorldPartition,
    w: &mut World,
    reg: &Registry,
    s: &[StreamingSource],
) -> io::Result<FrameReport> {
    p.collect(w)?;
    let plan = p.plan(s)?;
    p.advance(w, reg, p.tick + 1, &plan, Default::default(), |_| true)
}

#[test]
fn migration_sleep_restore_tombstone_and_floating_origin() -> Result<(), Box<dyn std::error::Error>>
{
    let mut reg = Registry::default();
    reg.register::<Status>("status")?;
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let mut p = catalog()?;
    assert_eq!(
        frame(&mut p, &mut app.world, &reg, &[only(0), only(0)])?
            .woke
            .len(),
        1
    );
    let a = entity(&p, A);
    app.world.insert(a, Status { n: 23 }).ok().unwrap();
    let velocity = crate::physics::Velocity {
        linear: xrack_runtime::Vector3D::new(1., 2., 3.),
        ..Default::default()
    };
    app.world.insert(a, velocity).unwrap();
    app.step()?;
    app.world.get_mut::<LocalTransform>(a).unwrap().0 = LocalTransform::at(129.5, 3., 4.).0;
    let r = frame(&mut p, &mut app.world, &reg, &[only(1)])?;
    assert_eq!(r.woke.len(), 1);
    assert_eq!(entity(&p, A), a);
    assert_eq!(p.position(A).unwrap().cell, [1, 0]);
    app.step()?;
    p.rebase(&mut app.world, [1, 0])?;
    app.propagate();
    assert_eq!(
        app.world
            .get::<crate::transform::GlobalTransform>(a)
            .unwrap()
            .current
            .origin()
            .x,
        1.5
    );
    let live = p.checkpoint(&mut app.world, &reg)?;
    assert_eq!(catalog()?.restore(&reg, &live)?.position(A), p.position(A));
    p.delete(&mut app.world, B)?;
    assert_eq!(frame(&mut p, &mut app.world, &reg, &[])?.slept, [A]);
    assert!(!app.world.contains(a));
    assert_eq!(p.resolve(A), Resolution::Asleep);
    let bytes = p.checkpoint(&mut app.world, &reg)?;
    let mut restored = catalog()?.restore(&reg, &bytes)?;
    assert_eq!(restored.resolve(B), Resolution::Deleted);
    assert_eq!(restored.origin(), [1, 0]);
    let mut w = World::new();
    frame(&mut restored, &mut w, &reg, &[only(0)])?;
    assert_eq!(w.len(), 0);
    frame(&mut restored, &mut w, &reg, &[only(1)])?;
    assert_eq!(w.len(), 1);
    let e = entity(&restored, A);
    assert_eq!(w.get::<crate::physics::Velocity>(e), Some(&velocity));
    assert_eq!(w.get::<Status>(e).unwrap().n, 23);
    assert_eq!(w.get::<SimStep>(e).unwrap().elapsed, 3);
    assert!(catalog()?.restore(&reg, &bytes[..bytes.len() / 2]).is_err());
    assert!(WorldPartition::new("other").restore(&reg, &bytes).is_err());
    assert!(catalog()?.restore(&Registry::default(), &bytes).is_err());
    assert_eq!(w.get::<Status>(e).unwrap().n, 23);
    Ok(())
}
#[test]
fn coordinates_and_windows() -> io::Result<()> {
    let origin = [1 << 59, -(1 << 59)];
    let pos = WorldPosition::new(origin, [-0.25, 4., 128.125])?;
    assert_eq!(pos.relative_to(origin), [-0.25, 4., 128.125]);
    assert!(WorldPosition::new([i64::MAX, 0], [128., 1., 0.]).is_err());
    let s = StreamingSource::near([0, 0]);
    let t = StreamingSource::near([3, 0]);
    let left = CellPlan::build(&[s, t], [[7, 0]])?;
    let right = CellPlan::build(&[t, s], [[7, 0]])?;
    assert_eq!(left.cells(), right.cells());
    assert_eq!(left.tier([3, 0]), Some(SimulationTier::Full));
    assert_eq!(left.tier([7, 0]), Some(SimulationTier::Background));
    assert_eq!(left.tier([8, 0]), None);
    Ok(())
}
#[test]
fn activation_rollback_and_budget_fairness() -> io::Result<()> {
    let mut p = catalog()?;
    let mut w = World::new();
    let reg = Registry::default();
    let plan = p.plan(&[StreamingSource::near([0, 0])])?;
    let budget = SimulationBudget {
        updates: 1,
        ..Default::default()
    };
    assert_eq!(
        p.advance(&mut w, &reg, 1, &plan, budget, |_| false)?
            .waiting,
        2
    );
    assert_eq!(
        p.advance(&mut w, &reg, 2, &plan, budget, |_| true)?
            .deferred,
        1
    );
    assert_eq!(w.get::<SimStep>(entity(&p, A)).unwrap().tick, 2);
    p.advance(&mut w, &reg, 3, &plan, budget, |_| true)?;
    assert_eq!(w.get::<SimStep>(entity(&p, B)).unwrap().tick, 3);
    let id = PersistentId(29);
    p.insert(
        id,
        WorldPosition::new([8, 0], [0.; 3])?,
        BTreeMap::from([("missing".into(), Default::default())]),
    )?;
    assert!(frame(&mut p, &mut w, &reg, &[only(8)]).is_err());
    assert_eq!(p.tick(), 3);
    assert_eq!(w.len(), 2);
    assert_eq!(p.resolve(id), Resolution::Asleep);
    Ok(())
}
#[test]
fn per_peer_filter_and_delta_invalidate_immediately() -> io::Result<()> {
    let reg = Registry::default();
    let mut p = catalog()?;
    let mut w = World::new();
    let s = [StreamingSource::near([0, 0])];
    frame(&mut p, &mut w, &reg, &s)?;
    let mut peer = InterestSet::new(123);
    let budget = InterestBudget {
        radius: 1,
        retain: 2,
        entities: 2,
        updates: 1,
    };
    let first = peer.project(&p, [0, 0], budget, |_| true, |_| 5)?;
    assert_eq!(first.get(NetId(17)), Some(&5));
    frame(&mut p, &mut w, &reg, &s)?;
    let second = peer.project(&p, [0, 0], budget, |_| true, |_| 6)?;
    assert_eq!(second.iter().len(), 2);
    frame(&mut p, &mut w, &reg, &s)?;
    let third = peer.project(&p, [0, 0], budget, |e| e != entity(&p, A), |_| 7)?;
    let mut bytes = Vec::new();
    second.write_to(&mut bytes, None)?;
    let mut client = StateFrame::<i32>::read_from(bytes.as_slice())?;
    bytes.clear();
    third.write_to(&mut bytes, Some(&second))?;
    client.apply_delta(bytes.as_slice())?;
    assert_eq!(client, third);
    assert!(client.get(NetId(A.0)).is_none());
    assert_eq!(client.get(NetId(B.0)), Some(&7));
    Ok(())
}

#[test]
fn background_task_survives_sleep_with_its_global_facts() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::activity::{ActivityPlugin, Beat, Cue, Facts, Sequence};
    let mut p = catalog()?;
    let mut reg = Registry::default();
    reg.register::<Sequence>("track")?;
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    app.add_plugin(ActivityPlugin)?;
    frame(&mut p, &mut app.world, &reg, &[only(0)])?;
    let task = Sequence {
        beats: vec![
            Beat {
                duration: 2,
                cue: Cue::Award {
                    key: "visit".into(),
                    amount: 1,
                },
                ..Default::default()
            },
            Beat {
                duration: 1,
                cue: Cue::Award {
                    key: "end".into(),
                    amount: 1,
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    app.world.insert(entity(&p, A), task).ok().unwrap();
    app.step()?;
    frame(&mut p, &mut app.world, &reg, &[])?;
    app.step()?;
    p.capture_resource::<Facts>(&app.world, "plot")?;
    let bytes = p.checkpoint(&mut app.world, &reg)?;
    let mut next = catalog()?.restore(&reg, &bytes)?;
    let mut runtime = GameApp::resume_world(app.time(), (), World::new())?;
    assert!(next.restore_resource::<Facts>(&mut runtime.world, "plot")?);
    runtime.add_plugin(ActivityPlugin)?;
    frame(&mut next, &mut runtime.world, &reg, &[only(0)])?;
    runtime.step()?;
    let facts = runtime.world.resource::<Facts>().unwrap();
    assert_eq!(facts.value("visit"), 1);
    assert_eq!(facts.value("end"), 1);
    Ok(())
}

#[test]
fn cell_handoff_waits_for_authoritative_data() -> io::Result<()> {
    let mut p = catalog()?;
    let mut w = World::new();
    let reg = Registry::default();
    frame(&mut p, &mut w, &reg, &[only(0)])?;
    let e = entity(&p, A);
    let move_to_next = |w: &mut World| {
        w.insert(e, LocalTransform::at(143., 0., 0.)).unwrap();
    };
    move_to_next(&mut w);
    let (accepted, blocked) = p.collect_ready(&mut w, |_, p| p.cell == [0, 0])?;
    assert_eq!((accepted, blocked), (0, vec![A]));
    assert_eq!(w.get::<LocalTransform>(e).unwrap().0.origin().x, 1.);
    move_to_next(&mut w);
    assert_eq!(p.collect_ready(&mut w, |_, _| true)?.0, 1);
    assert_eq!(p.position(A).unwrap().cell, [1, 0]);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn stopped_runtime_releases_queued_world_saves() -> Result<(), Box<dyn std::error::Error>> {
    let mut reg = Registry::default();
    reg.register::<Status>("status")?;
    let mut world = World::new();
    let mut partition = catalog()?;
    let worker = tokio::runtime::Builder::new_current_thread().build()?;
    let folder = std::env::temp_dir().join(format!("xrack-stopped-writer-{}", std::process::id()));
    let slot = folder.join("world.json");
    let queue = JournalQueue::new(&slot, &partition, worker.handle())?;
    drop(worker);
    let reader = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    for _ in 0..2 {
        frame(&mut partition, &mut world, &reg, &[only(0)])?;
        let save = queue.submit(&mut partition, &mut world, &reg)?;
        let error = reader
            .block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(2), save.finish()).await
            })?
            .unwrap_err();
        assert_eq!(error.to_string(), "world writer stopped");
    }
    assert!(!slot.exists());
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn async_journal_coalesces_snapshots_and_never_overwrites_a_newer_tick()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-journal-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("world.json");
    let mut reg = Registry::default();
    reg.register::<Status>("status")?;
    let mut world = World::new();
    let mut partition = catalog()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()?;
    // Occupy the I/O lane until both save requests have been submitted.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let parked = runtime.spawn_blocking(move || rx.recv());
    let queue = JournalQueue::new(&file, &partition, runtime.handle())?;
    frame(&mut partition, &mut world, &reg, &[only(0)])?;
    let first = queue.submit(&mut partition, &mut world, &reg)?;
    let actor = entity(&partition, A);
    world.insert(actor, Status { n: 43 }).unwrap();
    frame(&mut partition, &mut world, &reg, &[only(1)])?;
    let second = queue.submit(&mut partition, &mut world, &reg)?;
    tx.send(())?;
    runtime.block_on(async {
        parked
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        assert_eq!(
            first.finish().await?,
            SaveResult::Superseded { tick: 1, by: 2 }
        );
        assert!(matches!(second.finish().await?,SaveResult::Published{tick:2,bytes}if bytes>0));
        let mut stale = catalog()?;
        assert!(queue.submit(&mut stale, &mut World::new(), &reg).is_err());
        let mut restored = queue.restore(catalog()?, reg.clone()).await?;
        let mut loaded = World::new();
        frame(&mut restored, &mut loaded, &reg, &[only(0)])?;
        assert_eq!(loaded.get::<Status>(entity(&restored, A)).unwrap().n, 43);
        let reopened = JournalQueue::new(&file, &stale, runtime.handle())?;
        assert!(
            reopened
                .submit(&mut stale, &mut World::new(), &reg)?
                .finish()
                .await
                .is_err()
        );
        Ok::<(), io::Error>(())
    })?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn predictive_frontier_and_capped_tiers_are_deterministic() -> io::Result<()> {
    let near = StreamingSource::near([0, 0]);
    let path = near.lookahead([1, 0], 2, 10)?;
    assert_eq!(path[0], [4, 0]);
    assert_eq!(path[7], [5, 0]);
    assert!(near.lookahead([1, 0], 2, 129).is_err());
    assert!(near.lookahead([0, 0], 3, 7)?.is_empty());
    let edge = StreamingSource::near([i64::MAX, 0]);
    assert!(edge.lookahead([1, 0], 1, 16)?.is_empty());
    let mut p = WorldPartition::new("levels");
    let mut w = World::new();
    for n in 1..=12 {
        p.insert(
            PersistentId(n),
            WorldPosition::new([if n > 6 { 3 } else { 0 }, 0], [0.; 3])?,
            Default::default(),
        )?;
    }
    let plan = p.plan(&[near])?;
    let mut seen = BTreeSet::new();
    let registry = Registry::default();
    for tick in 1..=20 {
        let report = p.advance(
            &mut w,
            &registry,
            tick,
            &plan,
            SimulationBudget {
                updates: 2,
                periods: [1, 2, 4],
                ..Default::default()
            },
            |_| true,
        )?;
        assert_eq!(report.updated, 2);
        assert_eq!(report.steps.len(), 2);
        if tick == 1 {
            assert_eq!(report.due_by_tier, [6, 0, 0]);
        }
        for (key, id, step) in report.steps {
            assert_eq!(w.get::<SimStep>(id), Some(&step));
            if key.0 > 6 {
                assert!(step.elapsed >= 4);
            }
            seen.insert(key);
        }
    }
    assert_eq!(seen.len(), 12);
    Ok(())
}
