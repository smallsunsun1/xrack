//! Matched CPU workloads. Times exclude scene creation, rendering and I/O.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_ecs::{Component, Execution, Read, Schedule, World, Write};
use xrack_game::{AnimationState, Instance3D, SceneBridge, SceneFrame};
use xrack_runtime::scene3d::{GameWorld3D, Prefab3D, Transform3D};

#[derive(Component, Clone, Copy)]
struct Velocity(f64);

fn translate(t: Transform3D, dx: f64) -> Transform3D {
    let mut m = t.coefficients();
    m[9] += dx;
    Transform3D::from_coefficients(m)
}

fn sample(mut run: impl FnMut(), batch: usize) -> (f64, f64) {
    let mut times = Vec::new();
    for index in 0..44 {
        let start = Instant::now();
        for _ in 0..batch {
            run()
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / batch as f64;
        if index >= 3 {
            times.push(us)
        }
    }
    times.sort_by(f64::total_cmp);
    (times[20], times[38])
}

// Compare the complete dispatch path at identical row counts. Both systems
// write independent columns and share a third read-only column.
fn systems(count: usize, mode: Execution) -> (f64, f64) {
    #[derive(Component)]
    struct Distance(u64);
    #[derive(Component)]
    struct Heat(u64);
    #[derive(Component)]
    struct Speed(u64);
    let mut w = World::new();
    for i in 0..count {
        w.spawn((Distance(0), Heat(0), Speed(i as u64 + 1)));
    }
    let mut s = Schedule::new();
    s.set_execution(mode);
    s.each::<(Write<Distance>, Read<Speed>)>("move", &[], |_, (mut d, v), _| d.0 += v.0);
    s.each::<(Write<Heat>, Read<Speed>)>("work", &[], |_, (mut h, v), _| h.0 += v.0 * 2);
    let mut runs = 0;
    let result = sample(
        || {
            assert!(s.run(&mut w).is_ok());
            runs += 1;
            black_box(&w);
        },
        (20000 / count).clamp(2, 20),
    );
    for (i, (_, d, h)) in w.join::<Distance, Heat>().enumerate() {
        assert_eq!(d.0, (i as u64 + 1) * runs);
        assert_eq!(h.0, d.0 * 2);
    }
    result
}

fn bench(count: usize) {
    let mut classic = GameWorld3D::default();
    let mut ids = Vec::new();
    let mut world = World::new();
    for i in 0..count {
        let transform = translate(Transform3D::IDENTITY, i as f64);
        let velocity = Velocity((i % 5 + 1) as f64 / 8.);
        let anim = AnimationState::new("walk");
        let mut prefab = Prefab3D::new((velocity, anim));
        prefab.local = transform;
        ids.push(classic.spawn(Rc::new(prefab)));
        world.spawn((
            Instance3D {
                prefab: 1u8,
                transform,
            },
            velocity,
            anim,
        ));
    }
    let batch = 20_000 / count;
    let scene_tick = sample(
        || {
            for id in &ids {
                if let Some(node) = classic.get_mut(*id) {
                    let (Velocity(dx), _) = *node.component();
                    node.set_local(Some(translate(node.local(), dx)));
                }
            }
            black_box(&classic);
        },
        batch,
    );
    let ecs_tick = sample(
        || {
            for (_, pose, velocity) in world.join_mut::<Instance3D<u8>, Velocity>() {
                pose.transform = translate(pose.transform, velocity.0);
            }
            black_box(&world);
        },
        batch,
    );
    let snapshot = || {
        let mut rows = Vec::with_capacity(count);
        for (id, node) in classic.iter() {
            rows.push((
                id,
                Instance3D {
                    prefab: 1u8,
                    transform: node.local(),
                },
                Some(node.component().1),
            ));
        }
        rows
    };
    let scene_extract = sample(
        || {
            black_box(snapshot());
        },
        batch,
    );
    let ecs_extract = sample(
        || {
            black_box(SceneFrame::<u8>::extract(&world));
        },
        batch,
    );
    let first = SceneFrame::<u8>::extract(&world);
    assert_eq!(first.rows().len(), count);
    assert_eq!(snapshot().len(), count);
    for ((_, pose, anim), row) in snapshot().iter().zip(first.rows()) {
        assert_eq!((*pose, *anim), (row.instance, row.animation));
    }
    for (_, pose, velocity) in world.join_mut::<Instance3D<u8>, Velocity>() {
        pose.transform = translate(pose.transform, velocity.0);
    }
    let second = SceneFrame::<u8>::extract(&world);
    let mut bridge = SceneBridge::default();
    bridge.register(1u8, Rc::new(Prefab3D::new(())));
    assert_eq!(bridge.sync(&first).spawned, count);
    let mut switched = false;
    let sync = sample(
        || {
            switched = !switched;
            let frame = if switched { &second } else { &first };
            assert_eq!(bridge.sync(frame).updated, count);
        },
        batch,
    );
    bridge.sync_world(&world);
    let unchanged = sample(
        || {
            black_box(bridge.sync_world(black_box(&world)));
        },
        batch * 100,
    );
    // The renderer should not need to visit actors when only simulation
    // state changes, including the creation of short-lived invisible entities.
    let first_id = first.rows()[0].entity;
    let unrelated = sample(
        || {
            if let Some(v) = world.get_mut::<Velocity>(first_id) {
                v.0 = -v.0;
            }
            assert_eq!(bridge.sync_world(&world), Default::default());
        },
        batch * 2,
    );
    let churn = sample(
        || {
            let invisible = world.spawn((Velocity(0.),));
            world.despawn(invisible);
            assert_eq!(bridge.sync_world(&world), Default::default());
        },
        batch,
    );
    let mut few = Vec::new();
    few.extend(world.entities().take(count / 100));
    let partial = sample(
        || {
            for &id in &few {
                if let Some(view) = world.get_mut::<Instance3D<u8>>(id) {
                    view.transform = translate(view.transform, 1.);
                }
            }
            assert_eq!(bridge.sync_world(&world).updated, few.len());
        },
        batch,
    );
    // Reuse the same world after measuring the bridge. Reset positions and
    // velocities, then check the scheduled updates against the direct join.
    for (i, row) in first.rows().iter().enumerate() {
        if let Some((pose, velocity)) = world.get_pair_mut::<Instance3D<u8>, Velocity>(row.entity) {
            pose.transform = translate(Transform3D::IDENTITY, i as f64);
            velocity.0 = (i % 5 + 1) as f64 / 8.;
        }
    }
    let mut plan = Schedule::new();
    plan.each::<(Write<Instance3D<u8>>, Read<Velocity>)>(
        "movement",
        &[],
        |_, (mut pose, velocity), _| {
            pose.transform = translate(pose.transform, velocity.0);
        },
    );
    let scheduled = sample(
        || {
            assert!(plan.run(&mut world).is_ok());
            black_box(&world);
        },
        batch,
    );
    assert!(
        first
            .rows()
            .iter()
            .map(|r| &r.instance)
            .eq(world.query::<Instance3D<u8>>().map(|(_, p)| p))
    );
    for (label, (p50, p95)) in [
        ("classic.tick", scene_tick),
        ("ecs.tick", ecs_tick),
        ("ecs.scheduled_tick", scheduled),
        ("ecs.disjoint_serial", systems(count, Execution::Serial)),
        ("ecs.disjoint_parallel", systems(count, Execution::Parallel)),
        ("classic.extract", scene_extract),
        ("ecs.extract", ecs_extract),
        ("bridge.apply", sync),
        ("bridge.static", unchanged),
        ("bridge.unrelated_write", unrelated),
        ("bridge.unrelated_churn", churn),
        ("bridge.move_one_percent", partial),
    ] {
        println!("{count},{label},{p50:.3},{p95:.3}");
    }
}
// The index can span several camera queries while the world is borrowed.
// Report construction separately so the cost of a single view stays visible.
fn views(count: usize) {
    use xrack_game::{spatial::SceneIndex, transform::LocalTransform};
    let mut world = World::new();
    for i in 0..count {
        world.spawn((
            Instance3D {
                prefab: 1u8,
                transform: LocalTransform::at((i % 100) as f64, 0., (i / 100) as f64).0,
            },
            AnimationState::new("idle"),
        ));
    }
    let (min, max) = ([0., 0.], [9., (count / 1000).max(1) as f64 - 1.]);
    let full = || {
        let instance = world.lookup::<Instance3D<u8>>();
        SceneFrame::<u8>::project(&world, |id| {
            let obj = instance(id)?;
            let p = obj.transform.origin();
            (p.x >= min[0] && p.x <= max[0] && p.z >= min[1] && p.z <= max[1]).then_some(*obj)
        })
    };
    let build = || SceneIndex::<u8>::new(&world, 5.);
    let mut index = build();
    let visible = index.view(&world, min, max);
    assert_eq!(visible.rows(), full().rows());
    assert_eq!(visible.rows().len(), count / 100);
    let batch = (20_000 / count).max(1);
    let scan = sample(
        || {
            black_box(full());
        },
        batch,
    );
    let init = sample(
        || {
            black_box(build());
        },
        batch,
    );
    let view = sample(
        || {
            black_box(index.view(&world, min, max));
        },
        batch * 10,
    );
    let moving: Vec<_> = world.entities().take(count / 100).collect();
    let mut dx = 1.;
    let movement = sample(
        || {
            for id in &moving {
                if let Some(instance) = world.get_mut::<Instance3D<u8>>(*id) {
                    instance.transform = translate(instance.transform, dx);
                }
            }
            dx = -dx;
            black_box(index.view(&world, min, max));
        },
        batch,
    );
    assert_eq!(index.view(&world, min, max).rows(), visible.rows());
    for (label, (p50, p95)) in [
        ("view.move_one_percent", movement),
        ("view.scan", scan),
        ("view.build", init),
        ("view.indexed", view),
    ] {
        println!("{count},{label},{p50:.3},{p95:.3}");
    }
}

// A fixed-step scene with a body at each grid point, plus one trigger
// and one ray per hundred props. Sample a stationary frame and sparse
// motion separately. A moved sensor pair must change its observed set.
fn sensors(count: usize) -> Result<(), xrack_game::GameError> {
    use xrack_game::{
        GameApp,
        physics::{Area2D, AreaPlugin, Collider2D, RayCast2D},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let mut moving = Vec::new();
    let mut zones = Vec::new();
    for i in 0..count {
        let (x, z) = ((i % 100) as f64 * 4., (i / 100) as f64 * 5.);
        let actor = app
            .world
            .spawn((LocalTransform::at(x, 0., z), Collider2D::default()));
        if i % 100 == 0 {
            moving.push(actor);
            zones.push(app.world.spawn((
                LocalTransform::at(x - 1., 0., z),
                Area2D::default(),
                RayCast2D::default(),
            )));
        }
    }
    app.propagate();
    app.add_plugin(AreaPlugin)?;
    app.step()?;
    let observed = |app: &GameApp| {
        zones
            .iter()
            .map(|&z| {
                let area = app.world.get::<Area2D>(z).map_or(0, |a| a.members().len());
                let ray = usize::from(
                    app.world
                        .get::<RayCast2D>(z)
                        .is_some_and(|r| r.result.is_some()),
                );
                area + ray
            })
            .sum::<usize>()
    };
    assert_eq!(observed(&app), 2 * zones.len());
    let batch = (2000 / count).max(1);
    let idle = sample(
        || {
            assert!(app.step().is_ok());
        },
        batch,
    );
    let mut far = false;
    let mut step = |app: &mut GameApp| {
        far = !far;
        for &e in &moving {
            if let Some(t) = app.world.get_mut::<LocalTransform>(e) {
                t.set_position(if far { 2. } else { 0. }, 0., t.0.origin().z);
            }
        }
        assert!(app.step().is_ok());
    };
    step(&mut app);
    assert_eq!(observed(&app), 0);
    let sparse = sample(|| step(&mut app), batch);
    assert_eq!(observed(&app), 0);
    step(&mut app);
    assert_eq!(observed(&app), 2 * zones.len());
    for (label, (p50, p95)) in [
        ("physics2d.static", idle),
        ("physics2d.move_one_percent", sparse),
    ] {
        println!("{count},{label},{p50:.3},{p95:.3}");
    }
    Ok(())
}

/// Reproducible simulation-only workload. A cohort has a stationary
/// objective and guards alternating close and ranged attacks.
fn guards(count: usize) -> Result<(), xrack_game::GameError> {
    use xrack_game::{
        GameApp,
        abilities::{SkillSet, SkillSlot, SlotActivated},
        brain::{Brain, BrainPlugin, CastTiming},
        combat::{Attributes, CombatPlugin, Skill},
        map::Placement,
        perception::{Faction, Perception},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let mut key = 0;
    let mut placement = || {
        key += 1;
        Placement {
            id: key,
            kind: String::new(),
            at: [0, 0],
        }
    };
    for i in 0..count {
        let x = (i / 10) as f64 * 50.;
        if i % 10 == 0 {
            app.world.spawn((
                placement(),
                LocalTransform::at(x, 0., 0.),
                Attributes {
                    health: 100_000,
                    ..Default::default()
                },
            ));
        }
        let pos = 1. + (i % 10) as f64 * 0.45;
        let actor = app.world.spawn((
            placement(),
            LocalTransform::at(x, 0., pos),
            Attributes::default(),
            Faction { team: 1 },
            Perception::default(),
            Brain::default(),
        ));
        let skill = Skill {
            cost: 0,
            cooldown: 30,
            range: 2,
            ..Default::default()
        };
        app.world.insert(actor, skill).unwrap();
        app.world.insert(actor, CastTiming::default()).unwrap();
        app.world
            .insert(
                actor,
                SkillSet {
                    primary: "slash".into(),
                    automatic: true,
                    additional: vec![SkillSlot {
                        key: "bash".into(),
                        skill: Skill {
                            range: 6,
                            cooldown: 40,
                            ..skill
                        },
                        ..Default::default()
                    }],
                },
            )
            .unwrap();
    }
    app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
    let mut times = Vec::with_capacity(180);
    let mut casts = 0;
    for i in 0..210 {
        let begin = Instant::now();
        app.step()?;
        if i >= 30 {
            times.push(begin.elapsed().as_secs_f64() * 1e6);
            casts += app.world.current_events::<SlotActivated>().len();
        }
    }
    assert!(casts >= count);
    times.sort_by(f64::total_cmp);
    println!(
        "{count},{casts},{:.3},{:.3},{:.3},{}",
        times[89],
        times[170],
        times[178],
        times.iter().filter(|&&v| v > 20_000.).count()
    );
    Ok(())
}
fn schedule_costs() -> Result<(), xrack_game::GameError> {
    #[derive(Component)]
    struct Actor(u64);
    #[derive(Component)]
    struct Active;
    let mut world = World::new();
    for n in 0..100_000u64 {
        let e = world.spawn((Actor(n),));
        if n % 50 == 0 {
            assert!(world.insert(e, Active).is_ok());
        }
    }
    let plan = world
        .query_plan::<(Read<Actor>, Read<Active>)>()
        .map_err(|e| xrack_game::GameError::Host(e.0.into()))?;
    assert_eq!(plan.candidates, 2000);
    let mut dense = 0;
    let baseline = sample(
        || {
            let contains = world.lookup::<Active>();
            dense = world
                .query::<Actor>()
                .filter(|(id, _)| contains(*id).is_some())
                .map(|(_, a)| a.0)
                .sum::<u64>();
            black_box(dense);
        },
        16,
    );
    let mut sparse = 0;
    let selected = sample(
        || {
            sparse = 0;
            assert!(
                world
                    .for_each_read::<(Read<Actor>, Read<Active>)>(|_, (a, _)| sparse += a.0)
                    .is_ok()
            );
            black_box(sparse);
        },
        16,
    );
    assert_eq!(dense, sparse);
    println!("entities,driver_rows,operation,p50_us,p95_us");
    for (op, count, (p50, p95)) in [
        ("lead", plan.lead_rows, baseline),
        ("planned", plan.candidates, selected),
    ] {
        println!("100000,{count},{op},{p50:.3},{p95:.3}");
    }
    let mut sums = Vec::new();
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        for i in 0..100_000u64 {
            w.spawn((Actor(i), Velocity((i + 1) as f64)));
        }
        let mut schedule = Schedule::new();
        schedule.set_execution(mode);
        schedule.par_each::<(Write<Actor>, Read<Velocity>)>(
            "integrate",
            &[],
            |_, (mut a, v), _| {
                let mut x = a.0;
                for _ in 0..64 {
                    x = x
                        .wrapping_add(v.0 as u64)
                        .rotate_left(17)
                        .wrapping_mul(0x9e3779b1);
                }
                a.0 = x;
            },
        );
        let (p50, p95) = sample(
            || {
                assert!(schedule.run(&mut w).is_ok());
            },
            1,
        );
        println!("100000,100000,{mode:?},{p50:.3},{p95:.3}");
        sums.push(w.query::<Actor>().map(|(_, v)| v.0).collect::<Vec<_>>());
    }
    assert!(sums[0] == sums[1]);
    Ok(())
}

fn main() -> Result<(), xrack_game::GameError> {
    if std::env::args().nth(1).as_deref() == Some("--schedule") {
        return schedule_costs();
    }
    if std::env::args().nth(1).as_deref() == Some("--guards") {
        println!("guards,casts,p50_us,p95_us,p99_us,over_20ms");
        for n in [100, 1000, 3000] {
            guards(n)?;
        }
        return Ok(());
    }
    println!("entities,operation,p50_us,p95_us");
    for n in [100, 1_000, 10_000] {
        bench(n)
    }
    for n in [1_000, 10_000, 100_000] {
        views(n);
        sensors(n)?;
    }
    Ok(())
}
