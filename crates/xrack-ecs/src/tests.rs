use super::*;
#[derive(Component, Debug, PartialEq, Eq)]
struct Position(i32);
#[derive(Component, Debug, PartialEq, Eq)]
struct Speed(i32);
#[derive(Component)]
#[ecs(crate = crate)]
struct Named<T> {
    value: T,
    #[ecs(skip)]
    _hidden: usize,
}
#[derive(Resource, Debug, PartialEq, Eq)]
struct Count(usize);

#[test]
fn stale_and_foreign_handles_cannot_mutate_replacements() {
    fn thread_safe<T: Send + Sync>() {}
    thread_safe::<World>();
    thread_safe::<Schedule>();
    let mut w = World::new();
    let a = w.spawn((Position(1), Speed(3)));
    let b = w.spawn((Position(2), Speed(4)));
    let c = w.spawn((Position(3),));
    assert!(w.despawn(a));
    assert!(!w.despawn(a));
    let d = w.spawn((Position(4), Speed(6)));
    assert_eq!(a.slot, d.slot);
    assert_eq!(w.entities().collect::<Vec<_>>(), [b, c, d]);
    assert!(w.insert(a, Position(99)).is_err());
    assert!(w.get::<Position>(a).is_none());
    assert_eq!(w.remove::<Speed>(a), None);
    assert_eq!(w.get::<Position>(d), Some(&Position(4)));
    assert_eq!(w.get::<Position>(c), Some(&Position(3)));
    let mut other = World::new();
    let foreign = other.spawn((Position(22),));
    assert!(!w.despawn(foreign));
    assert!(other.get::<Position>(a).is_none());
    assert!(w.try_spawn((Speed(1), Speed(2))).is_err());
    assert_eq!(w.len(), 3);
    w.clear();
    assert!(w.is_empty());
    assert_ne!(w.spawn(()), a);
}

#[test]
fn joins_track_only_matching_rows_and_respect_exclusive_borrows() {
    let mut w = World::new();
    let a = w.spawn((Position(0), Speed(5)));
    let b = w.spawn((Position(8),));
    let before = w.revision();
    assert_eq!(w.join_mut::<Speed, Speed>().count(), 0);
    assert!(w.get_pair_mut::<Speed, Speed>(a).is_none());
    assert!(w.get_two_mut::<Position>(a, a).is_none());
    assert!(w.get_pair_mut::<Position, Speed>(b).is_none());
    for (_, p, v) in w.join_mut::<Position, Speed>() {
        p.0 += v.0
    }
    assert_eq!(
        w.changed::<Position>(before).collect::<Vec<_>>(),
        [(a, &Position(5))]
    );
    assert_eq!(w.changed::<Speed>(before).count(), 0);
    assert_eq!(
        w.without::<Position, Speed>().next(),
        Some((b, &Position(8)))
    );
    w.insert(b, Speed(9)).unwrap();
    assert_eq!(w.insert(a, Speed(7)), Ok(Some(Speed(5))));
    assert_eq!(
        w.added::<Speed>(before).collect::<Vec<_>>(),
        [(b, &Speed(9))]
    );
    let (p, q) = w.get_two_mut::<Position>(b, a).unwrap();
    p.0 += q.0;
    assert_eq!(w.remove::<Position>(b), Some(Position(13)));
    assert_eq!(w.join::<Speed, Position>().count(), 1);
}

#[test]
fn derive_and_inspector_keep_field_metadata_out_of_values() {
    let mut w = World::new();
    let id = w.spawn((
        Named {
            value: 3,
            _hidden: 9,
        },
        Position(1),
    ));
    let info = w.inspect(id);
    assert_eq!(info.len(), 2);
    assert_eq!(
        info[0].fields,
        [Field {
            name: "value",
            ty: "T"
        }]
    );
    assert_eq!(info[1].fields[0].name, "0");
    assert_eq!(w.get::<Named<i32>>(id).unwrap().value, 3);
    w.insert_resource(Count(0));
    w.resource_mut::<Count>().unwrap().0 += 1;
    assert_eq!(w.remove_resource::<Count>(), Some(Count(1)));
}

