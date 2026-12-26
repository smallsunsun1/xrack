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
fn recycled_columns_keep_capacity_but_forget_history_and_values() {
    let mut w = World::new();
    let a = w.spawn((Position(1), Speed(1)));
    let b = w.spawn((Position(2),));
    w.set_parent(b, Some(a)).unwrap();
    w.insert_resource(Count(10));
    w.send(Note(7));
    let capacity = w.column::<Position>().unwrap().data.capacity();
    let before = w.revision();
    let mut w = w.recycle();
    assert!(!before.same_world(w.revision()));
    assert!(w.is_empty() && w.resource::<Count>().is_none());
    assert!(w.current_events::<Note>().is_empty());
    assert!(w.parent(b).is_none());
    let empty = w.revision();
    assert!(!w.component_changed::<Position>(empty));
    assert!(!w.membership_changed::<Position>(empty));
    assert_eq!(w.column::<Position>().unwrap().data.capacity(), capacity);
    let c = w.spawn((Position(3),));
    assert_eq!(a.slot, c.slot);
    assert_ne!(a, c);
    assert!(!w.contains(a));
    assert_eq!(w.get::<Position>(a), None);
    assert_eq!(w.get::<Speed>(c), None);
    assert_eq!(w.added::<Position>(empty).count(), 1);
}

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

#[derive(Component, Debug, PartialEq)]
struct Life(i32);
#[derive(Component)]
struct Sleeping;

#[test]
fn typed_queries_track_real_writes_and_filter_before_borrowing() {
    let mut w = World::new();
    let removed = w.spawn((Speed(1),));
    let a = w.spawn((Position(3), Speed(5), Life(10)));
    let b = w.spawn((Position(2), Speed(4)));
    let c = w.spawn((Position(5), Speed(1), Sleeping));
    let d = w.spawn((Position(8), Life(8)));
    w.despawn(removed); // displace the packed Speed row, not Position
    let before = w.revision();
    let mut rows = Vec::new();
    let n = w
        .for_each::<(
            Write<Position>,
            Read<Speed>,
            Optional<Life>,
            Without<Sleeping>,
        )>(|id, (mut p, v, health, ())| {
            rows.push(id);
            if health.is_some() {
                p.0 += v.0;
            } else {
                assert!(!p.set_if_neq(Position(2)));
            }
        })
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(rows, [a, b]);
    assert_eq!(
        w.changed::<Position>(before).collect::<Vec<_>>(),
        [(a, &Position(8))]
    );
    assert_eq!(w.changed::<Speed>(before).count(), 0);
    assert_eq!(w.get::<Position>(c), Some(&Position(5)));
    let before = w.revision();
    w.for_each::<(Read<Position>, With<Life>, Write<Speed>)>(|id, (p, (), mut v)| {
        assert_eq!(id, a);
        v.0 = p.0;
    })
    .unwrap();
    assert_eq!(
        w.changed::<Speed>(before)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        [a]
    );
    assert_eq!(w.changed::<Position>(before).count(), 0);
    w.remove::<Position>(a);
    let mut visited = vec![];
    w.for_each::<(Read<Position>, Optional<Speed>)>(|id, (_, v)| {
        visited.push((id, v.map(|v| v.0)))
    })
    .unwrap();
    assert_eq!(visited, [(d, None), (b, Some(4)), (c, Some(1))]);
    w.clear();
    assert_eq!(
        w.for_each::<(Write<Position>, Read<Speed>)>(|_, _| panic!())
            .unwrap(),
        0
    );
    let id = w.spawn((Position(1),));
    assert_eq!(
        w.for_each::<(Write<Position>, Optional<Speed>, Without<Sleeping>)>(|e, (_, v, ())| {
            assert_eq!(e, id);
            assert!(v.is_none());
        })
        .unwrap(),
        1
    );
}

#[test]
fn query_alias_errors_precede_all_edits() {
    let mut w = World::new();
    w.spawn((Position(7),));
    let revision = w.revision();
    assert!(
        w.for_each::<(Write<Position>, Read<Position>)>(|_, _| panic!())
            .is_err()
    );
    assert_eq!(w.revision(), revision);
    let mut s = Schedule::new();
    s.add("first", &[], |w, _| w.clear());
    s.each::<(Write<Speed>, Write<Speed>)>("bad", &["first"], |_, _, _| panic!());
    for mode in [Execution::Serial, Execution::Parallel] {
        s.set_execution(mode);
        assert_eq!(
            s.run(&mut w),
            Err(ScheduleError::DuplicateComponent {
                system: "bad",
                component: type_name::<Speed>()
            })
        );
        assert_eq!(w.revision(), revision);
        assert_eq!(w.len(), 1);
    }
}

#[derive(Debug, PartialEq)]
struct Note(i32);
#[test]
fn compiled_access_plan_separates_conflicts_without_publishing_early() {
    let mut schedule = Schedule::new();
    schedule.each::<(Write<Position>, Read<Speed>)>("move", &[], |_, (mut p, s), out| {
        p.0 += s.0;
        out.send(Note(p.0));
    });
    schedule.each::<(Write<Life>, Read<Speed>)>("damage", &[], |_, (mut hp, s), out| {
        hp.0 -= s.0;
        out.send(Note(hp.0));
    });
    schedule.each::<(Read<Position>, Write<Life>)>("gain", &[], |_, (p, mut hp), out| {
        hp.0 += p.0;
        out.send(Note(hp.0));
    });
    schedule.system(
        "conditional",
        &[],
        System::read(|w, out| {
            assert!(w.current_events::<Note>().is_empty());
            out.send(Note(42));
        })
        .run_if(|w| w.query::<Life>().any(|(_, l)| l.0 == 13)),
    );
    schedule.read("after", &["conditional"], |w, _| {
        assert_eq!(
            w.current_events::<Note>(),
            [Note(5), Note(8), Note(13), Note(42)]
        );
    });
    let mut versions = vec![];
    for mode in [Execution::Parallel, Execution::Serial, Execution::Parallel] {
        schedule.set_execution(mode);
        let plan = schedule.batches().unwrap();
        assert_eq!(plan.len(), if mode == Execution::Parallel { 4 } else { 5 });
        assert_eq!(plan.last().unwrap().wave, 1);
        if mode == Execution::Parallel {
            assert_eq!(plan[0].systems, ["move", "damage"]);
            assert_eq!(plan[1].systems, ["gain"]);
            assert_eq!(plan[1].wave, 0);
        }
        let mut w = World::new();
        let id = w.spawn((Life(10), Position(3), Speed(2)));
        let before = w.revision();
        schedule.run(&mut w).unwrap();
        assert_eq!(w.get::<Life>(id), Some(&Life(13)));
        assert_eq!(w.changed::<Speed>(before).count(), 0);
        versions.push(w.revision().value);
    }
    assert!(versions.iter().all(|n| *n == versions[0]));
}

#[test]
fn missing_columns_and_skipped_systems_can_become_ready_without_recompiling() {
    let mut w = World::new();
    let id = w.spawn((Position(2),));
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    schedule.each::<(Write<Position>, Optional<Speed>)>("advance", &[], |_, (mut p, s), _| {
        if let Some(speed) = s {
            p.0 += speed.0;
        }
    });
    schedule.each::<(Write<Life>, Read<Speed>)>("heal", &[], |_, (mut hp, s), _| hp.0 += s.0);
    schedule.system(
        "install",
        &[],
        System::write(move |_, commands| {
            commands.insert(id, Speed(3));
            commands.insert(id, Life(20));
            commands.insert_resource(Count(1));
        })
        .run_if(|w| w.resource::<Count>().is_none())
        .run_if(move |w| {
            assert!(!w.has::<Speed>(id));
            true
        }),
    );
    schedule.read("observer", &["install"], move |w, _| {
        assert_eq!(w.get::<Speed>(id), Some(&Speed(3)))
    });
    let before = w.revision();
    schedule.run(&mut w).unwrap();
    assert_eq!(w.changed::<Position>(before).count(), 0);
    schedule.run(&mut w).unwrap();
    assert_eq!(w.get::<Position>(id), Some(&Position(5)));
    assert_eq!(w.get::<Life>(id), Some(&Life(23)));
}

