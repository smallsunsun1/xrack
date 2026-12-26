use crate::*;
use std::{
    num::NonZeroUsize,
    sync::{Mutex, mpsc},
    time::Duration,
};

#[derive(Component, Debug)]
struct Hp(i32);
#[derive(Component, Debug)]
struct Speed(i32);
#[derive(Component, Debug)]
struct Team;
#[derive(Component, Debug)]
struct Log(i32);
#[derive(Resource)]
struct Boost(i32);

#[test]
fn scoped_row_jobs_observe_changes_and_publish_only_at_the_outer_barrier() {
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        for i in 0..128 {
            w.spawn((Speed(i), Hp(0)));
        }
        let mut plan = Schedule::new();
        plan.set_execution(mode);
        plan.system(
            "dynamic",
            &[],
            System::params::<(Res<Boost>, Local<usize>)>(|(boost, tick), set, cmd| {
                let config = BatchingStrategy::default().min_batch_size(8);
                let n = set
                    .par_each_with::<(Write<Hp>, Read<Speed>)>(
                        cmd,
                        config,
                        |_, (mut hp, s), local| {
                            hp.0 += s.0 + boost.0;
                            if s.0 < 3 {
                                local.spawn((Log(s.0),));
                            }
                        },
                    )
                    .unwrap();
                assert_eq!(n, 128);
                assert_eq!(set.read::<(Changed<Hp>,)>(|_, _| {}).unwrap(), 128);
                assert_eq!(set.read::<(Read<Log>,)>(|_, _| {}).unwrap(), *tick * 3);
                *tick += 1;
            })
            .unwrap(),
        );
        plan.run(&mut w).unwrap();
        assert_eq!(w.query::<Log>().count(), 0);
        w.insert_resource(Boost(3));
        plan.run(&mut w).unwrap();
        plan.run(&mut w).unwrap();
        assert!(w.ordered::<Log>().map(|(_, n)| n.0).eq([0, 1, 2, 0, 1, 2]));
        assert!(
            w.ordered::<Hp>()
                .enumerate()
                .all(|(i, (_, hp))| hp.0 == (i as i32 + 3) * 2)
        );
    }
}

