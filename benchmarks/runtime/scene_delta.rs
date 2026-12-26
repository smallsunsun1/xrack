//! CPU projection and typed pair workloads. Setup and verification are untimed.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_ecs::{Component, Execution, Schedule, World, Write};
use xrack_game::{AnimationState, Instance3D, SceneBridge};
use xrack_runtime::scene3d::{Prefab3D, Transform3D};
#[derive(Component)]
struct X(u64);
#[derive(Component)]
struct Y(u64);
fn sample(name: &str, mut f: impl FnMut()) {
    let mut times = Vec::new();
    for i in 0..36 {
        let t = Instant::now();
        f();
        if i >= 5 {
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
    }
    times.sort_by(f64::total_cmp);
    println!("{name},{:.3},{:.3}", times[15], times[29]);
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("operation,p50_us,p95_us");
    let mut world = World::new();
    let ids: Vec<_> = (0..100_000u64)
        .map(|i| {
            world.spawn((
                Instance3D {
                    prefab: 1u8,
                    transform: Transform3D::IDENTITY,
                },
                AnimationState::new("walk"),
                X(i),
                Y(i + 1),
            ))
        })
        .collect();
    let mut bridge = SceneBridge::default();
    bridge.register(1u8, Rc::new(Prefab3D::new(())));
    assert_eq!(bridge.sync_world(&world).spawned, ids.len());
    sample("static", || {
        assert_eq!(bridge.sync_world(black_box(&world)).updated, 0)
    });
    for (name, count, stride) in [
        ("one", 1, 1),
        ("cluster", 1000, 1),
        ("scattered", 1000, 97),
        ("dense", 100000, 1),
    ] {
        sample(name, || {
            for i in 0..count {
                if let Some(a) = world.get_mut::<AnimationState>(ids[i * stride]) {
                    a.advance("walk");
                }
            }
            assert_eq!(bridge.sync_world(&world).updated, count);
        });
    }
    sample("remove_restore", || {
        let state = world.remove::<AnimationState>(ids[42]);
        assert_eq!(bridge.sync_world(&world).updated, 1);
        if let Some(a) = state {
            assert!(world.insert(ids[42], a).is_ok());
        }
        assert_eq!(bridge.sync_world(&world).updated, 1);
    });
    for &id in &ids {
        assert_eq!(
            world.get::<AnimationState>(id),
            bridge.animation(id).as_ref()
        );
    }
    let mut sim = Schedule::new();
    sim.set_execution(Execution::Parallel);
    let packed = world.pack_archetypes(&[]);
    assert_eq!(packed.archetypes, 1);
    sim.par_each::<(Write<X>, Write<Y>)>("pair", &[], |_, (mut x, mut y), _| {
        let mut p = x.0;
        for _ in 0..32 {
            p = p.wrapping_add(y.0).rotate_left(13).wrapping_mul(12345671);
        }
        x.0 = p;
        y.0 = p.wrapping_add(1);
    });
    sample("pair", || assert!(sim.run(black_box(&mut world)).is_ok()));
    assert!(
        world
            .join::<X, Y>()
            .all(|(_, x, y)| y.0 == x.0.wrapping_add(1))
    );
    Ok(())
}