#[test]
fn event_readers_are_independent_and_report_expired_unread_events() {
    let mut w = World::new();
    let revision = w.revision();
    let mut a = EventReader::<Note>::default();
    let mut b = EventReader::<Note>::from_now(&w);
    w.send(Note(1));
    w.send(Note(2));
    w.send(7u64);
    assert_eq!(a.read(&w).next(), Some(&Note(1)));
    let mut c = EventReader::<Note>::from_now(&w);
    w.advance_events();
    w.send(Note(3));
    assert_eq!(a.read(&w).map(|n| n.0).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(c.read(&w).map(|n| n.0).collect::<Vec<_>>(), [3]);
    assert_eq!(b.missed(&w), 0);
    w.advance_events();
    assert_eq!(b.missed(&w), 2);
    assert!(w.current_events::<Note>().is_empty());
    assert_eq!(b.read(&w).next(), Some(&Note(3)));
    assert_eq!(b.missed(&w), 0);
    assert_eq!(w.revision(), revision);
    w.clear();
    w.send(Note(4));
    assert_eq!(a.read(&w).next(), Some(&Note(4)));
    assert_eq!(b.read(&w).next(), Some(&Note(4)));
    assert_eq!(c.missed(&w), 0);
}

#[test]
fn subscriber_cursors_survive_skips_and_reset_on_world_replacement() {
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    let mut sequence = 0i32;
    schedule.add("producer", &[], move |_, out| {
        sequence += 1;
        out.send(Note(sequence));
    });
    schedule.system(
        "delayed",
        &["producer"],
        System::on::<Note>(|_, note, out| out.send(note.0))
            .run_if(|w| w.resource::<Count>().is_some()),
    );
    schedule.on::<Note>("immediate", &["producer"], |_, note, out| out.send(-note.0));
    let mut w = World::new();
    schedule.run(&mut w).unwrap();
    assert_eq!(w.current_events::<i32>(), [-1]);
    w.advance_events();
    w.insert_resource(Count(1));
    schedule.run(&mut w).unwrap();
    assert_eq!(w.current_events::<i32>(), [1, 2, -2]);
    w.advance_events();
    schedule.run(&mut w).unwrap();
    assert_eq!(w.current_events::<i32>(), [3, -3]);
    w.clear();
    schedule.run(&mut w).unwrap();
    assert_eq!(w.current_events::<i32>(), [-4]);
}

#[test]
fn column_cursors_distinguish_membership_from_writes_on_every_access_path() {
    let mut w = World::new();
    let a = w.spawn((Position(0), Speed(1)));
    let b = w.spawn((Position(2), Speed(2)));
    let tick = w.revision();
    let spare = w.spawn((Life(5),));
    w.despawn(spare);
    assert!(w.structure_changed(tick));
    assert!(w.membership_changed::<Life>(tick));
    assert!(!w.component_changed::<Position>(tick));
    assert!(w.get_pair_mut::<Position, Life>(a).is_none());
    assert_eq!(w.join_mut::<Position, Life>().count(), 0);
    w.query_mut::<Speed>().take(0).for_each(drop);
    w.for_each::<(Write<Position>, Read<Speed>)>(|_, (p, v)| assert!(p.0 <= v.0))
        .unwrap();
    assert!(!w.component_changed::<Speed>(tick));
    assert!(!w.component_changed::<Position>(tick));
    assert_eq!(w.changed::<Position>(tick).count(), 0);

    macro_rules! check {
        ($op:expr,$($col:ty),+) => {{
            let prev=w.revision();
            $op;
            $(
                assert!(w.component_changed::<$col>(prev));
                assert!(!w.membership_changed::<$col>(prev));
                assert!(w.changed::<$col>(prev).next().is_some());
                assert_eq!(w.added::<$col>(prev).count(),0);
            )+
        }};
    }
    check!(w.get_mut::<Position>(a).unwrap().0 += 1, Position);
    check!(w.insert(b, Position(2)).unwrap(), Position);
    check!(w.get_two_mut::<Position>(a, b).unwrap().1.0 += 1, Position);
    check!(
        w.get_pair_mut::<Position, Speed>(a).unwrap().0.0 += 1,
        Position,
        Speed
    );
    check!(w.query_mut::<Position>().next().unwrap().1.0 += 1, Position);
    check!(
        w.join_mut::<Position, Speed>().next().unwrap().1.0 += 1,
        Position
    );
    check!(
        w.for_each_pair_mut::<Position, Speed>(|_, p, s| p.0 += s.0),
        Position,
        Speed
    );
    check!(
        w.for_each::<(Read<Position>, Write<Speed>)>(|_, (p, mut v)| v.0 = p.0)
            .unwrap(),
        Speed
    );
    let before = w.revision();
    w.remove::<Position>(a);
    assert!(w.membership_changed::<Position>(before));
    assert!(w.component_changed::<Position>(before));
    assert!(!w.membership_changed::<Speed>(before));
    let before = w.revision();
    w.despawn(b);
    assert!(w.membership_changed::<Position>(before));
    assert!(w.membership_changed::<Speed>(before));
    assert_eq!(w.changed::<Speed>(before).count(), 0);
    w.clear();
    assert!(w.membership_changed::<Position>(before));
    assert!(w.component_changed::<Life>(before));
}

#[test]
fn shared_queries_and_parallel_readers_keep_generation_and_publication_order() {
    let mut w = World::new();
    let dead = w.spawn((Position(1), Life(1)));
    let b = w.spawn((Speed(3), Position(2)));
    w.despawn(dead);
    w.spawn((Position(7), Sleeping));
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    for (name, offset) in [("one", 0), ("two", 3)] {
        schedule.read(name, &[], move |w, commands| {
            let n = w
                .for_each_read::<(
                    Read<Position>,
                    With<Speed>,
                    Without<Sleeping>,
                    Optional<Life>,
                )>(|id, (pos, (), (), life)| {
                    assert_eq!(id, b);
                    assert!(life.is_none());
                    commands.send(Note(pos.0 + offset));
                })
                .unwrap();
            assert_eq!(n, 1);
        });
    }
    let before = w.revision();
    schedule.run(&mut w).unwrap();
    assert_eq!(w.revision(), before);
    assert_eq!(w.current_events::<Note>(), [Note(2), Note(5)]);
}

#[test]
fn worker_unwind_never_detaches_world_storage_or_commits_a_partial_wave() {
    let mut w = World::new();
    let id = w.spawn((Position(2), Speed(3), Life(7)));
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    schedule
        .each::<(Write<Speed>, Read<Position>)>("first", &[], |id, (_, _), out| out.despawn(id));
    schedule.each::<(Read<Position>, Write<Life>)>("second", &[], |_, (_, mut hp), _| {
        hp.0 = 1;
        panic!("failed system")
    });
    let before = w.revision();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| schedule.run(&mut w))).is_err()
    );
    assert_eq!(w.get::<Position>(id), Some(&Position(2)));
    assert_eq!(w.get::<Speed>(id), Some(&Speed(3)));
    assert_eq!(w.get::<Life>(id), Some(&Life(1)));
    assert!(w.component_changed::<Life>(before));
    assert!(!w.component_changed::<Speed>(before));
}

#[test]
fn conditional_systems_keep_pending_changes_and_observe_deferred_writes_next_run() {
    let mut w = World::new();
    let id = w.spawn((Position(1),));
    w.insert_resource(Count(0));
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.system(
        "cache",
        &[],
        System::write(move |world, out| {
            let runs = world.resource_mut::<Count>().unwrap();
            runs.0 += 1;
            if runs.0 == 2 {
                out.insert(id, Position(6));
            }
            if let Some(p) = world.get_mut::<Position>(id) {
                p.0 += 1;
            }
        })
        .run_if_changed::<Position>()
        .run_if(|w| w.query::<Sleeping>().next().is_none()),
    );
    s.run(&mut w).unwrap();
    s.run(&mut w).unwrap();
    assert_eq!(w.resource::<Count>().unwrap().0, 1);
    assert!(w.insert(id, Sleeping).is_ok());
    w.get_mut::<Position>(id).unwrap().0 = 2;
    s.run(&mut w).unwrap();
    assert_eq!(w.resource::<Count>().unwrap().0, 1);
    w.remove::<Sleeping>(id);
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Position>(id), Some(&Position(6)));
    s.run(&mut w).unwrap();
    assert_eq!(w.get::<Position>(id), Some(&Position(7)));
    w.despawn(id);
    s.run(&mut w).unwrap();
    assert_eq!(w.resource::<Count>().unwrap().0, 4);
    w.clear();
    w.insert_resource(Count(0));
    s.run(&mut w).unwrap();
    assert_eq!(w.resource::<Count>().unwrap().0, 1);
}

#[test]
fn stages_sets_and_timing_preserve_command_boundaries() {
    let mut w = World::new();
    let mut s = Schedule::new();
    s.set_profiling(true);
    s.configure_set(SystemSet::new("movement", Stage::Physics).after("prepare"));
    s.configure_set(SystemSet::new("prepare", Stage::Physics));
    s.configure_set(
        SystemSet::new("off", Stage::PostUpdate).run_if(|w| w.resource::<Count>().is_some()),
    );
    s.system(
        "extract",
        &[],
        System::read(|w, c| c.send(Note(w.query::<Position>().next().unwrap().1.0)))
            .in_stage(Stage::Extract),
    );
    s.system(
        "physics",
        &[],
        System::each::<(Write<Position>, Read<Speed>)>(|_, (mut p, v), _| p.0 += v.0)
            .in_set("movement"),
    );
    s.system("skipped", &[], System::read(|_, _| panic!()).in_set("off"));
    s.system(
        "prepare",
        &[],
        System::read(|w, c| {
            let id = w.entities().next().unwrap();
            c.insert(id, Speed(3));
        })
        .in_set("prepare"),
    );
    s.system(
        "input",
        &[],
        System::write(|_, c| c.spawn((Position(2),))).in_stage(Stage::Input),
    );
    s.run(&mut w).unwrap();
    assert_eq!(w.current_events::<Note>(), [Note(5)]);
    assert_eq!(s.dependencies("physics"), Some(["prepare"].as_slice()));
    let p = s.timings();
    assert_eq!(
        p.iter().map(|t| t.name).collect::<Vec<_>>(),
        ["input", "prepare", "physics", "skipped", "extract"]
    );
    assert_eq!(p[1].commands, 1);
    assert_eq!(p[2].rows, Some(1));
    assert_eq!(p[2].stage, Stage::Physics);
    assert!(p[3].skipped);
    s.run_stage(Stage::Extract, &mut w).unwrap();
    assert_eq!(s.timings().len(), 5);
    assert_eq!(w.len(), 1);
    s.set_profiling(false);
    assert!(s.timings().is_empty());
}

#[test]
fn invalid_sets_and_backward_edges_fail_before_input_runs() {
    let mut w = World::new();
    let mut s = Schedule::new();
    s.system(
        "input",
        &[],
        System::write(|w, _| {
            w.spawn(());
        })
        .in_stage(Stage::Input),
    );
    s.configure_set(SystemSet::new("A", Stage::Update).after("B"));
    assert_eq!(
        s.run_stage(Stage::Input, &mut w),
        Err(ScheduleError::MissingSet("B"))
    );
    s.configure_set(SystemSet::new("B", Stage::Update).after("A"));
    assert!(matches!(s.run(&mut w), Err(ScheduleError::SetCycle(_))));
    assert!(w.is_empty());
    let mut s = Schedule::new();
    s.add("late", &[], |_, _| panic!());
    s.system(
        "input",
        &["late"],
        System::read(|_, _| panic!()).in_stage(Stage::Input),
    );
    assert!(matches!(
        s.run(&mut w),
        Err(ScheduleError::BackwardDependency { .. })
    ));
}

