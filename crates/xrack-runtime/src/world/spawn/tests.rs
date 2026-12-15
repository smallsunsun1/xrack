use super::*;

fn pose(x: f64) -> GameSpawnPose {
    GameSpawnPose {
        center: Point2D::new(Length(x), Length(0.)),
        position: Point3D::new(x, 0., 0.),
        ..Default::default()
    }
}
fn entity(kind: &str, lifetime: i64) -> GameSpawnRequest {
    GameSpawnRequest {
        kind: kind.into(),
        lifetime,
        ..Default::default()
    }
}

#[test]
fn failed_batches_never_consume_a_ticket_and_retirements_leave_ordered_deltas() {
    let mut pool = GameSpawnPool::new();
    assert!(pool.reserve(4));
    assert!(!pool.reserve(2049));
    assert!(
        pool.spawn_batch(&[entity("pear", 0), entity("", 0)])
            .is_empty()
    );
    let handles = pool.spawn_batch(&[entity("a", 0), entity("b", 1), entity("c", 0)]);
    assert_eq!(handles[0].ticket, 1);
    assert!(pool.queue_release(handles[2]));
    assert!(pool.queue_release(handles[0]));
    let retired = pool.apply(PoolRequest {
        op: PoolOp::Flush,
        ..Default::default()
    });
    assert_eq!(retired.removed, [2, 0]);
    assert_eq!(
        retired.retired.iter().map(|s| s.slot).collect::<Vec<_>>(),
        [0, 2]
    );
    assert_eq!(pool.instances(), &handles[1..2]);
    let next = pool.spawn(entity("d", 0)).unwrap();
    assert_eq!(next.slot, 2);
    assert!(!pool.release(handles[2]));
    assert_eq!(pool.advance(1), [handles[1]]);
    assert!(pool.get(next).is_some());
    pool.advance(i64::MAX);
    assert!(pool.spawn(entity("bad", 1)).is_none());
    assert_eq!(pool.tick(), i64::MAX);
}

#[test]
fn subtree_edits_are_atomic_and_keep_world_reparent_is_exact() {
    let mut pool = GameSpawnPool::new();
    pool.reserve(4);
    let h = pool.spawn_batch(&vec![entity("node", 0); 4]);
    assert!(pool.attach(h[1], h[0], pose(0.1)));
    assert!(pool.attach(h[2], h[1], pose(1.0e308)));
    assert!(pool.move_to(h[3], pose(0.9)));
    let before = pool.snapshot();
    assert!(!pool.move_roots(&[h[3], h[0]], &[pose(3.), pose(1.0e308)]));
    assert!(!pool.move_roots(&[h[0], h[0]], &[pose(4.), pose(5.)]));
    assert!(!pool.reparent(h[0], h[2]));
    assert_eq!(pool.snapshot(), before);
    let child = pool.get(h[1]).unwrap().clone();
    assert!(pool.reparent(h[1], h[3]));
    assert_eq!(pool.get(h[1]), Some(&child));
    assert!(pool.release(h[3]));
    assert_eq!(pool.parent_of(h[1]), None);
    assert_eq!(pool.local_pose(h[1]), Some(child.pose()));
    assert_eq!(pool.queue_subtree(h[1]), 2);
    assert_eq!(pool.flush_releases(), 2);
    assert_eq!(pool.instances(), &h[..1]);
}

#[test]
fn deepest_legal_chain_restores_forward_references_without_recursion() {
    let n = GameSpawnPool::MAX_CAPACITY;
    let mut snapshot = GameSpawnSnapshot {
        rows: vec![
            GameSpawnSnapshotRow {
                kind: "link".into(),
                pose: pose(1.),
                ..Default::default()
            };
            n
        ],
        parents: (1..n as i64).chain([-1]).collect(),
        queued: vec![0],
        ..Default::default()
    };
    let mut pool = GameSpawnPool::new();
    assert!(pool.restore(&snapshot));
    let first = pool.handle_at(0).unwrap();
    assert_eq!(pool.get(first).unwrap().position.x, n as f64);
    assert!(pool.is_queued(first));
    snapshot.parents[n - 1] = 0;
    assert!(!pool.restore(&snapshot));
    assert!(pool.is_queued(first));
    assert_eq!(pool.queue_subtree(pool.handle_at(n - 1).unwrap()), n - 1);
    assert_eq!(pool.flush_releases(), n);
    assert_eq!(pool.link_count(), 0);
}

