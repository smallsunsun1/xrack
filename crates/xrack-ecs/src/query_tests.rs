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

type Allies = Or<(With<Player>, With<Frozen>)>;
type AllyRows = (Write<Health>, Write<Position>, Read<Speed>);
type EnemyRows = (Write<Position>, Write<Health>, Optional<Speed>);

#[test]
fn boolean_regions_lend_multiple_writes_across_reordered_tuples_and_edits() {
    let mut w = World::new();
    let ids: Vec<_> = (0..10003)
        .map(|n| {
            let id = w.spawn((Health(n), Position(n)));
            if n % 2 == 0 {
                w.insert(id, Player).unwrap();
            }
            if n % 3 == 0 {
                w.insert(id, Frozen).unwrap();
            }
            if n % 5 != 1 || n % 2 == 0 || n % 3 == 0 {
                w.insert(id, Speed(2)).unwrap();
            }
            id
        })
        .collect();
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.set_profiling(true);
    plan.system(
        "allies",
        &[],
        System::each_filtered::<AllyRows, Allies>(|_, (mut hp, mut pos, s), cmd| {
            if pos.0 == 0 {
                cmd.spawn((Log(1),));
            }
            hp.0 += s.0;
            pos.0 += 4;
        })
        .unwrap(),
    );
    plan.system(
        "enemies",
        &[],
        System::each_filtered::<EnemyRows, Not<Allies>>(|_, (mut pos, mut hp, s), cmd| {
            if pos.0 == 1 {
                cmd.spawn((Log(2),));
            }
            hp.0 -= s.map_or(1, |v| v.0);
            pos.0 -= 4;
        })
        .unwrap(),
    );
    plan.prepare(&mut w).unwrap();
    if !cfg!(target_family = "wasm") {
        assert_eq!(plan.batches().unwrap()[0].systems, ["allies", "enemies"]);
        assert!(w.query_plan::<AllyRows>().unwrap().dense_runs.is_some());
    }
    assert!(plan.timings().is_empty());
    let budget = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    for step in 0..2 {
        if step == 1 {
            w.remove::<Player>(ids[2]);
            w.insert(ids[5], Frozen).unwrap();
        }
        let since = w.revision();
        budget.run(|| plan.run(&mut w)).unwrap();
        if !cfg!(target_family = "wasm") && budget.participants() > 1 {
            assert_ne!(plan.timings()[0].worker, plan.timings()[1].worker);
        }
        assert_eq!(
            plan.timings().iter().filter_map(|s| s.rows).sum::<usize>(),
            ids.len()
        );
        assert_eq!(w.changed::<Health>(since).count(), ids.len());
        assert_eq!(w.changed::<Position>(since).count(), ids.len());
        assert_eq!(w.changed::<Speed>(since).count(), 0);
        for (i, &id) in ids.iter().enumerate() {
            let n = i as i32;
            let ally = i % 2 == 0 || i % 3 == 0;
            let applied = if step == 1 && (i == 2 || i == 5) {
                0
            } else if ally {
                step + 1
            } else {
                -step - 1
            };
            let speed = w.get::<Speed>(id).map_or(1, |s| s.0);
            assert_eq!(w.get::<Position>(id).unwrap().0, n + 4 * applied);
            assert_eq!(w.get::<Health>(id).unwrap().0, n + speed * applied);
        }
        if step == 0 {
            assert!(w.query::<Log>().map(|(_, l)| l.0).eq([1, 2]));
        }
    }
}

#[test]
fn only_proven_boolean_disjointness_can_relax_a_write_conflict() {
    fn groups<A: QueryFilter, B: QueryFilter>() -> usize {
        let mut s = Schedule::new();
        s.set_execution(Execution::Parallel);
        s.system(
            "one",
            &[],
            System::each_filtered::<(Write<Health>,), A>(|_, _, _| {}).unwrap(),
        );
        s.system(
            "two",
            &[],
            System::each_filtered::<(Write<Health>,), B>(|_, _, _| {}).unwrap(),
        );
        s.batches().unwrap().len()
    }
    assert_eq!(groups::<Allies, Without<Player>>(), 2);
    assert_eq!(groups::<Changed<Health>, Not<Changed<Health>>>(), 2);
    assert_eq!(groups::<Added<Player>, Without<Player>>(), 2);
    if !cfg!(target_family = "wasm") {
        assert_eq!(
            groups::<Not<(With<Player>, Without<Frozen>)>, (With<Player>, Without<Frozen>)>(),
            1
        );
    }
}