#[test]
fn prefabs_support_nested_reparent_and_atomic_cycle_rejection() {
    #[derive(Clone, Component, Debug)]
    struct Label(String);
    let leaf = EntityPrefab::new((Label("child".into()),)).unwrap();
    let prefab = EntityPrefab::new(())
        .unwrap()
        .with_child(leaf.clone().with_child(leaf.clone()))
        .with_child(leaf);
    let mut w = World::new();
    let a = prefab.instantiate(&mut w);
    let b = prefab.instantiate(&mut w);
    let child = w.children(a)[0];
    let grandson = w.children(child)[0];
    w.get_mut::<Label>(child).unwrap().0.clear();
    assert_eq!(w.get::<Label>(w.children(b)[0]).unwrap().0, "child");
    let revision = w.revision();
    assert!(matches!(
        w.set_parents([(a, Some(grandson)), (b, Some(child))]),
        Err(HierarchyError::Cycle(_))
    ));
    assert_eq!(w.revision(), revision);
    assert!(w.parent(b).is_none());
    w.set_parents([(child, Some(grandson)), (grandson, Some(a))])
        .unwrap();
    assert_eq!(w.parent(child), Some(grandson));
    let mut commands = Commands::default();
    commands.despawn_recursive(a);
    commands.apply(&mut w);
    assert_eq!(w.len(), 4);
    let replacement = w.spawn(());
    assert!(w.set_parent(replacement, Some(a)).is_err());
    let survivor = w.children(b)[0];
    w.despawn(b);
    assert_eq!(w.parent(survivor), None);
    assert_eq!(w.despawn_recursive(survivor), 2);
    assert_eq!(w.despawn_recursive(a), 0);
    let other = World::new();
    assert!(other.children(replacement).is_empty());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn tokio_pool_reuses_the_host_and_recovers_after_shutdown() {
    // This test asserts exact concurrency. Other test threads may own the shared budget.
    ComputeBudget::new(std::num::NonZeroUsize::MAX).run(|| {
        use std::sync::{Arc, Mutex};
        let rt = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let host = rt.handle().clone();
        let visits = Arc::new(Mutex::new(vec![]));
        let mut w = World::new();
        let id = w.spawn((Position(1), Speed(1)));
        let mut schedule = Schedule::new();
        schedule.set_execution(Execution::Parallel);
        schedule.set_profiling(true);
        let expected = host.id();
        let caller = std::thread::current().id();
        let (signal, arrived) = std::sync::mpsc::channel();
        let arrived = Mutex::new(arrived);
        let multiple = std::thread::available_parallelism().is_ok_and(|n| n.get() > 1);
        schedule.each::<(Write<Position>,)>("lead", &[], move |_, (mut p,), _| {
            assert_eq!(tokio::runtime::Handle::current().id(), expected);
            if p.0 <= 2 && multiple {
                arrived
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }
            p.0 += 1;
        });
        let log = visits.clone();
        schedule.each::<(Write<Speed>,)>("second", &[], move |_, (mut v,), _| {
            assert_eq!(tokio::runtime::Handle::current().id(), expected);
            log.lock().unwrap().push(std::thread::current().id());
            if v.0 <= 2 {
                signal.send(()).unwrap();
            }
            v.0 += 1;
        });
        rt.block_on(async { schedule.run(&mut w).unwrap() });
        schedule.set_runtime(Some(host.clone()));
        schedule.run(&mut w).unwrap();
        assert!(schedule.timings().iter().all(|s| s.rows == Some(1)));
        // Occupy the only blocking slot. An unstarted sibling must be runnable
        // by the caller, including inside the runtime itself.
        let (mut schedule, mut w) = rt
            .block_on(host.spawn_blocking(move || {
                schedule.run(&mut w).unwrap();
                (schedule, w)
            }))
            .unwrap();
        drop(rt);
        schedule.run(&mut w).unwrap();
        let visits = visits.lock().unwrap();
        assert_eq!(visits.len(), 4);
        if multiple {
            assert_ne!(visits[0], caller);
            assert_eq!(visits[0], visits[1]);
        }
        assert_eq!(visits[3], caller);
        assert_eq!(w.get::<Speed>(id), Some(&Speed(5)));
        assert_eq!(w.get::<Position>(id), Some(&Position(5)));
    });
}

#[test]
fn reader_panic_restores_the_original_world_and_drops_deferred_edits() {
    let mut w = World::new();
    let id = w.spawn((Position(7),));
    w.insert_resource(Count(99));
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.read("first", &[], move |_, out| out.despawn(id));
    s.read("panic", &[], |_, _| panic!("reader failed"));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run(&mut w))).is_err());
    assert_eq!(w.resource::<Count>(), Some(&Count(99)));
    assert_eq!(w.get::<Position>(id), Some(&Position(7)));
}

#[test]
fn tree_snapshots_resolve_later_parents_and_reject_malformed_links_before_decoding() {
    let mut w = World::new();
    let child = w.spawn((Position(1),));
    let parent = w.spawn((Position(2),));
    w.set_parent(child, Some(parent)).unwrap();
    let mut saved = w.snapshot_tree(|id, _| w.get::<Position>(id).unwrap().0);
    let restored = saved
        .restore(|world, id, &x, _| world.insert(id, Position(x)).map(|_| ()))
        .unwrap();
    let ids: Vec<_> = restored.entities().collect();
    assert_eq!(restored.children(ids[1]), [ids[0]]);
    assert_eq!(restored.get::<Position>(ids[0]).unwrap().0, 1);
    assert!(!restored.contains(child));
    saved.rows[1].0 = Some(RowId(0));
    let reject = |_: &mut World,
                  _: Entity,
                  _: &i32,
                  _: &dyn Fn(RowId) -> Option<Entity>|
     -> Result<(), ()> { panic!("decoder ran") };
    assert!(matches!(
        saved.restore(reject),
        Err(RestoreError::Hierarchy(HierarchyError::Cycle(_)))
    ));
    saved.rows[1].0 = Some(RowId(99));
    assert!(matches!(
        saved.restore(reject),
        Err(RestoreError::MissingParent(RowId(99)))
    ));
}

#[test]
fn staged_schedule_rejects_cross_set_cycles_and_runs_each_gate_once() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = calls.clone();
    let mut s = Schedule::new();
    s.configure_set(SystemSet::new("early", Stage::Update).run_if(move |_| {
        gate.fetch_add(1, Ordering::Relaxed);
        true
    }));
    s.configure_set(SystemSet::new("empty", Stage::Update).after("early"));
    s.configure_set(SystemSet::new("last", Stage::Update).after("empty"));
    s.system(
        "third",
        &[],
        System::read(|w, _| assert_eq!(w.len(), 2)).in_set("last"),
    );
    for name in ["first", "second"] {
        s.system(
            name,
            &[],
            System::read(|_, out| out.spawn(())).in_set("early"),
        );
    }
    let mut w = World::new();
    s.run(&mut w).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(s.dependencies("third").unwrap(), ["first", "second"]);
    s.system(
        "bad",
        &["third"],
        System::read(|_, _| panic!()).in_set("early"),
    );
    assert!(matches!(s.validate(), Err(ScheduleError::Cycle(_))));
}

#[test]
fn reflection_obeys_permissions_and_commits_atomically() {
    #[derive(Default, Clone, Component, Reflect)]
    struct Settings {
        #[inspect(min=-10,max=50)]
        speed: i32,
        enabled: bool,
        scale: f32,
        #[inspect(read_only)]
        generation: u64,
        #[ecs(skip)]
        internal: Vec<u8>,
    }
    let mut w = World::new();
    let id = w.spawn((Settings::default(),));
    let mut registry = Registry::default();
    registry.register::<Settings>("settings").unwrap();
    assert_eq!(
        registry.register::<Settings>("again"),
        Err(EditError::DuplicateComponent)
    );
    assert_eq!(registry.properties("settings").unwrap().len(), 4);
    let before = w.revision();
    for (name, value, why) in [
        ("generation", "1", EditError::ReadOnly),
        ("scale", "NaN", EditError::InvalidValue),
        ("speed", "100", EditError::InvalidValue),
        ("internal", "1", EditError::UnknownField),
    ] {
        assert_eq!(
            registry.write(&mut w, id, "settings", name, value),
            Err(why)
        );
    }
    assert_eq!(w.revision(), before);
    registry
        .write(&mut w, id, "settings", "speed", "32")
        .unwrap();
    assert_eq!(
        registry.read(&w, id, "settings", "speed").as_deref(),
        Some("32")
    );
    assert!(w.get::<Settings>(id).unwrap().internal.is_empty());
    let saved = registry.capture(&w, id);
    assert!(!saved["settings"].contains_key("generation"));
    let other = w.spawn(());
    let mut invalid = saved.clone();
    invalid.insert("unknown".into(), Fields::new());
    assert!(registry.apply(&mut w, other, &invalid).is_err());
    assert!(!w.has::<Settings>(other));
    registry.apply(&mut w, other, &saved).unwrap();
    assert_eq!(w.get::<Settings>(other).unwrap().speed, 32);
}

#[test]
fn ordinary_components_work_without_field_reflection() {
    struct Opaque(u32);
    impl Component for Opaque {}
    let mut w = World::new();
    let id = w.spawn((Opaque(4),));
    let mut plan = Schedule::new();
    plan.each::<(Write<Opaque>,)>("advance", &[], |_, (mut value,), _| value.0 += 1);
    plan.run(&mut w).unwrap();
    assert_eq!(w.get::<Opaque>(id).unwrap().0, 5);
    assert!(Registry::default().capture(&w, id).is_empty());
}
#[test]
fn inspector_edits_are_typed_and_leave_the_source_unchanged() {
    #[derive(Clone, Component, Reflect, Default)]
    struct Example {
        #[inspect(label="角度",step=15,min=-15,max=15)]
        angle: i32,
        active: bool,
        note: String,
        #[inspect(read_only)]
        locked: u64,
    }
    let mut registry = Registry::default();
    registry.register::<Example>("example").unwrap();
    let initial = registry.inspect_fields("example", None, None).unwrap();
    assert_eq!(initial.values[0].0.label, "角度");
    assert_eq!(initial.values[0].0.step, 15);
    assert_eq!(initial.values[1].0.kind, FieldKind::Toggle);
    let updated = registry
        .inspect_fields(
            "example",
            Some(&initial.stored),
            Some(FieldEdit::Adjust("angle", 1)),
        )
        .unwrap();
    assert_eq!(updated.stored["angle"], "15");
    assert_eq!(initial.stored["angle"], "0");
    for edit in [
        FieldEdit::Adjust("angle", 1),
        FieldEdit::Adjust("locked", 1),
        FieldEdit::Adjust("note", 1),
        FieldEdit::Adjust("angle", i32::MAX),
    ] {
        assert!(
            registry
                .inspect_fields("example", Some(&updated.stored), Some(edit))
                .is_err()
        );
    }
    let changed = registry
        .inspect_fields(
            "example",
            Some(&updated.stored),
            Some(FieldEdit::Set("note", "text")),
        )
        .unwrap();
    assert_eq!(changed.stored["note"], "text");
    assert!(!changed.stored.contains_key("locked"));
}

