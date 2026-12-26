//! Bevy peer of ../ecs_queries.rs. Keep workloads and checks in lockstep.
use bevy_ecs::{prelude::*, schedule::MultiThreadedExecutor};
use bevy_tasks::{ComputeTaskPool, TaskPoolBuilder};
use std::{hint::black_box, time::Instant};
#[derive(Component)]
struct Position(u64);
#[derive(Component)]
struct Velocity(u64);
#[derive(Component)]
struct Health(u64);
#[derive(Component)]
struct Player;

fn sample(name: &str, mut call: impl FnMut()) {
    let mut times = Vec::new();
    for i in 0..36 {
        let start = Instant::now();
        call();
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        if i >= 5 {
            times.push(elapsed);
        }
    }
    times.sort_by(f64::total_cmp);
    println!("{name},{:.3},{:.3}", times[15], times[29]);
}
fn work(mut n: u64, add: u64) -> u64 {
    for _ in 0..32 {
        n = n.wrapping_mul(12345671).rotate_left(7).wrapping_add(add);
    }
    n
}

fn players(mut query: Query<&mut Health, With<Player>>) {
    for mut health in &mut query {
        health.0 = work(health.0, 3);
    }
}
fn others(mut query: Query<&mut Health, Without<Player>>) {
    for mut health in &mut query {
        health.0 = work(health.0, 7);
    }
}
fn main() {
    let mut w = World::new();
    let mut buildings = Vec::new();
    let mut expected = 0;
    for i in 0..100000u64 {
        match i % 5 {
            0 | 1 => {
                w.spawn((Position(i), Velocity(i + 1), Health(i)));
                expected += 2 * i + 1;
            }
            2 | 3 => buildings.push(w.spawn((Position(i), Health(i))).id()),
            _ => {
                w.spawn((Position(i),));
            }
        }
    }
    println!("operation,p50_us,p95_us");
    let mut moving = w.query::<(&Position, &Velocity)>();
    let mut query = |w: &World| {
        let mut count = 0;
        let mut total = 0;
        for (p, v) in moving.iter(w) {
            count += 1;
            total += p.0 + v.0;
        }
        assert_eq!(count, 40000);
        assert_eq!(black_box(total), expected);
    };
    sample("packed", || query(&w));
    let mut insert = true;
    sample("edit_100", || {
        for &id in &buildings[..100] {
            if insert {
                w.entity_mut(id).insert(Velocity(0));
            } else {
                w.entity_mut(id).remove::<Velocity>();
            }
        }
        insert = !insert;
    });
    query(&w);
    drop(w);
    let mut battle = World::new();
    let mut ids = Vec::with_capacity(100000);
    for i in 0..100000u64 {
        let id = if i % 2 == 0 {
            battle.spawn((Health(i), Player)).id()
        } else {
            battle.spawn((Health(i),)).id()
        };
        ids.push(id);
    }
    let mut schedule = Schedule::default();
    schedule.set_executor(MultiThreadedExecutor::new());
    schedule.add_systems((players, others));
    let start = Instant::now();
    ComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    schedule.run(&mut battle);
    let first = start.elapsed().as_secs_f64() * 1e6;
    println!("first,{first:.3},{first:.3}");
    sample("filtered_systems", || {
        schedule.run(black_box(&mut battle));
    });
    for (n, id) in ids.into_iter().enumerate() {
        let correct = (0..37).fold(n as u64, |v, _| work(v, if n % 2 == 0 { 3 } else { 7 }));
        assert_eq!(battle.get::<Health>(id).map(|hp| hp.0), Some(correct));
    }
}
