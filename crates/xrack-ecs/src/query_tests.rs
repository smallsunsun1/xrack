use super::*;
use std::{
    num::NonZeroUsize,
    sync::{Mutex, mpsc},
    time::Duration,
};
#[derive(Component, Debug)]
struct Position(i32);
#[derive(Component, Debug)]
struct Speed(i32);
#[derive(Component, Debug)]
struct Health(i32);
#[derive(Component, Debug)]
struct Player;
#[derive(Component, Debug)]
struct Frozen;
#[derive(Component, Debug)]
struct Log(i32);
#[derive(Resource)]
struct Rate(i32);
#[derive(Resource)]
struct Total(i32);

#[test]
fn table_queries_walk_only_matching_ranges_and_recheck_after_edits() {
    type Moving = (
        Read<Position>,
        Read<Speed>,
        Optional<Health>,
        Without<Frozen>,
    );
    let mut w = World::new();
    let ids: Vec<_> = (0..100).map(|i| w.spawn((Position(i),))).collect();
    for n in (0..100).rev() {
        if n % 2 == 0 {
            w.insert(ids[n], Speed(n as i32 * 2)).unwrap();
        }
        if n % 3 == 0 {
            w.insert(ids[n], Health(50)).unwrap();
        }
        if n % 5 == 0 {
            w.insert(ids[n], Frozen).unwrap();
        }
    }
    let check = |w: &World| {
        let mut seen = vec![];
        w.for_each_read::<Moving>(|id, (p, v, h, ())| {
            assert_eq!(p.0 * 2, v.0);
            assert_eq!(h.is_some(), p.0 % 3 == 0);
            seen.push(id);
        })
        .unwrap();
        let expected = w
            .query::<Position>()
            .filter(|(id, _)| w.get::<Speed>(*id).is_some() && w.get::<Frozen>(*id).is_none())
            .map(|(id, _)| id);
        assert!(expected.eq(seen));
    };
    check(&w);
    let plan = w.prepare_query::<Moving>().unwrap();
    assert_eq!((plan.dense_runs, plan.candidates), (Some(2), 40));
    check(&w);
    w.remove::<Frozen>(ids[0]);
    check(&w);
    w.flush_archetypes();
    assert_eq!(w.query_plan::<Moving>().unwrap().candidates, 41);
    check(&w);
    let rev = w.revision();
    assert_eq!(w.for_each::<(Read<Position>,Write<Speed>,Without<Frozen>)>(|_,(p,mut s,_)|s.0+=p.0).unwrap(),41);
    assert_eq!(w.changed::<Speed>(rev).count(), 41);
    assert!(!w.component_changed::<Position>(rev));
}

#[test]
fn ordinary_read_schedules_pack_without_an_explicit_hint() {
    let mut w = World::new();
    for n in 0..10000 {
        let id = w.spawn((Position(n),));
        if n % 4 == 0 {
            w.insert(id, Speed(2)).unwrap();
        }
    }
    type Moving = (Read<Position>, Read<Speed>);
    let mut plan = Schedule::new();
    plan.set_profiling(true);
    plan.each::<Moving>("moving", &[], |_, (p, s), _| {
        assert_eq!((p.0 % 4, s.0), (0, 2))
    });
    plan.run(&mut w).unwrap();
    assert_eq!(plan.timings()[0].rows, Some(2500));
    if !cfg!(target_family = "wasm") {
        assert_eq!(w.query_plan::<Moving>().unwrap().dense_runs, Some(1));
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn complementary_systems_really_overlap_and_publish_by_registration() {
    let budget = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    if budget.participants() < 2 {
        return;
    }
    let mut w = World::new();
    let ids: Vec<_> = (0..128)
        .map(|n| {
            if n % 2 == 0 {
                w.spawn((Health(n), Speed(2), Player))
            } else {
                w.spawn((Health(n), Speed(3)))
            }
        })
        .collect();
    let (tx, rx) = mpsc::sync_channel(1);
    let receiver = Mutex::new(rx);
    let (started, wait) = mpsc::sync_channel(1);
    let wait = Mutex::new(wait);
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.set_profiling(true);
    let policy = BatchingStrategy::default().min_batch_size(4);
    plan.par_each_with::<(Write<Health>, With<Player>, Read<Speed>)>(
        "players",
        &[],
        policy,
        move |_, (mut hp, (), s), cmd| {
            if hp.0 == 0 {
                started.send(()).unwrap();
                receiver
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(4))
                    .unwrap();
                cmd.spawn((Log(1),));
            }
            hp.0 += s.0;
        },
    );
    plan.par_each_with::<(Write<Health>, Without<Player>, Read<Speed>)>(
        "others",
        &[],
        policy,
        move |_, (mut hp, (), s), cmd| {
            if hp.0 == 1 {
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(4))
                    .unwrap();
                tx.send(()).unwrap();
                cmd.spawn((Log(2),));
            }
            hp.0 -= s.0;
        },
    );
    assert_eq!(plan.batches().unwrap()[0].systems, ["players", "others"]);
    let rev = w.revision();
    budget.run(|| plan.run(&mut w)).unwrap();
    assert_ne!(plan.timings()[0].worker, plan.timings()[1].worker);
    assert!(plan.timings().iter().all(|t| t.rows == Some(64)));
    assert!(w.query::<Log>().map(|(_, l)| l.0).eq([1, 2]));
    assert_eq!(w.changed::<Health>(rev).count(), 128);
    w.remove::<Player>(ids[0]);
    w.insert(ids[1], Player).unwrap();
    budget.run(|| plan.run(&mut w)).unwrap();
    assert_eq!(w.get::<Health>(ids[0]).unwrap().0, 0);
    assert_eq!(w.get::<Health>(ids[1]).unwrap().0, 1);
}

