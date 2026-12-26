use crate::*;
use std::{collections::HashSet, num::NonZeroUsize};

#[derive(Component, Debug)]
struct A;
#[derive(Component, Debug)]
struct B;
#[derive(Component, Debug)]
struct Hp(i32);
#[derive(Component, Debug)]
struct Mass(i32);
#[derive(Component, Debug)]
struct Speed(i32);
#[derive(Component, Debug)]
struct Log(i32);
#[derive(Resource)]
struct Total(i32);
#[derive(Resource)]
struct Rate(i32);

type Both = (With<A>, With<B>);
type OnlyA = (With<A>, Without<B>);
type OnlyB = (Without<A>, With<B>);
type Neither = Not<Or<(With<A>, With<B>)>>;

fn lane<F: QueryFilter>(n: i32) -> Result<System, DuplicateComponent> {
    System::each_filtered::<(Write<Hp>, Write<Speed>, Read<Mass>), F>(
        move |_, (mut hp, mut v, m), cmd| {
            if m.0 < 4 {
                cmd.spawn((Log(n),));
            }
            hp.0 += n;
            v.0 += m.0 + n;
        },
    )
}

fn four() -> Result<Schedule, DuplicateComponent> {
    let mut s = Schedule::new();
    s.set_profiling(true);
    s.set_execution(Execution::Parallel);
    s.system("ab", &[], lane::<Both>(3)?)
        .system("a", &[], lane::<OnlyA>(1)?)
        .system("b", &[], lane::<OnlyB>(2)?)
        .system("none", &[], lane::<Neither>(0)?);
    Ok(s)
}

#[test]
fn four_disjoint_writers_respect_the_budget_and_publish_in_registration_order()
-> Result<(), DuplicateComponent> {
    for width in [1, 2, 4] {
        let mut w = World::new();
        let ids: Vec<_> = (0..1031)
            .map(|i| {
                let id = w.spawn((Hp(0), Speed(0), Mass(i)));
                if i & 1 != 0 {
                    w.insert(id, A).unwrap();
                }
                if i & 2 != 0 {
                    w.insert(id, B).unwrap();
                }
                id
            })
            .collect();
        w.pack_archetypes(&[]);
        let mut s = four()?;
        if !cfg!(target_family = "wasm") {
            assert_eq!(s.batches().unwrap()[0].systems, ["ab", "a", "b", "none"]);
        }
        let budget = ComputeBudget::new(NonZeroUsize::new(width).unwrap());
        let rev = w.revision();
        budget.run(|| s.run(&mut w)).unwrap();
        let workers = s
            .timings()
            .iter()
            .filter_map(|t| t.worker)
            .collect::<HashSet<_>>();
        assert!(workers.len() <= budget.participants());
        if budget.participants() > 1 {
            assert!(workers.len() > 1);
        }
        assert_eq!(budget.busy_helpers(), 0);
        assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([3, 1, 2, 0]));
        assert_eq!(w.changed::<Hp>(rev).count(), ids.len());
        assert_eq!(w.changed::<Speed>(rev).count(), ids.len());
        assert_eq!(w.changed::<Mass>(rev).count(), 0);
        for (i, id) in ids.into_iter().enumerate() {
            assert_eq!(w.get::<Hp>(id).unwrap().0, (i % 4) as i32);
            assert_eq!(w.get::<Speed>(id).unwrap().0, (i + i % 4) as i32);
        }
    }
    Ok(())
}

#[test]
fn region_planner_checks_nonadjacent_conflicts_and_empty_lanes() -> Result<(), DuplicateComponent> {
    let mut s = four()?;
    s.system("again", &[], lane::<Both>(9)?);
    if !cfg!(target_family = "wasm") {
        let groups = s.batches().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].systems, ["again"]);
    }
    let mut w = World::new();
    let id = w.spawn((Hp(0), Speed(0), Mass(1), A, B));
    w.spawn((Hp(0), Speed(0), Mass(2), A));
    w.pack_archetypes(&[]);
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Hp>(id).unwrap().0, 12);
    assert_eq!(s.timings()[2].rows, Some(0));
    assert_eq!(s.timings()[3].rows, Some(0));
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([3, 1, 9]));
    w.set_auto_packing(false);
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Hp>(id).unwrap().0, 24);
    Ok(())
}

#[test]
fn failed_third_writer_restores_stamps_and_allows_retry() -> Result<(), DuplicateComponent> {
    let mut w = World::new();
    w.spawn((Hp(0), Speed(0), Mass(1), A, B));
    w.spawn((Hp(0), Speed(0), Mass(2), A));
    let id = w.spawn((Hp(0), Speed(0), Mass(3), B));
    w.pack_archetypes(&[]);
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.system("ab", &[], lane::<Both>(3)?)
        .system("a", &[], lane::<OnlyA>(1)?)
        .system(
            "b",
            &[],
            System::each_filtered::<(Write<Hp>,), OnlyB>(|_, (mut hp,), cmd| {
                hp.0 += 1;
                cmd.spawn((Log(2),));
                assert_ne!(hp.0, 1, "fail first visit");
            })?,
        );
    let rev = w.revision();
    let budget = ComputeBudget::new(NonZeroUsize::new(3).unwrap());
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| budget.run(|| s.run(&mut w))))
            .is_err()
    );
    assert_eq!(w.query::<Log>().count(), 0);
    assert_eq!(w.changed::<Hp>(rev).count(), 3);
    assert_eq!(w.changed::<Speed>(rev).count(), 2);
    assert_eq!(budget.busy_helpers(), 0);
    budget.run(|| s.run(&mut w)).unwrap();
    assert_eq!(w.get::<Hp>(id).unwrap().0, 2);
    assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([3, 1, 2]));
    Ok(())
}

