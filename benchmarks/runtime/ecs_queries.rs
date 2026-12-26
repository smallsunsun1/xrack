//! One world shape and identical checksums for incremental ECS comparisons.
use std::{hint::black_box, time::Instant};
use xrack_ecs::{Component, Execution, Read, Schedule, With, Without, World, Write};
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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--dynamic") {
        return dynamic();
    }
    if std::env::args().any(|arg| arg == "--groups") {
        return groups();
    }
    if std::env::args().any(|arg| arg == "--advanced") {
        return advanced();
    }
    let mut w = World::new();
    let mut buildings = Vec::new();
    let mut expected = 0;
    for i in 0..100000u64 {
        match i % 5 {
            0 | 1 => {
                w.spawn((Position(i), Velocity(i + 1), Health(i)));
                expected += 2 * i + 1;
            }
            2 | 3 => {
                buildings.push(w.spawn((Position(i), Health(i))));
            }
            _ => {
                w.spawn((Position(i),));
            }
        }
    }
    println!("operation,p50_us,p95_us");
    let query = |w: &World| {
        let mut total = 0;
        let result =
            w.for_each_read::<(Read<Position>, Read<Velocity>)>(|_, (p, v)| total += p.0 + v.0);
        assert_eq!(result, Ok(40000));
        assert_eq!(black_box(total), expected);
    };
    sample("sparse", || query(&w));
    w.pack_archetypes(&[]);
    sample("packed", || query(&w));
    let mut insert = true;
    sample("edit_100", || {
        for &id in &buildings[..100] {
            if insert {
                assert!(w.insert(id, Velocity(0)).is_ok());
            } else {
                assert!(w.remove::<Velocity>(id).is_some());
            }
        }
        insert = !insert;
        assert_eq!(w.flush_archetypes().entities, 100);
    });
    query(&w);
    drop(w);
    let mut battle = World::new();
    for n in 0..100000u64 {
        if n % 2 == 0 {
            battle.spawn((Health(n), Player));
        } else {
            battle.spawn((Health(n),));
        }
    }
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.each::<(Write<Health>, With<Player>)>("players", &[], |_, (mut hp, ()), _| {
        hp.0 = work(hp.0, 3)
    });
    plan.each::<(Write<Health>, Without<Player>)>("others", &[], |_, (mut hp, ()), _| {
        hp.0 = work(hp.0, 7)
    });
    let start = Instant::now();
    plan.run(&mut battle)?;
    let first = start.elapsed().as_secs_f64() * 1e6;
    println!("first,{first:.3},{first:.3}");
    sample("filtered_systems", || {
        assert!(plan.run(black_box(&mut battle)).is_ok())
    });
    for (n, (_, hp)) in battle.ordered::<Health>().enumerate() {
        let correct = (0..37).fold(n as u64, |v, _| work(v, if n % 2 == 0 { 3 } else { 7 }));
        assert_eq!(hp.0, correct);
    }
    Ok(())
}

fn advanced() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Not, Or, Res, Resource, System};
    #[derive(Component)]
    struct Frozen;
    #[derive(Resource)]
    struct Rate(u64);
    type Group = Or<(With<Player>, With<Frozen>)>;
    println!("operation,p50_us,p95_us");
    for (mode, label) in [
        (Execution::Serial, "serial"),
        (Execution::Parallel, "parallel"),
    ] {
        let mut w = World::new();
        w.insert_resource(Rate(13));
        for n in 0..100000u64 {
            let id = w.spawn((Health(n), Position(n), Velocity(n)));
            if n % 3 == 0 {
                assert!(w.insert(id, Player).is_ok());
            }
            if n % 4 == 0 {
                assert!(w.insert(id, Frozen).is_ok());
            }
        }
        let mut plan = Schedule::new();
        plan.set_execution(mode);
        plan.system(
            "team",
            &[],
            System::each_filtered::<(Write<Health>, Write<Position>), Group>(
                |_, (mut hp, mut p), _| {
                    hp.0 = work(hp.0, 3);
                    p.0 = work(p.0, 5);
                },
            )?,
        );
        plan.system(
            "rest",
            &[],
            System::each_filtered::<(Write<Position>, Write<Health>), Not<Group>>(
                |_, (mut p, mut hp), _| {
                    hp.0 = work(hp.0, 7);
                    p.0 = work(p.0, 11);
                },
            )?,
        );
        let start = Instant::now();
        plan.prepare(&mut w)?;
        let prep = start.elapsed().as_secs_f64() * 1e6;
        println!("prepare_{label},{prep:.3},{prep:.3}");
        sample(&format!("multi_write_{label}"), || {
            assert!(plan.run(black_box(&mut w)).is_ok())
        });
        let mut injected = Schedule::new();
        injected.set_execution(mode);
        injected.system(
            "health",
            &[],
            System::params_for::<(Res<Rate>,), (Write<Health>,)>(|(rate,), rows, _| {
                rows.for_each(|_, (mut hp,)| hp.0 = work(hp.0, rate.0));
            })?,
        );
        injected.system(
            "velocity",
            &[],
            System::params_for::<(Res<Rate>,), (Write<Velocity>,)>(|(rate,), rows, _| {
                rows.for_each(|_, (mut v,)| v.0 = work(v.0, rate.0));
            })?,
        );
        sample(&format!("shared_resource_{label}"), || {
            assert!(injected.run(black_box(&mut w)).is_ok())
        });
        for (n, (id, hp)) in w.ordered::<Health>().enumerate() {
            let (h, p) = if n % 3 == 0 || n % 4 == 0 {
                (3, 5)
            } else {
                (7, 11)
            };
            let repeat = |start, add| (0..36).fold(start, |v, _| work(v, add));
            assert_eq!(hp.0, repeat(repeat(n as u64, h), 13));
            assert_eq!(
                w.get::<Position>(id).map(|v| v.0),
                Some(repeat(n as u64, p))
            );
            assert_eq!(
                w.get::<Velocity>(id).map(|v| v.0),
                Some(repeat(n as u64, 13))
            );
        }
    }
    Ok(())
}