#[test]
fn noncomplementary_writers_and_explicit_dependencies_stay_ordered() {
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.each::<(Write<Health>, With<Player>)>("players", &[], |_, _, _| {})
        .each::<(Write<Health>, Without<Frozen>)>("unfrozen", &[], |_, _, _| {})
        .each::<(Write<Health>, Without<Player>)>("others", &["players"], |_, _, _| {});
    assert_eq!(s.batches().unwrap().len(), 3);
}

#[test]
fn failed_disjoint_writer_restores_both_columns_and_discards_commands() {
    let mut w = World::new();
    for i in 0..128 {
        if i % 2 == 0 {
            w.spawn((Health(i), Player));
        } else {
            w.spawn((Health(i),));
        }
    }
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    let cfg = BatchingStrategy::default().min_batch_size(4);
    plan.par_each_with::<(Write<Health>, With<Player>)>("first", &[], cfg, |_, (mut h, _), cmd| {
        h.0 += 1;
        cmd.spawn((Log(1),));
    });
    plan.par_each_with::<(Write<Health>, Without<Player>)>(
        "second",
        &[],
        cfg,
        |_, (mut h, _), _| {
            h.0 += 1;
            if h.0 == 2 {
                panic!("injected failure");
            }
        },
    );
    let rev = w.revision();
    let budget = ComputeBudget::new(NonZeroUsize::MAX);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || budget.run(|| plan.run(&mut w))
        ))
        .is_err()
    );
    assert_eq!(w.query::<Health>().count(), 128);
    assert_eq!(w.changed::<Health>(rev).count(), 65);
    assert_eq!(w.query::<Log>().count(), 0);
    budget.run(|| plan.run(&mut w)).unwrap();
    assert_eq!(w.query::<Log>().count(), 64);
    assert_eq!(budget.busy_helpers(), 0);
}

#[test]
fn nested_filters_intersect_data_terms_and_support_aliasing_the_filter() {
    let mut w = World::new();
    let a = w.spawn((Health(3), Player, Speed(1)));
    let b = w.spawn((Health(6), Speed(2)));
    let c = w.spawn((Health(9), Speed(3), Frozen));
    let since = w.revision();
    w.get_mut::<Speed>(b).unwrap().0 = 5;
    w.get_mut::<Speed>(c).unwrap().0 = 7;
    w.get_mut::<Health>(b).unwrap().0 = 8;
    type Selection = (Or<(With<Player>, Changed<Speed>)>, Not<With<Frozen>>);
    let mut seen = Vec::new();
    w.for_each_read_filtered::<(Read<Health>,), Selection>(since, |id, _| seen.push(id))
        .unwrap();
    assert_eq!(seen, [a, b]);
    assert_eq!(
        w.for_each_filtered_since::<(Write<Health>, Changed<Speed>), Selection>(
            since,
            |_, (mut h, s)| h.0 += s.0
        )
        .unwrap(),
        1
    );
    assert_eq!(w.get::<Health>(b).unwrap().0, 13);
    assert_eq!(
        w.for_each_filtered_since::<(Write<Health>,), Changed<Health>>(since, |id, _| assert_eq!(
            id,
            b
        ))
        .unwrap(),
        1
    );
    assert!(
        System::each_filtered::<(Write<Health>, Read<Health>), With<Player>>(|_, _, _| {}).is_err()
    );
}