#[test]
fn nested_paths_collections_and_versioned_values_round_trip() -> Result<(), EditError> {
    #[derive(Reflect, Clone, Default)]
    struct Point {
        #[inspect(min=-100,max=100,step=5)]
        x: i32,
        y: f64,
    }
    #[derive(Reflect, Clone, Default, Debug, PartialEq)]
    enum Mode {
        #[default]
        #[inspect(name = "idle", label = "等待")]
        Idle,
        #[inspect(name = "patrol", label = "巡逻")]
        Patrol,
    }
    #[derive(Clone, Default, Component, Reflect)]
    struct Patrol {
        #[inspect(name = "origin")]
        home: Point,
        route: Vec<Point>,
        flags: [bool; 2],
        matrix: Vec<[i32; 2]>,
        #[inspect(read_only)]
        internal: Point,
        mode: Mode,
        model: AssetRef,
    }
    let mut registry = Registry::default();
    registry.register_versioned::<Patrol>("patrol", 3)?;
    let current = Fields::from([
        ("$version".into(), "3".into()),
        ("origin.x".into(), "12".into()),
    ]);
    for tag in [None, Some("0"), Some("1"), Some("2"), Some("bad")] {
        let mut stale = current.clone();
        stale.remove("$version");
        if let Some(tag) = tag {
            stale.insert("$version".into(), tag.into());
        }
        assert!(matches!(
            registry.inspect_fields("patrol", Some(&stale), None),
            Err(EditError::InvalidVersion)
        ));
    }
    let mut i = registry.inspect_fields("patrol", Some(&current), None)?;
    assert_eq!(i.stored["$version"], "3");
    assert_eq!(i.stored["origin.x"], "12");
    assert!(!i.stored.contains_key("internal.x"));
    assert!(
        i.iter()
            .any(|(key, p, _)| key == "internal.x" && p.read_only)
    );
    assert_eq!(registry.version("patrol"), Some(3));
    for edit in [
        FieldEdit::Set("route.len", "2"),
        FieldEdit::Set("route[1].x", "95"),
        FieldEdit::Adjust("route[1].x", 1),
        FieldEdit::List("route", ListEdit::Move { from: 1, to: 0 }),
        FieldEdit::List("route", ListEdit::Insert(1)),
        FieldEdit::List("route", ListEdit::Remove(2)),
        FieldEdit::Adjust("flags[1]", 1),
        FieldEdit::Set("matrix.len", "1"),
        FieldEdit::Set("matrix[0][1]", "21"),
        FieldEdit::Adjust("mode", -1),
        FieldEdit::Set("model", "models/tree.glb"),
    ] {
        i = registry.inspect_fields("patrol", Some(&i.stored), Some(edit))?;
    }
    assert_eq!(i.stored["route[0].x"], "100");
    assert_eq!(i.stored["route.len"], "2");
    assert_eq!(i.stored["flags[1]"], "true");
    assert_eq!(i.stored["mode"], "patrol");
    let mut w = World::new();
    let id = w.spawn(());
    let data = ComponentData::from([("patrol".into(), i.stored.clone())]);
    registry.apply(&mut w, id, &data)?;
    assert_eq!(registry.capture(&w, id), data);
    let live = w.get::<Patrol>(id).unwrap();
    assert_eq!(live.mode, Mode::Patrol);
    assert_eq!(live.matrix, [[0, 21]]);
    assert_eq!(live.model.key(), Some("models/tree.glb"));
    let revision = w.revision();
    for (key, bad) in [
        ("route[02].x", "1"),
        ("route.[0].x", "1"),
        ("route[0].x", "101"),
        ("route[0].y", "NaN"),
        ("route[2].x", "8"),
        ("route[0]x", "8"),
        ("route.len", "999999999"),
        ("flags[2]", "true"),
        ("flags.len", "5"),
        ("internal.x", "1"),
        ("mode", "broken"),
        ("mode.value", "idle"),
        ("model", "../escape.obj"),
        ("model", "/unchecked"),
    ] {
        assert!(
            registry.write(&mut w, id, "patrol", key, bad).is_err(),
            "{key}"
        );
    }
    assert_eq!(
        registry.patch(
            &mut w,
            id,
            "patrol",
            &[
                FieldEdit::List("route", ListEdit::Remove(1)),
                FieldEdit::Set("route[1].x", "5")
            ]
        ),
        Err(EditError::IndexOutOfBounds)
    );
    assert_eq!(registry.capture(&w, id), data);
    assert_eq!(w.revision(), revision);
    let mixed = ComponentData::from([("patrol".into(), current), ("plugin".into(), Fields::new())]);
    registry.validate_data(&mixed)?;
    let future = ComponentData::from([(
        "patrol".into(),
        Fields::from([("$version".into(), "4".into())]),
    )]);
    assert_eq!(
        registry.apply(&mut w, id, &future),
        Err(EditError::FutureVersion)
    );
    assert_eq!(registry.capture(&w, id), data);
    assert_eq!(registry.capture_checked(&w, id)?, data);
    w.get_mut::<Patrol>(id).unwrap().home.x = 300;
    assert_eq!(
        registry.capture_checked(&w, id),
        Err(EditError::InvalidValue)
    );
    w.get_mut::<Patrol>(id).unwrap().home.x = 10;
    w.get_mut::<Patrol>(id)
        .unwrap()
        .route
        .resize_with(MAX_LIST_ITEMS + 1, Default::default);
    assert_eq!(
        registry.capture_checked(&w, id),
        Err(EditError::CollectionLimit)
    );
    Ok(())
}

#[test]
fn enum_payloads_options_and_dynamic_dependencies() -> Result<(), EditError> {
    #[derive(Reflect, Clone, Default, Component)]
    enum Effect {
        #[default]
        Idle,
        #[inspect(name = "trail", label = "路径")]
        Trail {
            #[inspect(min=-5,max=5)]
            amount: i32,
            targets: Vec<EntityRef>,
        },
        Pulse(Option<u32>, bool),
    }
    #[derive(Reflect, Component, Default, Clone)]
    struct Agent {
        action: Option<Effect>,
        #[inspect(read_only)]
        locked: Option<i32>,
    }
    let mut r = Registry::default();
    r.register::<Agent>("Agent")?;
    r.register::<Effect>("Effect")?;
    r.require("Agent", "Effect")?;
    assert_eq!(
        r.require("Effect", "Agent"),
        Err(EditError::DependencyCycle)
    );
    assert_eq!(r.search("action"), ["Agent"]);
    let mut w = World::new();
    let id = w.spawn(());
    r.attach(&mut w, id, "Agent")?;
    assert_eq!(
        r.remove(&mut w, id, "Effect"),
        Err(EditError::RequiredComponent)
    );
    r.patch(
        &mut w,
        id,
        "Agent",
        &[
            FieldEdit::Set("action", "true"),
            FieldEdit::Set("action.value", "trail"),
            FieldEdit::Set("action.value.trail.amount", "4"),
            FieldEdit::List("action.value.trail.targets", ListEdit::Insert(0)),
            FieldEdit::Set("action.value.trail.targets[0]", "21"),
        ],
    )?;
    let saved = r.capture_checked(&w, id)?;
    assert_eq!(saved["Agent"]["action.value.trail.targets[0]"], "21");
    assert_eq!(
        r.write(&mut w, id, "Agent", "locked", "true"),
        Err(EditError::ReadOnly)
    );
    let other = w.spawn(());
    r.apply(&mut w, other, &saved)?;
    assert_eq!(r.capture_checked(&w, other)?, saved);
    r.patch(
        &mut w,
        id,
        "Effect",
        &[
            FieldEdit::Set("value", "Pulse"),
            FieldEdit::Set("Pulse.0", "true"),
            FieldEdit::Set("Pulse.0.value", "32"),
        ],
    )?;
    r.write(&mut w, id, "Agent", "action.value", "Idle")?;
    assert!(
        r.write(&mut w, id, "Agent", "action.value.trail.amount", "2")
            .is_err()
    );
    r.write(&mut w, id, "Agent", "action", "false")?;
    let data = r.capture_checked(&w, id)?;
    assert_eq!(
        data["Agent"],
        Fields::from([("action".into(), "false".into())])
    );
    r.apply(&mut w, other, &data)?;
    assert!(matches!(
        w.get::<Effect>(other),
        Some(Effect::Pulse(Some(32), false))
    ));
    assert!(
        r.inspect_live(&w, other, "Agent")?
            .iter()
            .any(|(key, p, _)| key == "locked" && p.read_only)
    );
    Ok(())
}

#[test]
fn reflected_patch_batch_retains_private_state_and_rejects_partial_publication() {
    #[derive(Default, Clone, Component, Reflect)]
    struct Stats {
        #[inspect(min = 0, max = 10)]
        count: i32,
        #[inspect(read_only)]
        total: u32,
        #[ecs(skip)]
        opaque: u32,
    }
    let mut w = World::new();
    let a = w.spawn((Stats {
        count: 1,
        total: 4,
        opaque: 42,
    },));
    let b = w.spawn((Stats::default(),));
    let mut r = Registry::default();
    r.register::<Stats>("Stats").unwrap();
    let before = w.revision();
    for (key, text) in [("count", "11"), ("total", "3"), ("opaque", "0")] {
        assert!(
            r.patch_batch(
                &mut w,
                [
                    (a, "Stats", FieldEdit::Set("count", "6")),
                    (b, "Stats", FieldEdit::Set(key, text))
                ]
            )
            .is_err()
        );
        assert_eq!(w.revision(), before);
        assert_eq!(w.get::<Stats>(a).unwrap().count, 1);
    }
    r.patch_batch(
        &mut w,
        [
            (a, "Stats", FieldEdit::Set("count", "5")),
            (b, "Stats", FieldEdit::Set("count", "7")),
            (a, "Stats", FieldEdit::Adjust("count", 1)),
        ],
    )
    .unwrap();
    let s = w.get::<Stats>(a).unwrap();
    assert_eq!((s.count, s.total, s.opaque), (6, 4, 42));
    assert_eq!(w.get::<Stats>(b).unwrap().count, 7);
}