#[test]
fn coalesced_edits_follow_recycled_slots_and_last_membership() {
    let mut w = World::new();
    let id = w.spawn((Position(1), Speed(1)));
    let stable = w.spawn((Position(2), Speed(2)));
    w.pack_archetypes(&[]);
    let rev = w.revision();
    w.remove::<Speed>(id);
    w.insert(id, Speed(6)).unwrap();
    assert!(w.despawn(id));
    let tmp = w.spawn((Health(9),));
    assert!(w.despawn(tmp));
    let last = w.spawn((Position(3), Speed(4)));
    assert_eq!(last.slot, id.slot);
    w.remove::<Speed>(stable);
    w.insert(stable, Speed(3)).unwrap();
    w.remove::<Speed>(last);
    w.insert(last, Speed(5)).unwrap();
    assert_eq!(w.flush_archetypes().entities, 2);
    assert_eq!(w.flush_archetypes().entities, 0);
    assert_eq!(w.changed::<Speed>(rev).count(), 2);
    assert_eq!(w.query::<Health>().count(), 0);
    assert_eq!(
        w.for_each_read::<(Read<Position>, Read<Speed>)>(|id, (p, v)| {
            assert!(id == stable || id == last);
            assert_eq!((p.0, v.0), if id == last { (3, 5) } else { (2, 3) });
        }),
        Ok(2)
    );
}

#[derive(Resource)]
struct Distance(i32);

#[cfg(not(target_family = "wasm"))]
#[test]
fn typed_system_params_share_reads_and_order_conflicting_accesses() {
    let budget = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    if budget.participants() < 2 {
        return;
    }
    let (send, recv) = mpsc::sync_channel(1);
    let (reply, wait) = mpsc::sync_channel(1);
    let (recv, wait) = (Mutex::new(recv), Mutex::new(wait));
    let mut w = World::new();
    let id = w.spawn((Health(1), Speed(2)));
    w.insert_resource(Rate(3));
    w.insert_resource(Total(0));
    w.insert_resource(Distance(0));
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.set_profiling(true);
    plan.system(
        "heal",
        &[],
        System::params_for::<(Res<Rate>, ResMut<Total>, Local<i32>), (Write<Health>,)>(
            move |(rate, total, step), rows, cmd| {
                send.send(()).unwrap();
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                *step += 1;
                rows.for_each(|_, (mut hp,)| {
                    hp.0 += rate.0;
                    total.0 += hp.0;
                });
                cmd.spawn((Log(*step),));
            },
        )
        .unwrap(),
    );
    plan.system(
        "move",
        &[],
        System::params_for::<(Res<Rate>, ResMut<Distance>), (Write<Speed>,)>(
            move |(rate, dist), rows, _| {
                recv.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                reply.send(()).unwrap();
                rows.for_each(|_, (mut speed,)| {
                    speed.0 += rate.0;
                    dist.0 += speed.0;
                });
            },
        )
        .unwrap(),
    );
    plan.system(
        "report",
        &[],
        System::resources::<(Res<Total>, Res<Distance>, ResMut<Rate>)>(|(sum, dist, rate), cmd| {
            cmd.spawn((Log(sum.0 + dist.0),));
            rate.0 += 1;
        })
        .unwrap(),
    );
    let batches = plan.batches().unwrap();
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].systems, ["heal", "move"]);
    assert_eq!(batches[1].systems, ["report"]);
    for _ in 0..2 {
        budget.run(|| plan.run(&mut w)).unwrap();
        assert_ne!(plan.timings()[0].worker, plan.timings()[1].worker);
        assert_eq!(plan.timings()[1].rows, Some(1));
    }
    assert_eq!(w.get::<Health>(id).unwrap().0, 8);
    assert_eq!(w.get::<Speed>(id).unwrap().0, 9);
    assert_eq!(w.resource::<Total>().unwrap().0, 12);
    assert_eq!(w.resource::<Distance>().unwrap().0, 14);
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([1, 9, 2, 26]));
}

