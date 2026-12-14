//! Matched CPU workloads. Times exclude scene creation, rendering and I/O.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_ecs::{Component, World};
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
    for (label, (p50, p95)) in [
        ("classic.tick", scene_tick),
        ("ecs.tick", ecs_tick),
        ("classic.extract", scene_extract),
        ("ecs.extract", ecs_extract),
        ("bridge.apply", sync),
        ("bridge.static", unchanged),
        ("bridge.move_one_percent", partial),
    ] {
        println!("{count},{label},{p50:.3},{p95:.3}");
    }
}
fn main() {
    println!("entities,operation,p50_us,p95_us");
    for n in [100, 1_000, 10_000] {
        bench(n)
    }
}