#[test]
fn reflected_methods_work_on_detached_values_and_events_filter_generations() {
    #[derive(Component, Reflect, Default, Clone)]
    struct Meter {
        #[inspect(max = 10)]
        value: i32,
        #[ecs(skip)]
        hits: u32,
    }
    struct Changed(Entity, i64);
    let mut registry = Registry::default();
    registry.register::<Meter>("Meter").unwrap();
    registry
        .register_method::<Meter, (i64,), i64>("Meter", "bump", &["amount"], |m, (amount,)| {
            m.value += amount as i32;
            m.hits += 1;
            Ok(i64::from(m.value))
        })
        .unwrap();
    registry
        .register_event::<Meter, Changed, (i64,)>("Meter", "changed", &["amount"], |c| {
            Some((c.0, (c.1,)))
        })
        .unwrap();
    assert!(
        registry
            .register_event::<Meter, Changed, ()>("Meter", "bump", &[], |_| None)
            .is_err()
    );
    assert!(
        registry
            .register_event::<Position, Changed, ()>("Meter", "unrelated", &[], |_| None)
            .is_err()
    );
    let mut w = World::new();
    let old = w.spawn((Meter::default(),));
    w.send(Changed(old, 7));
    w.despawn(old);
    let id = w.spawn((Meter { value: 1, hits: 21 },));
    let f = registry.callable("bump").unwrap();
    assert_eq!(f.parameters()[0].ty, ScalarType::Int);
    let mut receiver = f.receiver(&w, id).unwrap();
    assert!(f.invoke(&mut receiver, &[]).is_err());
    assert!(f.invoke(&mut receiver, &[Scalar::Bool(true)]).is_err());
    assert_eq!(
        f.invoke(&mut receiver, &[Scalar::Int(5)]).unwrap(),
        Some(Scalar::Int(6))
    );
    assert!(f.invoke(&mut receiver, &[Scalar::Int(5)]).is_err());
    assert_eq!(receiver.read("value").as_deref(), Some("6"));
    assert_eq!(w.get::<Meter>(id).unwrap().value, 1);
    let mut edits = Commands::default();
    receiver.stage(&mut edits);
    edits.apply(&mut w);
    assert_eq!(w.get::<Meter>(id).unwrap().hits, 22);
    assert_eq!(w.get::<Meter>(id).unwrap().value, 6);
    w.send(Changed(id, 8));
    w.send(Changed(id, 9));
    let event = registry.callable("changed").unwrap();
    let mut seen = vec![];
    event.events(&w, |key, args| seen.push((key, args[0].clone())));
    assert_eq!(seen, [(id, Scalar::Int(8)), (id, Scalar::Int(9))]);
    w.advance_events();
    event.events(&w, |_, _| panic!("must not replay"));
}

#[test]
fn registered_text_inputs_and_results_are_bounded_and_transactional() {
    #[derive(Component, Reflect, Default, Clone)]
    struct Caption {
        text: String,
    }
    let mut r = Registry::default();
    r.register::<Caption>("Caption").unwrap();
    r.register_method::<Caption, (String, bool), String>(
        "Caption",
        "caption",
        &["label", "double"],
        |c, (label, double)| {
            c.text = label;
            Ok(if double {
                c.text.repeat(2)
            } else {
                c.text.clone()
            })
        },
    )
    .unwrap();
    let mut w = World::new();
    let id = w.spawn((Caption::default(),));
    let method = r.callable("caption").unwrap();
    assert_eq!(method.parameters()[0].ty, ScalarType::Text);
    let mut receiver = method.receiver(&w, id).unwrap();
    let args = [Scalar::Text("Take, 2".into()), Scalar::Bool(false)];
    assert_eq!(
        method.invoke(&mut receiver, &args).unwrap(),
        Some(args[0].clone())
    );
    for bad in [
        "x".repeat(Scalar::MAX_TEXT + 1),
        "A\0B".into(),
        "é".repeat(Scalar::MAX_TEXT / 2),
    ] {
        assert!(
            method
                .invoke(&mut receiver, &[Scalar::Text(bad), Scalar::Bool(true)])
                .is_err()
        );
        assert_eq!(receiver.read("text").as_deref(), Some("Take, 2"));
    }
    assert!(w.get::<Caption>(id).unwrap().text.is_empty());
    let mut cmds = Commands::default();
    receiver.stage(&mut cmds);
    cmds.apply(&mut w);
    assert_eq!(w.get::<Caption>(id).unwrap().text, "Take, 2");
}

#[test]
fn read_only_queries_neither_republish_nor_lose_prior_staged_writes() {
    #[derive(Component, Clone, Default, Reflect)]
    struct Gauge {
        count: i32,
    }
    let mut r = Registry::default();
    r.register::<Gauge>("Gauge").unwrap();
    r.register_query::<Gauge, (), i64>("Gauge", "current", &[], |g, ()| Ok(i64::from(g.count)))
        .unwrap();
    let query = r.callable("current").unwrap();
    assert!(query.is_query());
    let mut w = World::new();
    let id = w.spawn((Gauge { count: 3 },));
    let before = w.revision();
    let mut staged = Commands::default();
    let mut receiver = query.receiver(&w, id).unwrap();
    assert_eq!(
        query.invoke(&mut receiver, &[]).unwrap(),
        Some(Scalar::Int(3))
    );
    receiver.stage(&mut staged);
    staged.apply(&mut w);
    assert_eq!(before, w.revision());
    let mut receiver = query.receiver(&w, id).unwrap();
    receiver.write("count", "9").unwrap();
    assert_eq!(
        query.invoke(&mut receiver, &[]).unwrap(),
        Some(Scalar::Int(9))
    );
    assert_eq!(w.get::<Gauge>(id).unwrap().count, 3);
    receiver.stage(&mut staged);
    staged.apply(&mut w);
    assert_eq!(w.get::<Gauge>(id).unwrap().count, 9);
}

#[test]
fn list_limits_are_local_to_the_declared_field() -> Result<(), EditError> {
    #[derive(Default, Reflect)]
    struct Board {
        #[inspect(max_items = 96)]
        rows: Vec<Vec<u32>>,
        #[inspect(max_items = 2)]
        flags: Vec<bool>,
        others: Vec<u32>,
    }
    let mut board = Board::default();
    board.write_field("rows.len", "95")?;
    board.edit_list("rows", ListEdit::Insert(95))?;
    board.write_field("rows[95].len", "1")?;
    board.write_field("rows[95][0]", "7")?;
    board.write_field("flags.len", "2")?;
    for (name, n) in [("rows", 97), ("rows[95]", 65), ("others", 65), ("flags", 3)] {
        assert_eq!(
            board.write_field(&format!("{name}.len"), &n.to_string()),
            Err(EditError::CollectionLimit)
        );
    }
    for name in ["rows", "flags"] {
        assert_eq!(
            board.edit_list(name, ListEdit::Insert(0)),
            Err(EditError::CollectionLimit)
        );
    }
    let record = Inspection::collect(&board);
    let maximum = |key| {
        record
            .iter()
            .find(|(path, _, _)| *path == key)
            .and_then(|(_, p, _)| p.max)
    };
    assert_eq!(maximum("rows.len"), Some("96"));
    assert_eq!(maximum("rows[95].len"), Some("64"));
    assert_eq!(maximum("flags.len"), Some("2"));
    assert_eq!(maximum("rows[95][0]"), None);
    assert_eq!(Board::from_fields(&record.stored)?.rows[95], [7]);
    Ok(())
}

#[test]
fn validation_reports_the_exact_path_without_collecting_inspector_rows() -> Result<(), EditError> {
    #[derive(Clone, Default, Component, Reflect)]
    struct Table {
        rows: Vec<Vec<u16>>,
    }
    let mut reg = Registry::default();
    reg.register_versioned::<Table>("Table", 2)?;
    let mut data = ComponentData::from([
        (
            "Opaque".into(),
            Fields::from([("bad".into(), "ignored".into())]),
        ),
        (
            "Table".into(),
            Fields::from([
                ("$version".into(), "2".into()),
                ("rows.len".into(), "1".into()),
                ("rows[0].len".into(), "1".into()),
                ("rows[0][0]".into(), "do-not-show".into()),
            ]),
        ),
    ]);
    let before = data.clone();
    let err = reg.validate_data_detailed(&data).unwrap_err();
    assert_eq!(err.component, "Table");
    assert_eq!(err.field.as_deref(), Some("rows[0][0]"));
    assert_eq!(err.reason, EditError::InvalidValue);
    assert!(!err.to_string().contains("do-not-show"));
    assert_eq!(reg.validate_data(&data), Err(err.reason));
    assert_eq!(data, before);
    data.get_mut("Table")
        .unwrap()
        .insert("$version".into(), "3".into());
    let err = reg.validate_data_detailed(&data).unwrap_err();
    assert_eq!(err.field.as_deref(), Some("$version"));
    assert_eq!(err.reason, EditError::FutureVersion);
    data.insert(
        "Table".into(),
        Fields::from([("$version".into(), "2".into())]),
    );
    reg.validate_data(&data)?;
    Ok(())
}

#[test]
fn component_validation_does_not_read_back_properties_or_swallow_custom_errors()
-> Result<(), EditError> {
    #[derive(Clone, Default, Component)]
    struct Checked;
    impl Reflect for Checked {
        fn read_field(&self, _: &str) -> Option<String> {
            panic!("validation must not materialize an inspection")
        }
        fn write_field(&mut self, _: &str, _: &str) -> Result<(), EditError> {
            panic!("do not retry custom decoding with individual field writes")
        }
        fn from_fields(fields: &Fields) -> Result<Self, EditError> {
            if fields.contains_key("conflict") {
                Err(EditError::InvalidValue)
            } else {
                Ok(Checked)
            }
        }
    }
    let mut reg = Registry::default();
    reg.register::<Checked>("Custom")?;
    let mut data = ComponentData::from([("Custom".into(), Fields::new())]);
    reg.validate_data(&data)?;
    data.get_mut("Custom")
        .unwrap()
        .insert("conflict".into(), "".into());
    let err = reg.validate_data_detailed(&data).unwrap_err();
    assert_eq!(
        (err.component.as_str(), err.field, err.reason),
        ("Custom", None, EditError::InvalidValue)
    );
    Ok(())
}

#[test]
fn migration_is_explicit_pure_and_scoped_to_older_versions() -> Result<(), EditError> {
    #[derive(Clone, Default, Component, Reflect)]
    struct Health {
        #[inspect(max = 100)]
        hp: u32,
    }
    let mut registry = Registry::default();
    registry.register_migrating::<Health>("Health", 3, |version, fields| {
        if version != 1 {
            return Err(EditError::InvalidVersion);
        }
        assert!(!fields.contains_key("$version"));
        Ok(Fields::from([(
            "hp".to_owned(),
            fields.get("health").ok_or(EditError::UnknownField)?.clone(),
        )]))
    })?;
    let fields = Fields::from([("health".into(), "81".into())]);
    let next = registry.inspect_fields("Health", Some(&fields), None)?;
    assert_eq!(next.stored["hp"], "81");
    assert_eq!(next.stored["$version"], "3");
    assert_eq!(fields.len(), 1);
    assert_eq!(fields["health"], "81");
    let mut w = World::new();
    let id = w.spawn((Health { hp: 8 },));
    for (tag, expected) in [
        ("0", EditError::InvalidVersion),
        ("2", EditError::InvalidVersion),
        ("4", EditError::FutureVersion),
    ] {
        let mut invalid = fields.clone();
        invalid.insert("$version".into(), tag.into());
        assert_eq!(
            registry.apply(
                &mut w,
                id,
                &ComponentData::from([("Health".into(), invalid)])
            ),
            Err(expected)
        );
        assert_eq!(w.get::<Health>(id).unwrap().hp, 8);
    }
    let invalid = Fields::from([("health".into(), "101".into())]);
    assert_eq!(
        registry.apply(
            &mut w,
            id,
            &ComponentData::from([("Health".into(), invalid)])
        ),
        Err(EditError::InvalidValue)
    );
    assert_eq!(w.get::<Health>(id).unwrap().hp, 8);
    registry.apply(
        &mut w,
        id,
        &ComponentData::from([("Health".into(), fields)]),
    )?;
    assert_eq!(w.get::<Health>(id).unwrap().hp, 81);
    Ok(())
}