#[test]
fn dependency_barriers_publish_in_registration_order_in_both_modes() {
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        let old = w.spawn((Position(4),));
        let mut schedule = Schedule::new();
        schedule.set_execution(mode);
        schedule.add("observe", &["one", "two"], |world, _| {
            assert_eq!(
                world
                    .query::<Position>()
                    .map(|(_, p)| p.0)
                    .collect::<Vec<_>>(),
                [1, 2]
            );
            assert_eq!(world.query::<Speed>().count(), 0);
        });
        schedule.read("one", &[], move |w, cmd| {
            assert!(w.contains(old));
            cmd.despawn(old);
            cmd.spawn((Position(1),));
        });
        schedule.read("two", &[], move |w, cmd| {
            assert!(w.contains(old));
            cmd.insert(old, Speed(9));
            cmd.spawn((Position(2),));
        });
        schedule.run(&mut w).unwrap();
    }
}

#[test]
fn invalid_graphs_fail_before_any_system_runs() {
    let mut w = World::new();
    let mut plan = Schedule::new();
    plan.add("first", &[], |w, _| {
        w.spawn(());
    });
    plan.add("second", &["third"], |_, _| {});
    assert!(matches!(
        plan.run(&mut w),
        Err(ScheduleError::Missing { .. })
    ));
    plan.add("third", &["second"], |_, _| {});
    assert!(matches!(plan.run(&mut w), Err(ScheduleError::Cycle(_))));
    plan.add("first", &[], |_, _| {});
    assert_eq!(plan.run(&mut w), Err(ScheduleError::Duplicate("first")));
    assert!(w.is_empty());
}
#[test]
fn checkpoint_remaps_cycles_and_rejects_dangling_rows() {
    #[derive(Component, Debug)]
    struct Parent(Entity);
    let mut world = World::new();
    let a = world.spawn(());
    let expired = world.spawn(());
    world.despawn(expired);
    let b = world.spawn((Parent(a),));
    world.insert(a, Parent(b)).unwrap();
    let mut saved = world.snapshot(|entity, key| {
        assert!(key(expired).is_none());
        key(world.get::<Parent>(entity).unwrap().0).unwrap()
    });
    assert_eq!(saved.rows, [RowId(1), RowId(0)]);
    let decode =
        |w: &mut World, id: Entity, row: &RowId, resolve: &dyn Fn(RowId) -> Option<Entity>| {
            let parent = resolve(*row).ok_or("missing parent")?;
            w.insert(id, Parent(parent))
                .map_err(|_| "invalid destination")?;
            Ok(())
        };
    let restored = saved.restore(decode).unwrap();
    let ids: Vec<_> = restored.entities().collect();
    assert_eq!(restored.get::<Parent>(ids[0]).unwrap().0, ids[1]);
    assert_eq!(restored.get::<Parent>(ids[1]).unwrap().0, ids[0]);
    assert!(!restored.contains(a));
    saved.rows[1] = RowId(9);
    assert!(matches!(saved.restore(decode), Err("missing parent")));
    assert_eq!(world.get::<Parent>(a).unwrap().0, b);
}

#[test]
fn dense_relocation_and_slot_reuse_match_a_reference_model() {
    use std::collections::BTreeMap;
    let mut w = World::new();
    let mut reference = BTreeMap::new();
    let mut seed = 37u32;
    for i in 0..2_000i32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        if reference.is_empty() || seed % 5 < 2 {
            reference.insert(w.spawn((Position(i),)), Some(i));
        } else {
            let id = *reference
                .keys()
                .nth(seed as usize % reference.len())
                .unwrap();
            match seed % 5 {
                2 => {
                    assert!(w.despawn(id));
                    reference.remove(&id);
                }
                3 => {
                    assert_eq!(w.remove::<Position>(id).map(|p| p.0), reference[&id]);
                    reference.insert(id, None);
                }
                _ => {
                    assert_eq!(
                        w.insert(id, Position(i)).unwrap().map(|p| p.0),
                        reference[&id]
                    );
                    reference.insert(id, Some(i));
                }
            }
        }
        assert_eq!(w.len(), reference.len());
        assert!(w.entities().eq(reference.keys().copied()));
        assert!(
            w.ordered::<Position>()
                .map(|(e, p)| (e, p.0))
                .eq(reference.iter().filter_map(|(&e, &p)| Some((e, p?))))
        );
    }
}