#[test]
fn params_scope_overlapping_queries_skip_missing_and_restore_after_panic() {
    type Inputs = (Res<Rate>, ResMut<Total>, Local<i32>);
    assert!(System::params::<(Res<Rate>, ResMut<Rate>)>(|_, _, _| {}).is_err());
    let mut w = World::new();
    let id = w.spawn((Health(10), Player));
    w.insert_resource(Total(0));
    let mut s = Schedule::new();
    s.set_profiling(true);
    s.system(
        "update",
        &[],
        System::params::<Inputs>(|(rate, sum, count), set, cmd| {
            *count += 1;
            set.filtered::<(Write<Health>,), With<Player>>(|_, (mut hp,)| hp.0 += rate.0)
                .unwrap();
            set.each::<(Write<Health>,)>(|_, (mut hp,)| hp.0 += 1)
                .unwrap();
            set.read::<(Read<Health>,)>(|_, (hp,)| sum.0 += hp.0)
                .unwrap();
            cmd.spawn((Log(*count),));
        })
        .unwrap(),
    );
    s.run(&mut w).unwrap();
    assert!(s.timings()[0].skipped);
    w.insert_resource(Rate(2));
    let stamp = w.resource_revision();
    s.run(&mut w).unwrap();
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Health>(id).unwrap().0, 16);
    assert_eq!(w.resource::<Total>().unwrap().0, 29);
    assert!(!w.resource_changed::<Rate>(stamp));
    assert!(w.resource_changed::<Total>(stamp));
    assert!(w.query::<Log>().map(|(_, v)| v.0).eq([1, 2]));
    let mut broken = Schedule::new();
    broken.system(
        "fail",
        &[],
        System::params::<Inputs>(|(_, sum, _), _, cmd| {
            sum.0 += 1;
            cmd.spawn((Log(99),));
            panic!("param failure");
        })
        .unwrap(),
    );
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| broken.run(&mut w))).is_err());
    assert_eq!(w.resource::<Total>().unwrap().0, 30);
    assert!(w.resource::<Rate>().is_some());
    assert_eq!(w.query::<Log>().count(), 2);
}

#[test]
fn packed_row_jobs_use_each_components_offset_and_preserve_missing_terms() {
    let mut w = World::new();
    let ids: Vec<_> = (0..1024).map(|n| w.spawn((Health(n),))).collect();
    for n in (0..1024).rev() {
        if n % 3 != 1 {
            w.insert(ids[n], Speed(n as i32)).unwrap();
        }
        if n % 4 == 0 {
            w.insert(ids[n], Frozen).unwrap();
        }
        if n % 5 == 0 {
            w.insert(ids[n], Player).unwrap();
        }
    }
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.par_each_with::<(
        Write<Health>,
        Read<Speed>,
        Optional<Player>,
        Without<Frozen>,
    )>(
        "row",
        &[],
        BatchingStrategy::default()
            .min_batch_size(3)
            .batches_per_thread(3),
        |_, (mut h, s, p, _), _| h.0 += s.0 + i32::from(p.is_some()),
    );
    for pass in 1..=2 {
        s.run(&mut w).unwrap();
        for (n, id) in ids.iter().copied().enumerate() {
            let step = if n % 3 != 1 && n % 4 != 0 {
                n as i32 + i32::from(n % 5 == 0)
            } else {
                0
            };
            assert_eq!(w.get::<Health>(id).unwrap().0, n as i32 + step * pass);
        }
    }
}

#[test]
fn scheduled_filters_observe_deferred_additions_once() {
    let mut w = World::new();
    let id = w.spawn((Health(0),));
    let mut s = Schedule::new();
    s.add("attach", &[], move |_, cmd| cmd.insert(id, Player));
    let sys = System::each_filtered::<(Write<Health>,), (Added<Player>, Without<Frozen>)>(
        |_, (mut hp,), _| hp.0 += 1,
    )
    .unwrap();
    s.system("grant", &["attach"], sys);
    for _ in 0..3 {
        s.run(&mut w).unwrap();
    }
    assert_eq!(w.get::<Health>(id).unwrap().0, 1);
    w.remove::<Player>(id);
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Health>(id).unwrap().0, 2);
}