#[test]
fn sparse_driver_keeps_lead_order_and_tracks_filter_eligibility() {
    let mut w = World::new();
    let ids: Vec<_> = (0..128).map(|n| w.spawn((Position(n),))).collect();
    for n in [91, 3, 60] {
        w.insert(ids[n], Speed(2)).unwrap();
    }
    type Pair = (Write<Position>, With<Speed>, Optional<Named<i32>>);
    let plan = w.query_plan::<Pair>().unwrap();
    assert_eq!((plan.driver, plan.candidates), (1, 3));
    let mut order = Vec::new();
    w.for_each::<Pair>(|_, (mut p, (), _)| {
        order.push(p.0);
        p.0 += 1;
    })
    .unwrap();
    assert_eq!(order, [3, 60, 91]);
    assert_eq!(
        w.query_plan::<(Read<Position>, Without<Speed>)>()
            .unwrap()
            .driver,
        0
    );
    w.despawn(ids[3]);
    let new = w.spawn((Position(3),));
    assert_eq!(
        w.for_each_read::<(Read<Position>, Read<Speed>)>(|id, _| assert_ne!(new, id))
            .unwrap(),
        2
    );
    assert_eq!(
        w.query_plan::<(Read<Position>, Read<Named<i32>>)>()
            .unwrap()
            .candidates,
        0
    );
}

#[test]
fn scheduler_moves_independent_queries_without_reordering_publication() {
    let mut world = World::new();
    let e = world.spawn((Position(1), Speed(2)));
    let mut sched = Schedule::new();
    sched.set_execution(Execution::Parallel);
    sched
        .each::<(Write<Position>,)>("a", &[], |_, (mut p,), c| {
            p.0 += 1;
            c.spawn((Position(7),));
        })
        .each::<(Read<Position>,)>("b", &[], |_, (p,), c| {
            assert_eq!(p.0, 2);
            c.spawn((Position(8),));
        })
        .each::<(Write<Speed>,)>("c", &[], |_, (mut v,), c| {
            v.0 += 1;
            c.spawn((Position(9),));
        })
        .each::<(Write<Position>, Read<Speed>)>("d", &[], |_, (mut p, v), _| p.0 += v.0);
    let plan = sched.batches().unwrap();
    assert_eq!(plan[0].systems, ["a", "c"]);
    assert_eq!(plan[1].systems, ["b"]);
    assert_eq!(plan[2].systems, ["d"]);
    sched.run(&mut world).unwrap();
    assert_eq!(world.get::<Position>(e).unwrap().0, 5);
    assert_eq!(
        world
            .query::<Position>()
            .map(|(_, p)| p.0)
            .collect::<Vec<_>>(),
        [5, 7, 8, 9]
    );
}

#[test]
fn row_chunks_preserve_order_filters_and_write_revisions() {
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        for n in 0..12345 {
            w.spawn((Position(n), Speed(2)));
        }
        let since = w.revision();
        let mut s = Schedule::new();
        s.set_execution(mode);
        s.par_each::<(Write<Position>, Read<Speed>, Without<Named<i32>>)>(
            "move",
            &[],
            |_, (mut p, v, ()), c| {
                if p.0 % 1000 == 0 {
                    c.spawn((Position(p.0),));
                }
                if p.0 % 2 == 0 {
                    p.0 += v.0;
                }
            },
        );
        s.run(&mut w).unwrap();
        assert_eq!(w.changed::<Position>(since).count(), 6173 + 13);
        assert_eq!(
            w.query::<Position>()
                .skip(12345)
                .map(|(_, p)| p.0)
                .collect::<Vec<_>>(),
            (0..=12).map(|i| i * 1000).collect::<Vec<_>>()
        );
    }
}

#[test]
fn parallel_sparse_driver_preserves_boundaries_in_unsorted_storage() {
    let mut world = World::new();
    let ids: Vec<_> = (0..40009).map(|i| world.spawn((Position(i),))).collect();
    for i in (0..ids.len()).step_by(4).rev() {
        world.insert(ids[i], Speed(1)).unwrap();
    }
    // The first and final regions deliberately contain no candidates.
    for &id in &ids[..8] {
        world.remove::<Speed>(id);
    }
    world.remove::<Speed>(*ids.last().unwrap());
    type Moving = (Write<Position>, Read<Speed>);
    assert_eq!(world.query_plan::<Moving>().unwrap().driver, 1);
    let since = world.revision();
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    schedule.par_each::<Moving>("move", &[], |_, (mut p, speed), _| p.0 += speed.0);
    schedule.run(&mut world).unwrap();
    assert_eq!(world.changed::<Position>(since).count(), 10000);
    for (i, &id) in ids.iter().enumerate() {
        let moving = world.get::<Speed>(id).is_some();
        assert_eq!(
            world.get::<Position>(id).unwrap().0,
            i as i32 + i32::from(moving)
        );
    }
}

#[test]
fn row_pool_reuses_workers_and_skips_small_and_nested_work() {
    // This test asserts exact concurrency. Other test threads may own the shared budget.
    ComputeBudget::new(std::num::NonZeroUsize::MAX).run(|| {
        use std::sync::{Arc, Mutex};
        let width = warm_up_row_pool();
        let caller = std::thread::current().id();
        let workers = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let mut w = World::new();
        for n in 0..64 {
            w.spawn((Position(n), Speed(0)));
        }
        let mut schedule = Schedule::new();
        schedule.set_execution(Execution::Parallel);
        schedule.set_profiling(true);
        let seen = workers.clone();
        schedule.par_each_with::<(Write<Position>,)>(
            "work",
            &[],
            BatchingStrategy::default()
                .min_batch_size(4)
                .batches_per_thread(2),
            move |_, (mut p,), _| {
                let thread = std::thread::current();
                if thread.id() != caller {
                    assert!(thread.name().is_some_and(|n| n.starts_with("xrack-rows-")));
                    seen.lock().unwrap().insert(thread.id());
                }
                p.0 += 1;
            },
        );
        for _ in 0..16 {
            schedule.run(&mut w).unwrap();
        }
        let n = workers.lock().unwrap().len();
        assert!(n < width);
        if width > 1 {
            assert!(n > 0);
            assert!(schedule.timings()[0].row_batches > 1);
        }
        // Disjoint systems run side by side. Do not launch another level of row tasks.
        schedule.par_each_with::<(Write<Speed>,)>(
            "other",
            &[],
            BatchingStrategy::default().min_batch_size(1),
            |_, (mut s,), _| s.0 += 1,
        );
        schedule.run(&mut w).unwrap();
        assert!(schedule.timings().iter().all(|t| t.row_batches == 1));
        let mut small = Schedule::new();
        small.set_execution(Execution::Parallel);
        small.set_profiling(true);
        small.par_each::<(Write<Speed>,)>("small", &[], move |_, _, _| {
            assert_eq!(std::thread::current().id(), caller)
        });
        small.run(&mut w).unwrap();
        assert_eq!(small.timings()[0].row_batches, 1);
    });
}

#[test]
fn failed_row_jobs_preserve_writes_discard_commands_and_allow_retry() {
    let mut world = World::new();
    let ids: Vec<_> = (0..80).map(|n| world.spawn((Position(n),))).collect();
    let first = ids[0];
    let since = world.revision();
    let mut schedule = Schedule::new();
    schedule.set_execution(Execution::Parallel);
    schedule.par_each_with::<(Write<Position>,)>(
        "interrupt",
        &[],
        BatchingStrategy::default().min_batch_size(10),
        move |id, (mut p,), commands| {
            commands.spawn((Speed(1),));
            p.0 += 1;
            if id == first && p.0 == 1 {
                panic!("test worker failure");
            }
        },
    );
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| schedule.run(&mut world)));
    assert!(error.is_err());
    assert!(world.changed::<Position>(since).any(|(id, _)| id == first));
    assert_eq!(world.query::<Speed>().count(), 0);
    schedule.run(&mut world).unwrap();
    assert_eq!(world.query::<Speed>().count(), 80);
}

#[test]
fn change_terms_match_new_rows_replacements_and_sparse_intersections() {
    let mut w = World::new();
    let ids: Vec<_> = (0..100).map(|n| w.spawn((Position(n),))).collect();
    for i in [80, 55, 2] {
        w.insert(ids[i], Speed(1)).unwrap();
    }
    let since = w.revision();
    w.insert(ids[80], Speed(2)).unwrap();
    w.remove::<Speed>(ids[2]);
    w.insert(ids[2], Speed(3)).unwrap();
    w.get_mut::<Position>(ids[55]).unwrap().0 += 1;
    w.get_mut::<Position>(ids[2]).unwrap().0 += 1;
    let mut seen = Vec::new();
    w.for_each_read_since::<(Read<Position>, Changed<Speed>)>(since, |id, _| seen.push(id))
        .unwrap();
    assert_eq!(seen, [ids[2], ids[80]]);
    assert_eq!(
        w.for_each_read_since::<(Added<Speed>,)>(since, |id, _| assert_eq!(id, ids[2]))
            .unwrap(),
        1
    );
    assert_eq!(
        w.for_each_read_since::<(Changed<Position>, Changed<Speed>)>(since, |id, _| assert_eq!(
            id,
            ids[2]
        ))
        .unwrap(),
        1
    );
    let unchanged = w.revision();
    assert_eq!(
        w.for_each_since::<(Write<Position>, Changed<Speed>)>(unchanged, |_, _| unreachable!())
            .unwrap(),
        0
    );
    assert!(!w.component_changed::<Position>(unchanged));
    assert!(w.query_plan::<(Write<Speed>, Changed<Speed>)>().is_err());
    let other = World::new();
    assert_eq!(
        w.for_each_read_since::<(Added<Speed>,)>(other.revision(), |_, _| {})
            .unwrap(),
        3
    );
}

