use super::*;

fn scene() -> GameWorld {
    let mut c = WorldConfig::new("orchard", ["yard", "loft"]);
    c.prefabs.push(GamePrefab {
        id: "tree".into(),
        parts: vec![
            PrefabPart {
                id: "trunk".into(),
                kind: "base".into(),
                ..Default::default()
            },
            PrefabPart {
                id: "fruit".into(),
                parent: "branch".into(),
                kind: "apple".into(),
                value: 1,
                ..Default::default()
            },
            PrefabPart {
                id: "branch".into(),
                parent: "trunk".into(),
                kind: "stem".into(),
                ..Default::default()
            },
        ],
    });
    for (id, lifetime, room) in [
        ("hero", WorldLifetime::World, ""),
        ("tree", WorldLifetime::Room, "yard"),
        ("guest", WorldLifetime::Visit, "yard"),
        ("seed", WorldLifetime::Room, "loft"),
    ] {
        c.placements.push(WorldPlacement {
            id: id.into(),
            room: room.into(),
            prefab: "tree".into(),
            lifetime,
            ..Default::default()
        });
    }
    let mut world = GameWorld::new(c);
    assert!(world.start("yard"));
    world
}

#[test]
fn visiting_and_carrying_preserve_the_correct_state() {
    let mut world = scene();
    let hero = world.find("hero", "fruit").unwrap();
    let fruit = world.find("tree", "fruit").unwrap();
    let guest = world.find("guest", "fruit").unwrap();
    assert!(world.set_value(guest, 77));
    assert!(world.set_data(fruit, vec!["🍎".into(), "".into()]));
    assert!(world.carry(fruit));
    assert!(world.enter("loft"));
    assert_eq!(world.frame().events.exited.len(), 3);
    assert_eq!(world.frame().events.entered.len(), 3);
    assert_eq!(world.get(fruit).unwrap().data, ["🍎", ""]);
    assert!(world.get(guest).is_none());
    assert!(world.park(fruit));
    assert!(world.enter("yard"));
    assert_eq!(world.find("hero", "fruit"), Some(hero));
    assert!(world.get(fruit).is_none());
    let new_guest = world.find("guest", "fruit").unwrap();
    assert_ne!(new_guest, guest);
    assert_eq!(world.get(new_guest).unwrap().value, 1);
    assert!(world.enter("loft"));
    let parked = world.find("tree", "fruit").unwrap();
    assert_eq!(world.get(parked).unwrap().data, ["🍎", ""]);
}

#[test]
fn failed_transition_or_hidden_cycle_keeps_all_live_handles() {
    let mut world = scene();
    let before = world.frame().entities.clone();
    let revision = world.frame().revision;
    let saved = world.save();
    world.config.capacity = 2;
    assert!(!world.enter("loft"));
    assert_eq!(world.frame().status, WorldStatus::Capacity);
    world.config.capacity = 256;
    let mut forged = world.snapshot();
    let part = forged
        .items
        .iter_mut()
        .find(|p| p.id == "seed" && p.part == "branch")
        .unwrap();
    part.parent = part.anchor + 1;
    assert!(!world.restore(forged));
    assert_eq!(world.frame().status, WorldStatus::InvalidSnapshot);
    assert_eq!(world.frame().entities, before);
    assert_eq!(world.frame().revision, revision);
    assert_eq!(world.save(), saved);
    assert!(world.frame().events.exited.is_empty());
}

#[test]
fn detached_checkpoint_preserves_dynamic_placement_and_rejects_old_tickets() {
    let mut world = scene();
    let h = world
        .instantiate(WorldPlacement {
            id: "pear".into(),
            prefab: "tree".into(),
            lifetime: WorldLifetime::Room,
            room: "yard".into(),
            ..Default::default()
        })
        .unwrap();
    let tokens = vec![
        "".to_owned(),
        "A B".to_owned(),
        "part/1".to_owned(),
        "中文".to_owned(),
    ];
    assert!(world.set_data(h, tokens.clone()));
    let save = world.save();
    assert!(world.remove(h));
    let new = world.respawn("pear").unwrap();
    assert_ne!(new, h);
    assert!(world.get(new).unwrap().data.is_empty());
    assert!(world.load(&save));
    assert!(world.get(new).is_none());
    assert_eq!(world.save(), save);
    let mut other = GameWorld::new(world.config.clone());
    assert!(other.load(&save));
    assert_eq!(
        other
            .get(other.find("pear", "trunk").unwrap())
            .unwrap()
            .data,
        tokens
    );
    let mut bad = save.clone();
    bad[1] = usize::MAX.to_string();
    assert!(!other.load(&bad));
    for i in 0..save.len() {
        assert!(WorldSnapshot::decode(&save[..i]).is_none());
    }
    assert_eq!(other.save(), save);
}

#[test]
fn reparent_and_edit_a_batch_without_mutating_a_rejected_prefix() {
    let mut w = scene();
    let trunk = w.find("tree", "trunk").unwrap();
    let branch = w.find("tree", "branch").unwrap();
    let fruit = w.find("tree", "fruit").unwrap();
    assert!(w.move_local(
        branch,
        GameSpawnPose {
            position: Point3D::new(2., 0., 0.),
            ..Default::default()
        }
    ));
    assert!(!w.reparent(branch, fruit, false));
    assert!(w.reparent(fruit, trunk, true));
    assert_eq!(w.spatial(fruit).unwrap().position.x, 2.);
    let mut edit = w.frame().edit_of(fruit).unwrap();
    edit.position.x = 4.;
    assert!(!w.apply_edits(vec![edit.clone(), edit.clone()]));
    assert_eq!(w.spatial(fruit).unwrap().position.x, 2.);
    assert!(w.apply_edits(vec![edit]));
    assert_eq!(w.spatial(fruit).unwrap().position.x, 6.);
}