#[test]
fn disjoint_read_and_write_fall_back_without_packing_or_workers() {
    for packed in [false, true] {
        let mut w = World::new();
        for i in 0..100 {
            if i % 2 == 0 {
                w.spawn((Health(i), Player));
            } else {
                w.spawn((Health(i),));
            }
        }
        if packed {
            w.pack_archetypes(&[]);
        } else {
            w.set_auto_packing(false);
        }
        let mut s = Schedule::new();
        s.set_profiling(true);
        s.set_execution(Execution::Parallel);
        s.each::<(Read<Health>, With<Player>)>("players", &[], |_, (hp, _), _| {
            assert_eq!(hp.0 % 2, 0)
        });
        s.each::<(Write<Health>, Without<Player>)>("others", &[], |_, (mut hp, _), _| hp.0 += 1);
        let budget = ComputeBudget::new(NonZeroUsize::MIN);
        budget.run(|| s.run(&mut w)).unwrap();
        assert!(
            s.timings()
                .iter()
                .all(|t| t.rows == Some(50) && t.worker == Some(std::thread::current().id()))
        );
        assert!(w.query::<Health>().all(|(_, h)| h.0 % 2 == 0));
    }
}

#[test]
fn sliding_archetype_boundary_repairs_edges_and_preserves_stamps() {
    let mut w = World::new();
    let mut buildings = Vec::new();
    for i in 0..10000 {
        w.spawn((Position(i), Health(i), Speed(i)));
        buildings.push(w.spawn((Position(i), Health(i))));
        w.spawn((Position(i),));
    }
    w.pack_archetypes(&[]);
    for pass in 0..20 {
        let rev = w.revision();
        for &id in &buildings[..100] {
            if pass % 2 == 0 {
                let n = w.get::<Position>(id).unwrap().0;
                w.insert(id, Speed(n)).unwrap();
            } else {
                w.remove::<Speed>(id);
            }
        }
        let stats = w.flush_archetypes();
        assert_eq!(stats.entities, 100);
        assert!(stats.inspected_rows <= 1200, "{stats:?}");
        assert_eq!(w.changed::<Health>(rev).count(), 0);
        assert_eq!(
            w.added::<Speed>(rev).count(),
            if pass % 2 == 0 { 100 } else { 0 }
        );
        assert_eq!(
            w.for_each_read::<(Read<Position>, Read<Health>, Read<Speed>)>(|id, (p, h, v)| {
                assert_eq!((p.0, h.0), (v.0, v.0));
                assert_eq!(w.get::<Speed>(id).unwrap().0, v.0);
            })
            .unwrap(),
            if pass % 2 == 0 { 10100 } else { 10000 }
        );
    }
}

#[test]
fn typed_change_pages_match_exact_stamps_after_moves_and_bulk_borrows() {
    let mut w = World::new();
    let ids: Vec<_> = (0..4099)
        .map(|i| w.spawn((Position(i), Health(i))))
        .collect();
    let rev = w.revision();
    for i in [0, 63, 64, 127, 1024, 4098] {
        w.get_mut::<Health>(ids[i]).unwrap().0 += 1;
    }
    w.remove::<Health>(ids[10]);
    let mut visited = vec![];
    w.for_each_read_since::<(Read<Position>, Changed<Health>)>(rev, |id, _| visited.push(id))
        .unwrap();
    assert!(
        visited
            .into_iter()
            .eq([0, 63, 64, 127, 1024, 4098].map(|i| ids[i]))
    );
    let rev = w.revision();
    w.for_each::<(Write<Health>,)>(|id, (mut hp,)| {
        if id == ids[2048] {
            hp.0 += 1;
        }
    })
    .unwrap();
    w.insert(ids[10], Health(99)).unwrap();
    w.pack_archetypes(&[]);
    let mut changed = vec![];
    w.for_each_read_since::<(Changed<Health>,)>(rev, |id, _| changed.push(id))
        .unwrap();
    changed.sort();
    assert_eq!(changed, [ids[10], ids[2048]]);
    assert_eq!(
        w.for_each_read_since::<(Added<Health>,)>(rev, |id, _| assert_eq!(id, ids[10]))
            .unwrap(),
        1
    );
}