#[test]
fn observers_keep_independent_cursors_in_system_and_row_batches() {
    for mode in [Execution::Serial, Execution::Parallel] {
        let mut w = World::new();
        let ids: Vec<_> = (0..128)
            .map(|_| w.spawn((Position(0), Speed(1), Life(0))))
            .collect();
        let mut plan = Schedule::new();
        plan.set_execution(mode);
        plan.set_profiling(true);
        plan.par_each_with::<(Write<Position>, Changed<Speed>)>(
            "one",
            &[],
            BatchingStrategy::default().min_batch_size(4),
            |_, (mut p, s), _| p.0 += s.0,
        );
        plan.each::<(Write<Life>, Changed<Speed>)>("two", &[], |_, (mut l, s), _| l.0 += s.0);
        plan.run(&mut w).unwrap();
        plan.run(&mut w).unwrap();
        assert!(plan.timings().iter().all(|t| t.rows == Some(0)));
        w.get_mut::<Speed>(ids[8]).unwrap().0 = 2;
        plan.run(&mut w).unwrap();
        assert!(plan.timings().iter().all(|t| t.rows == Some(1)));
        assert_eq!(w.get::<Life>(ids[8]).unwrap().0, 3);
        assert_eq!(w.get::<Position>(ids[8]).unwrap().0, 3);
        let mut next = w.recycle();
        next.spawn((Position(0), Speed(1), Life(0)));
        plan.run(&mut next).unwrap();
        assert!(plan.timings().iter().all(|t| t.rows == Some(1)));
    }
}

#[test]
fn skipped_change_queries_keep_their_cursor_until_a_successful_dispatch() {
    let mut world = World::new();
    let id = world.spawn((Position(0), Speed(1)));
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.system(
        "observer",
        &[],
        System::par_each::<(Write<Position>, Changed<Speed>)>(|_, (mut p, s), _| p.0 += s.0)
            .run_if(|w| w.resource::<Count>().is_none()),
    );
    plan.run(&mut world).unwrap();
    world.insert_resource(Count(0));
    world.get_mut::<Speed>(id).unwrap().0 = 7;
    plan.run(&mut world).unwrap();
    world.remove_resource::<Count>();
    plan.run(&mut world).unwrap();
    plan.run(&mut world).unwrap();
    assert_eq!(world.get::<Position>(id).unwrap().0, 8);
}

#[test]
fn resource_conditions_do_not_invalidate_component_queries() {
    #[derive(Resource)]
    struct Other;
    let mut world = World::new();
    let mut s = Schedule::new();
    s.set_profiling(true);
    s.system(
        "counter",
        &[],
        System::read(|_, _| {}).run_if_resource_changed::<Count>(),
    );
    let mut check = |world: &mut World, ran: bool| {
        s.run(world).unwrap();
        assert_eq!(!s.timings()[0].skipped, ran);
    };
    let cursor = world.revision();
    check(&mut world, true);
    let r = world.resource_revision();
    assert!(world.resource_mut::<Count>().is_none());
    world.insert_resource(Other);
    assert!(!world.resource_changed::<Count>(r));
    check(&mut world, false);
    assert!(world.set_resource_if_neq(Count(1)));
    check(&mut world, true);
    assert!(!world.set_resource_if_neq(Count(1)));
    check(&mut world, false);
    world.resource_mut::<Count>().unwrap().0 += 1;
    check(&mut world, true);
    world.remove_resource::<Count>();
    check(&mut world, true);
    check(&mut world, false);
    assert_eq!(cursor, world.revision());
    check(&mut world.recycle(), true);
}

#[test]
fn parallel_dirty_rows_split_by_match_count_and_keep_lead_order() {
    // This test asserts exact concurrency. Other test threads may own the shared budget.
    ComputeBudget::new(std::num::NonZeroUsize::MAX).run(|| {
        let mut world = World::new();
        let ids: Vec<_> = (0..1024).map(|i| world.spawn((Position(i),))).collect();
        for &id in ids.iter().rev() {
            world.insert(id, Speed(0)).unwrap();
        }
        let mut plan = Schedule::new();
        plan.set_execution(Execution::Parallel);
        plan.set_profiling(true);
        plan.par_each_with::<(Write<Position>, Changed<Speed>)>(
            "changed",
            &[],
            BatchingStrategy::default()
                .min_batch_size(4)
                .batches_per_thread(2),
            |_, (mut p, s), c| {
                if s.0 != 0 {
                    c.spawn((Life(p.0),));
                }
                p.0 += s.0;
            },
        );
        plan.run(&mut world).unwrap();
        for &id in ids.iter().take(64) {
            world.get_mut::<Speed>(id).unwrap().0 = 1;
        }
        let since = world.revision();
        plan.run(&mut world).unwrap();
        assert_eq!(world.changed::<Position>(since).count(), 64);
        assert!(world.query::<Life>().map(|(_, l)| l.0).eq(0..64));
        let width = warm_up_row_pool();
        assert_eq!(
            plan.timings()[0].row_batches,
            if width == 1 { 1 } else { width * 2 }
        );
        plan.run(&mut world).unwrap();
        assert_eq!(plan.timings()[0].row_batches, 0);
        // Every input changed. Reuse the packed join even with reversed input storage.
        for &id in ids.iter() {
            world.get_mut::<Speed>(id).unwrap().0 = 0;
        }
        plan.run(&mut world).unwrap();
        assert_eq!(plan.timings()[0].rows, Some(ids.len()));
    });
}

#[test]
fn packed_groups_preserve_entities_stamps_and_sparse_fallback() {
    use std::any::TypeId;
    let mut world = World::new();
    let ids: Vec<_> = (0..600).map(|i| world.spawn((Position(i),))).collect();
    for i in (0..ids.len()).rev() {
        if i % 3 != 1 {
            world.insert(ids[i], Speed(i as i32)).unwrap();
        }
        if i % 5 == 0 {
            world.insert(ids[i], Life(4)).unwrap();
        }
    }
    let since = world.revision();
    world.get_mut::<Speed>(ids[15]).unwrap().0 = 42;
    let order: Vec<_> = world.entities().collect();
    let life: Vec<_> = world.query::<Life>().map(|(id, _)| id).collect();
    let stats = world.pack_archetypes(&[TypeId::of::<Life>()]);
    assert_eq!(stats.archetypes, 2);
    assert_eq!(stats.sparse_columns, 1);
    assert_eq!(order, world.entities().collect::<Vec<_>>());
    assert!(world.query::<Life>().map(|(id, _)| id).eq(life));
    assert!(world.dense_pairs::<Position, Life>().is_none());
    assert_eq!(
        world
            .dense_pairs::<Position, Speed>()
            .unwrap()
            .map(|(ids, _, _)| ids.len())
            .sum::<usize>(),
        400
    );
    assert_eq!(
        world
            .changed::<Speed>(since)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        [ids[15]]
    );
    assert_eq!(world.added::<Speed>(since).count(), 0);
    for (id, p, v) in world.join::<Position, Speed>() {
        assert_eq!(world.get::<Speed>(id), Some(v));
        assert_eq!(ids[p.0 as usize], id);
    }
    world.remove::<Life>(ids[0]);
    assert!(world.dense_pairs::<Position, Speed>().is_some());
    world.remove::<Speed>(ids[0]);
    assert!(world.dense_pairs::<Position, Speed>().is_none());
    assert_eq!(world.join::<Position, Speed>().count(), 399);
    world.pack_archetypes(&[]);
    assert_eq!(world.join::<Position, Speed>().count(), 399);
}

#[test]
fn two_writes_cover_multiple_archetypes_and_sparse_permutations() {
    let mut world = World::new();
    let ids: Vec<_> = (0..300).map(|i| world.spawn((Position(i),))).collect();
    for i in (0..300).rev() {
        if i % 3 != 0 {
            world.insert(ids[i], Speed(0)).unwrap();
        }
        if i % 5 == 0 {
            world.insert(ids[i], Life(1)).unwrap();
        }
    }
    let budget = ComputeBudget::new(std::num::NonZeroUsize::MAX);
    let mut plan = Schedule::new();
    plan.set_profiling(true);
    plan.set_execution(Execution::Parallel);
    plan.par_each_with::<(Write<Position>, Write<Speed>, Optional<Life>)>(
        "pair",
        &[],
        BatchingStrategy::default().min_batch_size(8),
        |_, (mut p, mut s, life), _| {
            p.0 += 1;
            if life.is_some() {
                s.0 += 1;
            }
        },
    );
    // Exercise the manual sparse fallback as well as an explicit pack.
    world.set_auto_packing(false);
    for dense in [false, true] {
        if dense {
            world.pack_archetypes(&[]);
        }
        let rev = world.revision();
        budget.run(|| plan.run(&mut world)).unwrap();
        assert_eq!(world.changed::<Position>(rev).count(), 200);
        assert_eq!(world.changed::<Speed>(rev).count(), 40);
        assert_eq!(plan.timings()[0].rows, Some(200));
        if dense && budget.participants() > 1 {
            assert!(plan.timings()[0].row_batches > 2);
        } else {
            assert_eq!(plan.timings()[0].row_batches, 1);
        }
    }
    for (i, &id) in ids.iter().enumerate() {
        assert_eq!(
            world.get::<Position>(id).unwrap().0,
            i as i32 + if i % 3 == 0 { 0 } else { 2 }
        );
        if let Some(s) = world.get::<Speed>(id) {
            assert_eq!(s.0, if i % 5 == 0 { 2 } else { 0 });
        }
    }
}

#[test]
fn change_pages_keep_swap_writes_and_report_lost_removals() {
    let mut world = World::new();
    let ids: Vec<_> = (0..520)
        .map(|i| world.spawn((Position(i), Speed(0))))
        .collect();
    let since = world.revision();
    world.get_pair_mut::<Position, Speed>(ids[519]).unwrap().0.0 = 55;
    world.get_two_mut::<Position>(ids[130], ids[70]).unwrap();
    world.remove::<Position>(ids[0]);
    assert_eq!(
        world
            .changed::<Position>(since)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        [ids[519], ids[70], ids[130]]
    );
    assert_eq!(
        world
            .removed_since::<Position>(since)
            .unwrap()
            .collect::<Vec<_>>(),
        [ids[0]]
    );
    for &id in &ids[1..300] {
        world.despawn(id);
    }
    assert!(world.removed_since::<Position>(since).is_none());
    let now = world.revision();
    assert_eq!(world.removed_since::<Position>(now).unwrap().count(), 0);
    assert!(world.recycle().removed_since::<Position>(now).is_none());
}