#[test]
fn missing_params_preserve_cursors_and_empty_queries_still_run() {
    assert!(
        System::params_for::<(Res<Rate>, ResMut<Rate>), (Write<Health>,)>(|_, _, _| {}).is_err()
    );
    assert!(
        System::params_for::<(Res<Rate>,), (Read<Health>, Write<Health>)>(|_, _, _| {}).is_err()
    );
    let mut w = World::new();
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.set_profiling(true);
    plan.system(
        "sum",
        &[],
        System::params_for::<(Res<Rate>, ResMut<Total>, Local<i32>), (Changed<Health>,)>(
            |(rate, total, count), rows, cmd| {
                *count += 1;
                cmd.spawn((Log(*count),));
                rows.for_each(|_, (hp,)| total.0 += hp.0 * rate.0);
            },
        )
        .unwrap(),
    );
    w.insert_resource(Total(0));
    w.spawn((Health(2),));
    let rev = w.resource_revision();
    plan.run(&mut w).unwrap();
    assert!(plan.timings()[0].skipped);
    assert!(!w.resource_changed::<Total>(rev));
    w.insert_resource(Rate(3));
    plan.run(&mut w).unwrap();
    assert_eq!(plan.timings()[0].rows, Some(1));
    plan.run(&mut w).unwrap();
    assert_eq!(plan.timings()[0].rows, Some(0));
    assert_eq!(w.resource::<Total>().unwrap().0, 6);
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([1, 2]));
}

#[test]
fn failed_typed_batch_restores_shared_and_unique_loans_before_retry() {
    let mut w = World::new();
    let id = w.spawn((Health(5),));
    w.insert_resource(Rate(2));
    w.insert_resource(Total(0));
    let stamp = w.resource_revision();
    let mut p = Schedule::new();
    p.set_execution(Execution::Parallel);
    p.system(
        "read",
        &[],
        System::resources::<(Res<Rate>,)>(|(r,), cmd| {
            cmd.spawn((Log(r.0),));
        })
        .unwrap(),
    );
    p.system(
        "fail",
        &[],
        System::params_for::<(Res<Rate>, ResMut<Total>, Local<bool>), (Write<Health>,)>(
            |(r, total, done), rows, cmd| {
                rows.for_each(|_, (mut hp,)| {
                    hp.0 += r.0;
                    total.0 += 1;
                });
                cmd.spawn((Log(3),));
                if !*done {
                    *done = true;
                    panic!("injected failure");
                }
            },
        )
        .unwrap(),
    );
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.run(&mut w))).is_err());
    assert_eq!(w.query::<Log>().count(), 0);
    assert_eq!(w.get::<Health>(id).unwrap().0, 7);
    assert_eq!(w.resource::<Total>().unwrap().0, 1);
    assert!(!w.resource_changed::<Rate>(stamp));
    assert!(w.resource_changed::<Total>(stamp));
    p.run(&mut w).unwrap();
    assert_eq!(w.get::<Health>(id).unwrap().0, 9);
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([2, 3]));
}

