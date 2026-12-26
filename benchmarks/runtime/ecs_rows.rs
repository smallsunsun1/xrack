//! Serial and parallel paths must produce the same per-entity results.
use std::{hint::black_box, time::Instant};
use xrack_ecs::{Changed, Component, Execution, Read, Schedule, ScheduleError, World, Write};

#[derive(Component)]
struct Position(u64);
#[derive(Component)]
struct Velocity(u64);

fn trial<const ROUNDS: usize>(
    rows: usize,
    active: usize,
    mode: Execution,
) -> Result<Vec<u64>, ScheduleError> {
    let mut world = World::new();
    for i in 0..rows as u64 {
        if i < active as u64 {
            world.spawn((Position(i), Velocity(i + 1)));
        } else {
            world.spawn((Position(i),));
        }
    }
    let mut schedule = Schedule::new();
    schedule.set_execution(mode);
    schedule.par_each::<(Write<Position>, Read<Velocity>)>("step", &[], |_, (mut p, v), _| {
        let mut n = p.0.wrapping_add(v.0);
        for _ in 0..ROUNDS {
            n = n.rotate_left(17).wrapping_mul(0x9e3779b1).wrapping_add(v.0);
        }
        p.0 = n;
    });
    let mut times = Vec::new();
    let batch = if ROUNDS == 0 {
        (50_000 / active).clamp(1, 32)
    } else {
        1
    };
    let first = Instant::now();
    schedule.run(&mut world)?;
    let first_us = first.elapsed().as_secs_f64() * 1e6;
    for round in 0..46 {
        let start = Instant::now();
        for _ in 0..batch {
            schedule.run(black_box(&mut world))?;
        }
        let elapsed = start.elapsed().as_secs_f64() * 1e6 / batch as f64;
        if round >= 5 {
            times.push(elapsed);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{rows},{active},{ROUNDS},{mode:?},{first_us:.3},{:.3},{:.3}",
        times[20], times[38]
    );
    Ok(world.query::<Position>().map(|(_, p)| p.0).collect())
}

fn compare<const N: usize>(rows: usize, active: usize) -> Result<(), ScheduleError> {
    let serial = trial::<N>(rows, active, Execution::Serial)?;
    let parallel = trial::<N>(rows, active, Execution::Parallel)?;
    assert!(serial == parallel);
    Ok(())
}

// Model a derived component, not a movement integral. A skipped row must
// remain correct even if its inputs do not change for several frames.
fn project(dirty: usize, filtered: bool) -> Result<Vec<u64>, ScheduleError> {
    let mut world = World::new();
    let ids: Vec<_> = (0..100_000u64)
        .map(|i| world.spawn((Position(0), Velocity(i))))
        .collect();
    let mut plan = Schedule::new();
    if filtered {
        plan.each::<(Write<Position>, Changed<Velocity>)>("project", &[], |_, (mut p, v), _| {
            p.0 = v.0 * 3
        });
    } else {
        plan.each::<(Write<Position>, Read<Velocity>)>("project", &[], |_, (mut p, v), _| {
            p.0 = v.0 * 3
        });
    }
    plan.run(&mut world)?;
    let mut times = Vec::new();
    for pass in 0..46 {
        for n in 0..dirty {
            let id = ids[n * ids.len() / dirty];
            if let Some(v) = world.get_mut::<Velocity>(id) {
                v.0 += 1;
            }
        }
        let start = Instant::now();
        plan.run(black_box(&mut world))?;
        let us = start.elapsed().as_secs_f64() * 1e6;
        if pass >= 5 {
            times.push(us);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "100000,{dirty},{filtered},{:.3},{:.3}",
        times[20], times[38]
    );
    Ok(world.query::<Position>().map(|(_, p)| p.0).collect())
}

fn main() -> Result<(), ScheduleError> {
    if std::env::args().any(|v| v == "--changes") {
        println!("rows,dirty,filtered,p50_us,p95_us");
        for dirty in [0, 1, 1000, 100000] {
            assert!(project(dirty, false)? == project(dirty, true)?);
        }
        return Ok(());
    }
    println!("rows,active,rounds,execution,first_us,p50_us,p95_us");
    for n in [256, 5000, 16384, 100000] {
        compare::<0>(n, n)?;
    }
    compare::<64>(8192, 8192)?;
    compare::<64>(100000, 100000)?;
    compare::<64>(100000, 20000)
}