#[test]
fn dynamic_batch_inherits_parent_cursor_and_defers_structural_changes() {
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        let id = w.spawn((Hp(3), Speed(1)));
        let mut update = QueryBatch::new();
        update.each::<(Changed<Hp>,)>("audit", |_, (hp,), cmd| {
            cmd.spawn((Log(hp.0),));
        });
        update.par_each::<(Write<Speed>,)>("tick", |_, (mut v,), cmd| {
            v.0 += 1;
            cmd.spawn((Log(-v.0),));
        });
        let mut s = Schedule::new();
        s.set_execution(mode);
        s.system(
            "drive",
            &[],
            System::query_set(move |queries, cmd| {
                let old = queries.get::<Speed>(id).unwrap().0;
                cmd.spawn((Log(0),));
                queries.run_batch(&mut update, cmd).unwrap();
                assert_eq!(queries.get::<Speed>(id).unwrap().0, old + 1);
                assert_eq!(
                    queries.read::<(Read<Log>,)>(|_, _| {}).unwrap(),
                    if old == 1 {
                        0
                    } else if old == 2 {
                        4
                    } else {
                        7
                    }
                );
                cmd.spawn((Log(99),));
            })
            .run_if(|w| w.resource::<Boost>().is_some()),
        );
        w.insert_resource(Boost(2));
        s.run(&mut w).unwrap();
        s.run(&mut w).unwrap();
        w.remove_resource::<Boost>();
        w.get_mut::<Hp>(id).unwrap().0 = 7;
        s.run(&mut w).unwrap();
        w.insert_resource(Boost(2));
        s.run(&mut w).unwrap();
        assert!(
            w.ordered::<Log>()
                .map(|(_, l)| l.0)
                .eq([0, 3, -2, 99, 0, -3, 99, 0, 7, -4, 99])
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn dynamic_batch_proves_overlap_and_orders_conflicts_under_one_budget() {
    let budget = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    if budget.participants() < 2 {
        return;
    }
    let mut w = World::new();
    w.spawn((Hp(3), Speed(1)));
    let mut batch = QueryBatch::new();
    let (send, recv) = mpsc::sync_channel(1);
    let (reply, wait) = mpsc::sync_channel(1);
    let (recv, wait) = (Mutex::new(recv), Mutex::new(wait));
    batch.set_profiling(true);
    batch.each::<(Write<Hp>,)>("heal", move |_, (mut hp,), _| {
        send.send(()).unwrap();
        wait.lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        hp.0 += 1;
    });
    batch.each::<(Write<Speed>,)>("move", move |_, (mut v,), _| {
        recv.lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        reply.send(()).unwrap();
        v.0 += 2;
    });
    batch.each::<(Read<Hp>, Read<Speed>)>("read", |_, (hp, v), _| assert_eq!((hp.0, v.0), (4, 3)));
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.system(
        "driver",
        &[],
        System::query_set(move |q, cmd| {
            q.run_batch(&mut batch, cmd).unwrap();
            let timings = batch.timings();
            assert_eq!(timings[0].batch, timings[1].batch);
            assert_ne!(timings[0].worker, timings[1].worker);
            assert!(timings[2].batch > timings[0].batch);
        }),
    );
    budget.run(|| s.run(&mut w)).unwrap();
    assert_eq!(budget.busy_helpers(), 0);
}

#[test]
fn dynamic_batch_validation_and_unwind_leave_the_world_usable() {
    let mut w = World::new();
    let id = w.spawn((Hp(7), Speed(4), Team));
    w.spawn((Hp(1), Speed(3)));
    w.pack_archetypes(&[]);
    let mut invalid = QueryBatch::new();
    invalid.each::<(Write<Hp>,)>("write", |_, _, _| panic!("must validate first"));
    invalid.each::<(Write<Hp>, Read<Hp>)>("invalid", |_, _, _| {});
    let mut batch = QueryBatch::new();
    batch
        .each_filtered::<(Write<Hp>,), With<Team>>("one", |_, (mut hp,), cmd| {
            hp.0 += 1;
            cmd.spawn((Log(1),));
        })
        .unwrap();
    batch
        .each_filtered::<(Write<Hp>,), Without<Team>>("two", |_, (mut hp,), cmd| {
            hp.0 += 1;
            cmd.spawn((Log(2),));
            assert_ne!(hp.0, 2);
        })
        .unwrap();
    w.insert_resource(Boost(1));
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.system(
        "driver",
        &[],
        System::params::<(ResMut<Boost>,)>(move |(b,), q, cmd| {
            assert!(matches!(
                q.run_batch(&mut invalid, cmd),
                Err(ScheduleError::DuplicateComponent { .. })
            ));
            b.0 += 1;
            q.run_batch(&mut batch, cmd).unwrap();
        })
        .unwrap(),
    );
    let start = w.revision();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| plan.run(&mut w))).is_err());
    assert_eq!(w.query::<Log>().count(), 0);
    assert_eq!(w.changed::<Hp>(start).count(), 2);
    assert_eq!(w.resource::<Boost>().unwrap().0, 2);
    plan.run(&mut w).unwrap();
    assert_eq!(w.get::<Hp>(id).unwrap().0, 9);
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([1, 2]));
}

#[test]
fn bounded_runtime_queries_check_access_before_visiting_and_project_in_any_order() {
    type Set = ((Read<Speed>, Write<Hp>, Optional<Team>),);
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        let id = w.spawn((Hp(4), Speed(3), Team));
        w.spawn((Hp(0), Speed(1)));
        w.pack_archetypes(&[]);
        let mut s = Schedule::new();
        s.set_execution(mode);
        s.system(
            "runtime",
            &[],
            System::queries::<Set>(|mut views, _| {
                assert!(matches!(
                    views.try_each::<(Write<Speed>,)>(|_, _| panic!()),
                    Err(QueryAccessError::ReadOnly(_))
                ));
                assert!(matches!(
                    views.try_each::<(Read<Log>,)>(|_, _| panic!()),
                    Err(QueryAccessError::Undeclared(_))
                ));
                assert!(matches!(
                    views.try_each::<(Read<Hp>, Write<Hp>)>(|_, _| panic!()),
                    Err(QueryAccessError::Duplicate(_))
                ));
                let n = views
                    .try_each::<(Write<Hp>, With<Team>, Read<Speed>)>(|_, (mut hp, (), v)| {
                        hp.0 += v.0
                    })
                    .unwrap();
                assert_eq!(n, 1);
                assert_eq!(
                    views
                        .try_each::<(Read<Hp>, Without<Team>)>(|_, (h, ())| assert_eq!(h.0, 0))
                        .unwrap(),
                    1
                );
                assert_eq!(views.first().for_each(|_, _| {}), 2);
            })
            .unwrap(),
        );
        s.each::<(Read<Speed>,)>("shared", &[], |_, _, _| {});
        s.each::<(Read<Hp>,)>("dependent", &[], |_, _, _| {});
        if mode == Execution::Parallel {
            assert_eq!(s.batches().unwrap()[0].systems, ["runtime", "shared"]);
        }
        s.run(&mut w).unwrap();
        assert_eq!(w.get::<Hp>(id).unwrap().0, 7);
    }
}