#[test]
fn preserve_angular_and_linear_velocity_when_reloading_in_midair() {
    let mut c = scene().config;
    c.colliders.push(WorldCollider {
        id: "hero".into(),
        part: "trunk".into(),
        layer: 1,
        mask: 1,
        shapes: vec![WorldShape {
            map_size: Vector2D::new(Length(10.), Length(10.)),
            size: ONE,
            ..Default::default()
        }],
        ..Default::default()
    });
    c.rigid_bodies.push(WorldRigidBody {
        id: "hero".into(),
        mode: WorldBodyMode::Spatial,
        mass: 1.,
        gravity_scale: 1.,
        velocity: Vector3D::new(0., 4., 0.),
        angular_velocity: Vector3D::new(0., 0., 3.),
        ..Default::default()
    });
    let mut app = GameWorld::new(c.clone());
    assert!(app.start("yard"));
    let map = |v: Vector3D| Vector2D::new(Length(v.x), Length(-v.y));
    assert!(app.step_physics(map));
    let save = app.save();
    let mut next = GameWorld::new(c);
    assert!(next.load(&save));
    assert_eq!(next.snapshot().motions, app.snapshot().motions);
    assert!(next.step_physics(map));
    let h = next.find("hero", "trunk").unwrap();
    assert!(next.spatial(h).unwrap().position.y > app.snapshot().items[0].pose.position.y);
    let old = next.save();
    assert!(!next.step_physics(|_| Vector2D::new(Length(f64::NAN), Length(0.))));
    assert_eq!(next.save(), old);
    assert!(next.step_physics(map));
}

#[test]
fn keep_world_does_not_round_trip_through_the_new_basis() {
    let mut w = scene();
    let trunk = w.find("tree", "trunk").unwrap();
    let branch = w.find("tree", "branch").unwrap();
    let fruit = w.find("tree", "fruit").unwrap();
    assert!(w.reparent(fruit, trunk, false));
    assert!(w.move_local(
        branch,
        GameSpawnPose {
            position: Point3D::new(0.14, 0.6, 0.),
            orientation: Quaternion3D::from_euler(Vector3D::new(13., 17., 37.)),
            ..Default::default()
        }
    ));
    assert!(w.move_local(
        fruit,
        GameSpawnPose {
            position: Point3D::new(-2., 0.89, 0.),
            ..Default::default()
        }
    ));
    assert!(w.set_transform(
        trunk,
        Vector3D::new(0., 0., 43.),
        Vector3D::new(1., 1.8, 1.)
    ));
    let slot = w.spatial(fruit).unwrap().clone();
    let matrix = w.transform(fruit);
    assert!(w.reparent(fruit, branch, true));
    assert_eq!(w.spatial(fruit), Some(&slot));
    assert_eq!(w.transform(fruit), matrix);
}

#[test]
fn inventory_and_objective_sections_round_trip_without_live_handles() {
    let inventory = InventorySavePayload {
        valid: true,
        stacks: vec![InventoryStack {
            id: "fig".into(),
            count: 3,
        }],
    };
    let goals = ObjectiveSavePayload {
        valid: true,
        events: vec![ObjectiveEvent {
            id: "harvest".into(),
            key: "one".into(),
            amount: 1,
        }],
    };
    let bundle = GameSaveBundle {
        valid: true,
        sections: vec![
            GameSaveSection {
                id: "bag".into(),
                tokens: inventory.encode(),
            },
            GameSaveSection {
                id: "goals".into(),
                tokens: goals.encode(),
            },
        ],
    };
    let saved = GameSaveBundle::decode(&bundle.encode()).unwrap();
    assert_eq!(
        InventorySavePayload::decode(&saved.sections[0].tokens),
        Some(inventory)
    );
    assert_eq!(
        ObjectiveSavePayload::decode(&saved.sections[1].tokens),
        Some(goals)
    );
    for section in &saved.sections {
        let mut bad = section.tokens.clone();
        bad.extend_from_slice(&section.tokens[1..]);
        assert!(InventorySavePayload::decode(&bad).is_none());
        assert!(ObjectiveSavePayload::decode(&bad).is_none());
    }
}

#[test]
fn attribute_edits_preserve_snapshots_and_reject_stale_tickets_atomically() {
    let mut world = scene();
    let handle = world.find("hero", "fruit").unwrap();
    let index = world.frame().index(handle).unwrap();
    let snapshot = world.snapshot();
    let revision = world.frame().revision;
    assert!(world.set_value(handle, 42));
    assert_eq!(world.frame().revision, revision + 1);
    assert!(world.set_data(handle, vec!["pear".into()]));
    assert_eq!(world.frame().revision, revision + 2);
    assert_eq!(world.get(handle).unwrap().data, ["pear"]);
    assert_eq!(world.get(handle).unwrap().value, 42);
    assert_eq!(snapshot.items[index].value, 1);
    assert!(snapshot.items[index].data.is_empty());
    let before = world.snapshot();
    let stale = GameSpawnHandle {
        ticket: handle.ticket + 1,
        ..handle
    };
    assert!(!world.set_value(stale, 63));
    assert!(!world.set_data(stale, vec!["bad".into()]));
    assert_eq!(world.snapshot(), before);
    assert_eq!(world.frame().revision, revision + 2);
    assert_eq!(world.frame().events, WorldEvents::default());
    assert_eq!(world.frame().status, WorldStatus::InvalidPlacement);
}