#[test]
fn motion_archives_validate_slot_names_and_strip_solver_ids() {
    let mut pool = GameSpawnPool::new();
    pool.reserve(3);
    let a = pool.spawn(entity("a", 4)).unwrap();
    let b = pool.spawn(entity("b", 0)).unwrap();
    let mut save = GameSpawnSave {
        valid: true,
        selected_slot: a.slot,
        pool: pool.snapshot(),
        worlds: vec![GameSpawnMotionSection {
            id: "map".into(),
            bodies: vec![GameSpawnBodyMotion {
                slot: b.slot,
                kind: "b".into(),
                motion: RigidBodyMotion3D {
                    body: 1234,
                    velocity: Vector3D::new(1., 2., 3.),
                    ..Default::default()
                },
            }],
        }],
    };
    assert_eq!(save.encode("yard")[4], "spawn-pool-1");
    pool.queue_release(b);
    save.pool = pool.snapshot();
    assert_eq!(save.encode("yard")[4], "spawn-pool-2");
    pool.attach(a, b, pose(0.5));
    save.pool = pool.snapshot();
    let tokens = save.encode("yard");
    assert_eq!(tokens[4], "spawn-pool-3");
    let decoded = GameSpawnSave::decode("yard", &tokens).unwrap();
    assert_eq!(decoded.world("map").unwrap().bodies[0].motion.body, 0);
    assert_eq!(decoded.encode("yard"), tokens);
    assert!(pool.restore(&decoded.pool));
    assert!(pool.get(a).is_none());
    assert!(pool.is_queued(pool.handle_at(1).unwrap()));
    assert!(GameSpawnSave::decode("elsewhere", &tokens).is_none());
    for i in 0..tokens.len() {
        assert!(GameSpawnSave::decode("yard", &tokens[..i]).is_none());
    }
    let mut bad = tokens.clone();
    bad[8] = usize::MAX.to_string();
    assert!(GameSpawnSave::decode("yard", &bad).is_none());
    save.worlds[0].bodies[0].kind = "wrong".into();
    assert!(save.encode("yard").is_empty());
}

#[test]
fn body_and_sensor_ownership_survive_a_rejected_migration() {
    let mut pool = GameSpawnPool::new();
    pool.reserve(1);
    let h = pool.spawn(entity("ball", 0)).unwrap();
    let world = PhysicsWorld3D::new(Vector3D::default(), 1. / 60.);
    let mut binding = GameSpawnBodies::default();
    let mut body = BodyRequest {
        op: BodyOp::Sync,
        group: "demo".into(),
        slots: pool.slots().to_vec(),
        scale: Length(100.),
        profiles: vec![GameSpawnBodyProfile {
            shape: SpawnBodyShape::Sphere,
            size: ONE,
            mass: 1.,
            collision_layer: 1,
            collision_mask: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(binding.sync(&world, &body));
    let id = binding.body(pool.slots(), h);
    assert!(id > 0);
    let mut sensors = GameSpawnSensors::default();
    let mut request = SensorRequest {
        op: SensorOp::Sync,
        group: "scan".into(),
        slots: pool.slots().to_vec(),
        scale: Length(100.),
        volumes: vec![GameSpawnSensorVolume {
            size: ONE,
            collision_layer: 1,
            collision_mask: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(sensors.sync(&world, &request));
    let sensor = sensors.sensor(pool.slots(), h);
    assert!(sensor > 0);
    request.group = "demo".into();
    assert!(!sensors.sync(&world, &request));
    body.group = "scan".into();
    assert!(!binding.sync(&world, &body));
    assert!(world.step());
    assert_eq!(sensors.events(pool.slots()).len(), 1);
    assert!(sensors.events(pool.slots()).is_empty());
    assert_eq!(sensors.sensor(pool.slots(), h), sensor);
    assert_eq!(binding.body(pool.slots(), h), id);
    drop(sensors);
    assert_eq!(world.body_by_id_in_group(&h.key(), "scan"), 0);
    assert_eq!(world.body_by_id_in_group(&h.key(), "demo"), id);
    drop(binding);
    assert_eq!(world.body_by_id_in_group(&h.key(), "demo"), 0);
}

#[test]
fn reading_a_record_field_ignores_temporary_storage_but_tracks_edits() {
    let tracker = crate::PropertyTracker::new(|| {});
    tracker.evaluate(|| {
        let tmp = crate::VecModel::from(vec![1_i64]);
        assert_eq!(tmp.snapshot_field(), [1]);
    });
    assert!(!tracker.is_dirty());
    let live = crate::VecModel::from(vec![2_i64]);
    tracker.evaluate(|| assert_eq!(live.snapshot_field(), [2]));
    live.push(3);
    assert!(tracker.is_dirty());
}

#[test]
fn single_release_keeps_other_deadlines_and_stable_instance_order() {
    let mut pool = GameSpawnPool::new();
    assert!(pool.reserve(GameSpawnPool::MAX_CAPACITY));
    let ids = pool.spawn_batch(&[
        entity("first", 3),
        entity("parent", 1),
        entity("other", 1),
        entity("child", 6),
    ]);
    assert!(pool.attach(ids[3], ids[1], pose(2.)));
    assert!(pool.queue_release(ids[1]));
    let changed = pool.apply(PoolRequest {
        op: PoolOp::Release,
        handle: ids[1],
        ..Default::default()
    });
    assert_eq!(changed.removed, [1]);
    assert_eq!(pool.instances(), [ids[0], ids[2], ids[3]]);
    assert_eq!(pool.queued_count(), 0);
    assert_eq!(pool.parent_of(ids[3]), None);
    let replacement = pool.spawn(entity("fresh", 0)).unwrap();
    assert_eq!(replacement.slot, ids[1].slot);
    assert!(!pool.release(ids[1]));
    assert_eq!(pool.advance(1), [ids[2]]);
    assert!(pool.release(ids[3]));
    assert_eq!(pool.advance(2), [ids[0]]);
    assert_eq!(pool.instances(), [replacement]);
}