#[test]
fn filtered_ranges_fall_back_on_pending_and_sparse_markers() {
    let mut w = World::new();
    let a = w.spawn((Health(1), Player));
    let b = w.spawn((Health(2),));
    let c = w.spawn((Health(3), Frozen));
    let check = |w: &mut World, expected: &[Entity]| {
        let mut read = Vec::new();
        let mut write = Vec::new();
        w.for_each_read_filtered::<(Read<Health>,), Allies>(Revision::default(), |id, _| {
            read.push(id)
        })
        .unwrap();
        w.for_each_filtered::<(Write<Health>,), Allies>(|id, (mut h,)| {
            write.push(id);
            h.0 += 1;
        })
        .unwrap();
        assert_eq!(read, write);
        assert_eq!(read.len(), expected.len());
        assert!(expected.iter().all(|id| read.contains(id)));
    };
    w.pack_archetypes(&[]);
    check(&mut w, &[a, c]);
    w.insert(b, Player).unwrap();
    w.remove::<Player>(a);
    check(&mut w, &[b, c]);
    w.flush_archetypes();
    check(&mut w, &[b, c]);
    w.pack_archetypes(&[std::any::TypeId::of::<Player>()]);
    check(&mut w, &[b, c]);
    w.remove::<Player>(b);
    check(&mut w, &[c]);
}

#[test]
fn panic_in_later_block_keeps_all_column_stamps_and_discards_both_command_buffers() {
    let mut w = World::new();
    for i in 0..131 {
        w.spawn((Position(i), Health(i), Player));
        w.spawn((Position(i), Health(i)));
    }
    w.pack_archetypes(&[]);
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.system(
        "a",
        &[],
        System::each_filtered::<(Write<Health>, Write<Position>), Allies>(
            |_, (mut h, mut p), cmd| {
                h.0 += 1;
                p.0 += 1;
                cmd.spawn((Log(1),));
            },
        )
        .unwrap(),
    );
    s.system(
        "b",
        &[],
        System::each_filtered::<(Write<Position>, Write<Health>), Not<Allies>>(
            |_, (mut p, mut h), cmd| {
                p.0 += 1;
                cmd.spawn((Log(2),));
                if p.0 == 101 {
                    panic!("later block");
                }
                h.0 += 1;
            },
        )
        .unwrap(),
    );
    let since = w.revision();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run(&mut w))).is_err());
    assert_eq!(w.changed::<Position>(since).count(), 232);
    assert_eq!(w.changed::<Health>(since).count(), 231);
    assert_eq!(w.query::<Log>().count(), 0);
    assert_eq!(w.query::<Position>().count(), 262);
}

#[test]
fn schedule_preparation_does_not_invoke_conditions_or_skip_first_change() {
    let mut w = World::new();
    w.spawn((Health(3),));
    let mut s = Schedule::new();
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let called = seen.clone();
    s.system(
        "once",
        &[],
        System::each::<(Changed<Health>,)>(|_, (h,), cmd| {
            cmd.spawn((Log(h.0),));
        })
        .run_if(move |_| {
            called.store(true, std::sync::atomic::Ordering::Relaxed);
            true
        }),
    );
    let since = w.revision();
    s.prepare(&mut w).unwrap();
    assert_eq!(since, w.revision());
    assert!(!seen.load(std::sync::atomic::Ordering::Relaxed));
    s.run(&mut w).unwrap();
    s.prepare(&mut w).unwrap();
    s.run(&mut w).unwrap();
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([3]));
}

#[test]
fn transitions_are_bidirectional_but_never_follow_recycled_groups() {
    let mut w = World::new();
    let a = w.spawn((Position(1),));
    let b = w.spawn((Position(2),));
    let c = w.spawn((Position(3), Speed(4)));
    w.pack_archetypes(&[]);
    w.insert(a, Speed(9)).unwrap();
    let first = w.flush_archetypes();
    assert_eq!((first.transition_hits, first.transition_misses), (0, 1));
    w.remove::<Speed>(a);
    assert_eq!(w.flush_archetypes().transition_hits, 1);
    // Retire the only member of the destination and reuse its group index
    // for a different signature before traversing the former edge again.
    w.despawn(c);
    w.flush_archetypes();
    w.spawn((Health(9),));
    w.flush_archetypes();
    w.insert(b, Speed(6)).unwrap();
    let refreshed = w.flush_archetypes();
    assert_eq!(
        (refreshed.transition_hits, refreshed.transition_misses),
        (0, 1)
    );
    assert_eq!(
        w.for_each_read::<(Read<Speed>, Read<Position>)>(|id, (s, p)| {
            assert_eq!((id, s.0, p.0), (b, 6, 2));
        }),
        Ok(1)
    );
    w.insert(a, Speed(2)).unwrap();
    assert_eq!(w.flush_archetypes().transition_hits, 1);
    // The source just became vacant too. Its incoming edge is now stale.
    w.remove::<Speed>(a);
    assert_eq!(w.flush_archetypes().transition_misses, 1);
    w.remove::<Speed>(b);
    w.insert(b, Speed(8)).unwrap();
    assert_eq!(w.flush_archetypes().entities, 0);
    assert_eq!(w.get::<Speed>(b).unwrap().0, 8);
    w.pack_archetypes(&[std::any::TypeId::of::<Speed>()]);
    w.insert(a, Speed(1)).unwrap();
    assert_eq!(w.flush_archetypes().transition_hits, 0);
}