// Uses the same public filter API on both sides of the comparison so the
// driver can measure the previous pair-only executor without adaptation.
fn groups() -> Result<(), Box<dyn std::error::Error>> {
    use std::num::NonZeroUsize;
    use xrack_ecs::{ComputeBudget, QueryFilter, System};
    #[derive(Component)]
    struct Frozen;
    fn update<F: QueryFilter>(increment: u64) -> Result<System, xrack_ecs::DuplicateComponent> {
        System::each_filtered::<(Write<Health>, Write<Position>), F>(
            move |_, (mut hp, mut p), _| {
                hp.0 = work(hp.0, increment);
                p.0 = work(p.0, increment + 7);
            },
        )
    }
    println!("operation,p50_us,p95_us");
    for width in [1usize, 2, 4] {
        let budget = ComputeBudget::new(NonZeroUsize::new(width).ok_or("zero participants")?);
        if width > budget.participants() {
            continue;
        }
        let mut world = World::new();
        for i in 0..100000u64 {
            let id = world.spawn((Health(i), Position(i)));
            if i & 1 != 0 {
                assert!(world.insert(id, Player).is_ok());
            }
            if i & 2 != 0 {
                assert!(world.insert(id, Frozen).is_ok());
            }
        }
        let mut s = Schedule::new();
        s.set_execution(Execution::Parallel);
        s.system(
            "idle",
            &[],
            update::<(Without<Player>, Without<Frozen>)>(1)?,
        )
        .system("player", &[], update::<(With<Player>, Without<Frozen>)>(2)?)
        .system("frozen", &[], update::<(Without<Player>, With<Frozen>)>(3)?)
        .system("both", &[], update::<(With<Player>, With<Frozen>)>(4)?);
        s.prepare(&mut world)?;
        budget.run(|| {
            sample(&format!("four_groups_{width}"), || {
                assert!(s.run(black_box(&mut world)).is_ok())
            })
        });
        for (i, (id, hp)) in world.ordered::<Health>().enumerate() {
            let check =
                |offset| (0..36).fold(i as u64, |v, _| work(v, (i % 4) as u64 + 1 + offset));
            assert_eq!(hp.0, check(0));
            assert_eq!(world.get::<Position>(id).map(|p| p.0), Some(check(7)));
        }
    }
    Ok(())
}

fn dynamic() -> Result<(), Box<dyn std::error::Error>> {
    use std::num::NonZeroUsize;
    use xrack_ecs::{ComputeBudget, QueryBatch, System};
    println!("operation,p50_us,p95_us");
    let budget = ComputeBudget::new(NonZeroUsize::new(4).ok_or("no participants")?);
    for mode in ["sequential", "batch", "rows", "bounded"] {
        let mut w = World::new();
        for n in 0..100000u64 {
            w.spawn((Position(n), Health(n), Velocity(n + 2)));
        }
        w.pack_archetypes(&[]);
        let mut s = Schedule::new();
        s.set_execution(Execution::Parallel);
        type Move = (Write<Position>, Read<Velocity>);
        type Heal = (Write<Health>,);
        match mode {
            "bounded" => {
                s.system(
                    "position",
                    &[],
                    System::queries::<(Move,)>(|mut q, _| {
                        assert!(
                            q.try_each::<(Read<Velocity>, Write<Position>)>(
                                |_, (v, mut p)| p.0 = work(p.0, v.0)
                            )
                            .is_ok()
                        );
                    })?,
                );
                s.system(
                    "health",
                    &[],
                    System::queries::<(Heal,)>(|mut q, _| {
                        assert!(q.try_each::<Heal>(|_, (mut h,)| h.0 = work(h.0, 7)).is_ok());
                    })?,
                );
            }
            "batch" => {
                let mut batch = QueryBatch::new();
                batch.each::<Move>("position", |_, (mut p, v), _| p.0 = work(p.0, v.0));
                batch.each::<Heal>("health", |_, (mut h,), _| h.0 = work(h.0, 7));
                s.system(
                    "batch",
                    &[],
                    System::query_set(move |q, cmd| assert!(q.run_batch(&mut batch, cmd).is_ok())),
                );
            }
            "rows" => {
                s.system(
                    "rows",
                    &[],
                    System::query_set(|q, cmd| {
                        assert!(
                            q.par_each::<Move>(cmd, |_, (mut p, v), _| p.0 = work(p.0, v.0))
                                .is_ok()
                        );
                        assert!(
                            q.par_each::<Heal>(cmd, |_, (mut h,), _| h.0 = work(h.0, 7))
                                .is_ok()
                        );
                    }),
                );
            }
            _ => {
                s.system(
                    "sequential",
                    &[],
                    System::query_set(|q, _| {
                        assert!(q.each::<Move>(|_, (mut p, v)| p.0 = work(p.0, v.0)).is_ok());
                        assert!(q.each::<Heal>(|_, (mut h,)| h.0 = work(h.0, 7)).is_ok());
                    }),
                );
            }
        }
        budget.run(|| sample(mode, || assert!(s.run(black_box(&mut w)).is_ok())));
        for (i, (id, p)) in w.ordered::<Position>().enumerate() {
            let check = |step| (0..36).fold(i as u64, |v, _| work(v, step));
            assert_eq!(p.0, check(i as u64 + 2));
            assert_eq!(w.get::<Health>(id).map(|h| h.0), Some(check(7)));
        }
    }
    Ok(())
}