#[test]
fn indexed_edits_following_bulk_jobs_do_not_hide_prior_writes() {
    let mut w = World::new();
    let ids: Vec<_> = (0..1024)
        .map(|i| w.spawn((Position(i), Speed(1))))
        .collect();
    let rev = w.revision();
    w.for_each::<(Write<Position>,)>(|id, (mut p,)| {
        if id == ids[127] {
            p.0 = 100;
        }
    })
    .unwrap();
    w.get_mut::<Position>(ids[900]).unwrap().0 = 1;
    assert!(
        w.changed::<Position>(rev)
            .map(|(id, _)| id)
            .eq([ids[127], ids[900]])
    );
    let rev = w.revision();
    w.get_mut::<Speed>(ids[4]).unwrap().0 = 5;
    w.for_each_since::<(Write<Position>, Changed<Speed>)>(rev, |_, (mut p, s)| p.0 += s.0)
        .unwrap();
    assert!(w.changed::<Position>(rev).map(|(id, _)| id).eq([ids[4]]));
}

#[test]
fn slot_fast_path_rechecks_identity_through_swaps_and_repacking() {
    let mut w = World::new();
    let a = w.spawn((Position(1),));
    let b = w.spawn((Position(2),));
    let c = w.spawn((Position(3),));
    assert!(w.despawn(c));
    let reused = w.spawn((Position(4),));
    assert_eq!(c.slot, reused.slot);
    assert!(w.get::<Position>(c).is_none());
    assert_eq!(w.get::<Position>(reused), Some(&Position(4)));
    assert!(w.despawn(a));
    assert_eq!(w.get::<Position>(reused), Some(&Position(4)));
    let d = w.spawn((Position(5), Speed(2)));
    w.pack_archetypes(&[]);
    assert_eq!(w.get::<Position>(d), Some(&Position(5)));
    assert_eq!(w.get::<Position>(b), Some(&Position(2)));
    assert!(w.get::<Position>(a).is_none());
}

#[test]
fn automatic_migration_coalesces_commands_and_reused_slots() {
    let mut world = World::new();
    let ids: Vec<_> = (0..160).map(|i| world.spawn((Position(i),))).collect();
    for &id in ids.iter().rev() {
        world.insert(id, Speed(1)).unwrap();
    }
    let victim = ids[11];
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.par_each_with::<(Write<Position>, Write<Speed>)>(
        "motion",
        &[],
        BatchingStrategy::default().min_batch_size(8),
        move |id, (mut p, mut v), out| {
            p.0 += v.0;
            v.0 += 1;
            if id == victim {
                out.remove::<Speed>(id);
            }
        },
    );
    plan.run(&mut world).unwrap();
    assert!(world.storage_usage().archetype_index_bytes > 0);
    assert_eq!(
        world
            .dense_pairs::<Position, Speed>()
            .unwrap()
            .map(|(ids, _, _)| ids.len())
            .sum::<usize>(),
        159
    );
    world.insert(victim, Speed(2)).unwrap();
    world.insert(victim, Speed(3)).unwrap();
    assert_eq!(world.flush_archetypes().entities, 1);
    world.remove::<Speed>(victim);
    world.insert(victim, Speed(4)).unwrap();
    assert_eq!(world.flush_archetypes().entities, 0);
    assert_eq!(world.join::<Position, Speed>().count(), 160);
    world.despawn(victim);
    let replacement = world.spawn((Speed(1), Position(0)));
    assert_eq!(replacement.slot, victim.slot);
    plan.run(&mut world).unwrap();
    assert_eq!(world.get::<Position>(replacement).unwrap().0, 1);
    assert!(world.get::<Position>(victim).is_none());
    for (id, x, y) in world.join::<Position, Speed>() {
        assert_eq!(
            (Some(x), Some(y)),
            (world.get::<Position>(id), world.get::<Speed>(id))
        );
    }
    world.insert(replacement, Life(4)).unwrap();
    assert_eq!(world.flush_archetypes().columns, 0);
    assert!(world.dense_pairs::<Position, Life>().is_none());
}

#[test]
fn migrations_match_sparse_reference_across_structural_churn() {
    let mut w = World::new();
    let mut ids: Vec<_> = (0..137).map(|i| w.spawn((Position(i),))).collect();
    w.pack_archetypes(&[]);
    for round in 0..80 {
        for j in 0..19 {
            let n = (round * 23 + j * 7) % ids.len();
            let id = ids[n];
            match (round + j) % 6 {
                0 => {
                    w.despawn(id);
                    ids[n] = w.spawn((Position(n as i32),));
                }
                1 => {
                    w.remove::<Speed>(id);
                }
                2 => {
                    w.insert(id, Life(1)).unwrap();
                }
                3 => {
                    w.remove::<Life>(id);
                }
                _ => {
                    w.insert(id, Speed(n as i32)).unwrap();
                }
            }
        }
        let rev = w.revision();
        w.flush_archetypes();
        assert_eq!(w.revision(), rev);
        let mut matches = 0;
        for (id, p, s) in w.join::<Position, Speed>() {
            assert_eq!(p.0, s.0);
            assert_eq!(ids[p.0 as usize], id);
            matches += 1;
        }
        assert_eq!(
            matches,
            ids.iter()
                .filter(|&&id| w.get::<Speed>(id).is_some())
                .count()
        );
    }
}

#[derive(Component)]
struct Lane<const N: usize>(i32);

#[test]
fn eight_writers_preserve_command_order_and_per_column_stamps() {
    type All = (
        Write<Lane<1>>,
        Write<Lane<2>>,
        Write<Lane<3>>,
        Write<Lane<4>>,
        Write<Lane<5>>,
        Write<Lane<6>>,
        Write<Lane<7>>,
        Write<Lane<8>>,
    );
    let mut world = World::new();
    for n in 0..263 {
        world.spawn((
            Lane::<1>(n),
            Lane::<2>(0),
            Lane::<3>(0),
            Lane::<4>(0),
            Lane::<5>(0),
            Lane::<6>(0),
            Lane::<7>(0),
            Lane::<8>(0),
        ));
    }
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    s.set_profiling(true);
    s.par_each_with::<All>(
        "eight",
        &[],
        BatchingStrategy::default().min_batch_size(4),
        |_, (a, mut b, mut c, mut d, mut e, mut f, mut g, mut h), out| {
            b.0 = a.0 + 1;
            c.0 = b.0 + 1;
            d.0 = c.0 + 1;
            e.0 = d.0 + 1;
            f.0 = e.0 + 1;
            g.0 = f.0 + 1;
            h.0 = g.0 + 1;
            out.spawn((Position(h.0),));
        },
    );
    let rev = world.revision();
    let budget = ComputeBudget::new(std::num::NonZeroUsize::MAX);
    budget.run(|| s.run(&mut world)).unwrap();
    assert!(world.query::<Position>().map(|(_, p)| p.0).eq(7..270));
    assert_eq!(world.changed::<Lane<1>>(rev).count(), 0);
    assert_eq!(world.changed::<Lane<8>>(rev).count(), 263);
    if budget.participants() > 1 {
        assert!(s.timings()[0].row_batches > 1);
    }
}

#[test]
fn three_writes_with_shared_terms_recover_after_panic() {
    let mut w = World::new();
    for n in 0..149 {
        w.spawn((Position(n), Speed(1), Life(0), Lane::<1>(2)));
    }
    let mut s = Schedule::new();
    s.set_execution(Execution::Parallel);
    let rev = w.revision();
    s.par_each_with::<(Write<Position>, Write<Speed>, Write<Life>, Read<Lane<1>>)>(
        "recover",
        &[],
        BatchingStrategy::default().min_batch_size(3),
        |_, (mut p, mut speed, mut life, coef), out| {
            p.0 += 1;
            speed.0 += coef.0;
            life.0 += speed.0;
            out.spawn((Lane::<2>(1),));
            if p.0 == 1 {
                panic!("injected error");
            }
        },
    );
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run(&mut w))).is_err());
    assert_eq!(w.query::<Lane<2>>().count(), 0);
    assert!(w.changed::<Position>(rev).count() > 0);
    assert!(w.changed::<Life>(rev).count() > 0);
    assert!(w.changed::<Speed>(rev).count() > 0);
    s.run(&mut w).unwrap();
    assert_eq!(w.query::<Lane<2>>().count(), 149);
}

#[test]
fn isolated_migration_skips_the_unchanged_prefix() {
    let mut w = World::new();
    let ids: Vec<_> = (0..10000)
        .map(|v| w.spawn((Position(v), Speed(v), Life(v))))
        .collect();
    w.pack_archetypes(&[]);
    let cursor = w.revision();
    w.remove::<Life>(ids[37]);
    let report = w.flush_archetypes();
    assert_eq!(report.entities, 1);
    assert!(report.inspected_rows <= 6, "{report:?}");
    assert_eq!(w.changed::<Speed>(cursor).count(), 0);
    assert_eq!(w.join::<Position, Life>().count(), 9999);
    w.insert(ids[37], Life(37)).unwrap();
    let report = w.flush_archetypes();
    assert!(report.inspected_rows <= 6, "{report:?}");
    assert_eq!(w.join::<Position, Life>().count(), 10000);
}

#[test]
fn migration_fuzz_matches_generation_checked_lookups_and_never_duplicates() {
    let mut w = World::new();
    let mut ids: Vec<_> = (0..211).map(|i| w.spawn((Position(i), Speed(i)))).collect();
    w.pack_archetypes(&[]);
    let mut seed = 137u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize
    };
    for _ in 0..360 {
        for _ in 0..(1 + next() % 40) {
            let i = next() % ids.len();
            let id = ids[i];
            let n = i as i32;
            match next() % 9 {
                0 => {
                    w.despawn(id);
                    ids[i] = w.spawn((Position(n),));
                }
                1 => {
                    w.remove::<Position>(id);
                }
                2 => {
                    w.insert(id, Position(n)).unwrap();
                }
                3 => {
                    w.remove::<Speed>(id);
                }
                4 => {
                    w.insert(id, Speed(n)).unwrap();
                }
                5 => {
                    w.remove::<Life>(id);
                }
                6 => {
                    w.insert(id, Life(n)).unwrap();
                }
                7 => {
                    w.remove::<Position>(id);
                    w.insert(id, Position(n)).unwrap();
                }
                _ => {
                    w.remove::<Speed>(id);
                    w.insert(id, Speed(n)).unwrap();
                }
            }
        }
        w.flush_archetypes();
        for &id in &ids {
            for value in [
                w.get::<Position>(id).map(|v| v.0),
                w.get::<Speed>(id).map(|v| v.0),
                w.get::<Life>(id).map(|v| v.0),
            ]
            .into_iter()
            .flatten()
            {
                assert_eq!(ids[value as usize], id);
            }
        }
        let observed = w
            .join::<Position, Speed>()
            .map(|(id, x, y)| {
                assert_eq!(x.0, y.0);
                id
            })
            .collect::<Vec<_>>();
        let expected = w
            .query::<Position>()
            .filter(|(id, _)| w.get::<Speed>(*id).is_some())
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        assert_eq!(observed, expected);
    }
}