#[test]
fn repeated_structural_batch_reuses_edges_across_ticks_and_layout_rebuilds() {
    let mut w = World::new();
    let ids: Vec<_> = (0..512).map(|i| w.spawn((Position(i),))).collect();
    w.spawn((Position(-1), Speed(2)));
    w.pack_archetypes(&[]);
    for tick in 0..16 {
        if tick == 8 {
            w.pack_archetypes(&[]);
        }
        for &id in &ids[..100] {
            if tick % 2 == 0 {
                w.insert(id, Speed(tick)).unwrap();
            } else {
                w.remove::<Speed>(id);
            }
        }
        let stats = w.flush_archetypes();
        let cold = usize::from(tick == 0 || tick == 8);
        assert_eq!(
            (
                stats.entities,
                stats.transition_hits,
                stats.transition_misses
            ),
            (100, 100 - cold, cold)
        );
        let count = w
            .for_each_read::<(Read<Position>, Read<Speed>)>(|_, (p, s)| {
                assert_eq!(s.0, if p.0 < 0 { 2 } else { tick });
            })
            .unwrap();
        assert_eq!(count, if tick % 2 == 0 { 101 } else { 1 });
    }
}

#[test]
fn single_writer_chunks_keep_order_and_rebase_shared_slices_across_groups() {
    let mut world = World::new();
    let mut ids = Vec::new();
    for n in 0..2051 {
        let id = world.spawn((Position(n),));
        if n >= 257 {
            world.insert(id, Speed(n + 1)).unwrap();
        }
        if n >= 1291 {
            world.insert(id, Player).unwrap();
        }
        ids.push(id);
    }
    world.pack_archetypes(&[]);
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    schedule.set_profiling(true);
    schedule.par_each_with::<(Write<Position>, Read<Speed>, Optional<Player>)>(
        "move",
        &[],
        BatchingStrategy::default().min_batch_size(8),
        |_, (mut p, s, team), cmd| {
            assert_eq!(s.0, p.0 + 1);
            assert_eq!(team.is_some(), p.0 >= 1291);
            if p.0 % 29 == 0 {
                cmd.spawn((Log(p.0),));
            }
            if p.0 % 2 == 0 {
                p.0 += 1;
            }
        },
    );
    let expected = world
        .query::<Position>()
        .filter_map(|(_, p)| (p.0 >= 257 && p.0 % 29 == 0).then_some(p.0))
        .collect::<Vec<_>>();
    let before = world.revision();
    let budget = ComputeBudget::new(NonZeroUsize::MAX);
    budget.run(|| schedule.run(&mut world)).unwrap();
    assert!(world.ordered::<Log>().map(|(_, l)| l.0).eq(expected));
    assert_eq!(schedule.timings()[0].rows, Some(2051 - 257));
    assert_eq!(
        world.changed::<Position>(before).count(),
        (257..2051).filter(|n| n % 2 == 0).count()
    );
    assert_eq!(world.changed::<Speed>(before).count(), 0);
    assert_eq!(budget.busy_helpers(), 0);
    for (n, id) in ids.into_iter().enumerate() {
        assert_eq!(
            world.get::<Position>(id).unwrap().0,
            n as i32 + i32::from(n >= 257 && n % 2 == 0)
        );
    }
}