type Update = (
    (Read<Mass>, Optional<A>, Read<Hp>),
    (Write<Hp>, Read<Mass>),
    (Changed<Hp>, Optional<B>),
);
#[test]
fn query_sets_merge_accesses_and_project_views_in_tuple_order() {
    for execution in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        let x = w.spawn((Mass(2), Hp(1), Speed(1), A));
        let y = w.spawn((Mass(3), Hp(4), Speed(1)));
        w.insert_resource(Total(0));
        w.insert_resource(Rate(2));
        w.pack_archetypes(&[]);
        let mut s = Schedule::new();
        s.set_execution(execution);
        s.set_profiling(true);
        s.system(
            "hp",
            &[],
            System::params_for_queries::<(Res<Rate>, ResMut<Total>, Local<i32>), Update>(
                |(rate, total, count), mut rows, cmd| {
                    *count += 1;
                    cmd.spawn((Log(*count),));
                    rows.first()
                        .for_each(|_, (m, a, _)| assert_eq!(m.0 == 2, a.is_some()));
                    rows.second()
                        .for_each(|_, (mut hp, m)| hp.0 += rate.0 * m.0);
                    total.0 = 0;
                    rows.third().for_each(|_, (hp, b)| {
                        assert!(b.is_none());
                        total.0 += hp.0;
                    });
                    let mut check = 0;
                    rows.first().for_each(|_, (_, _, hp)| check += hp.0);
                    assert_eq!(total.0, check);
                },
            )
            .unwrap(),
        );
        s.system(
            "speed",
            &[],
            System::queries::<((Read<Mass>,), (Write<Speed>, Read<Mass>))>(|mut rows, _| {
                assert_eq!(rows.first().for_each(|_, _| {}), 2);
                rows.second().for_each(|_, (mut v, m)| v.0 += m.0);
            })
            .unwrap(),
        );
        s.each::<(Read<Hp>,)>("reader", &[], |_, _, _| {});
        if execution == Execution::Parallel {
            let batches = s.batches().unwrap();
            assert_eq!(batches[0].systems, ["hp", "speed"]);
            assert_eq!(batches[1].systems, ["reader"]);
        }
        for _ in 0..2 {
            s.run(&mut w).unwrap();
        }
        assert_eq!(s.timings()[0].rows, Some(8));
        assert_eq!(s.timings()[0].row_batches, 4);
        assert_eq!(w.get::<Hp>(x).unwrap().0, 9);
        assert_eq!(w.get::<Hp>(y).unwrap().0, 16);
        assert_eq!(w.resource::<Total>().unwrap().0, 25);
        assert_eq!(w.get::<Speed>(y).unwrap().0, 7);
        assert!(w.ordered::<Log>().map(|(_, l)| l.0).eq([1, 2]));
    }
}
#[test]
fn query_set_rejects_duplicate_terms_and_restores_loans_on_unwind() {
    type Bad = ((Read<Mass>,), (Read<Hp>, Write<Hp>));
    assert!(System::queries::<Bad>(|_, _| {}).is_err());
    let mut w = World::new();
    let id = w.spawn((Hp(4),));
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.set_profiling(true);
    s.system(
        "edit",
        &[],
        System::params_for_queries::<(ResMut<Total>, Local<bool>), ((Changed<Hp>,), (Write<Hp>,))>(
            |(t, done), mut rows, cmd| {
                rows.first().for_each(|_, (hp,)| t.0 += hp.0);
                rows.second().for_each(|_, (mut hp,)| hp.0 += 1);
                cmd.spawn((Log(1),));
                if !*done {
                    *done = true;
                    panic!("injected");
                }
            },
        )
        .unwrap(),
    );
    s.each::<(Read<Speed>,)>("other", &[], |_, _, _| {});
    s.run(&mut w).unwrap();
    assert!(s.timings()[0].skipped);
    w.insert_resource(Total(0));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run(&mut w))).is_err());
    assert_eq!(w.resource::<Total>().unwrap().0, 4);
    assert_eq!(w.get::<Hp>(id).unwrap().0, 5);
    assert_eq!(w.query::<Log>().count(), 0);
    s.run(&mut w).unwrap();
    assert_eq!(w.resource::<Total>().unwrap().0, 9);
    assert_eq!(w.query::<Log>().count(), 1);
}
