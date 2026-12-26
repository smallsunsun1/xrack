use super::*;
use xrack_runtime::scene3d::Point3D;

#[test]
fn scene_and_physics_leases_follow_generation_and_prefab() {
    let mut w = World::new();
    let pose = Instance3D {
        prefab: 1u8,
        transform: Transform3D::IDENTITY,
    };
    let id = w.spawn((pose, AnimationState::new("stand")));
    let mut bridge = SceneBridge::default();
    let mut prefab = Prefab3D::new(4);
    prefab.children.push(Rc::new(Prefab3D::new(6)));
    bridge.register(1, Rc::new(prefab));
    let frame = SceneFrame::<u8>::extract(&w);
    assert_eq!(bridge.sync(&frame).spawned, 1);
    assert_eq!(bridge.graph().iter().count(), 2);
    assert_eq!(bridge.sync(&frame), SyncStats::default());
    let node = bridge.node_mut(id).unwrap();
    let token = node.scope.token();
    *node.edit() = 11;
    let physics = PhysicsWorld3D::new(Vector3D::default(), 0.05);
    let center = Point3D::new(1., 2., 0.);
    let body = physics.add_sphere(center, 1., 1., 0., 0.);
    let fixed = physics.add_box(Point3D::default(), Vector3D::new(1., 1., 1.), 0., 0., 0.);
    let joint = physics.add_distance_joint(body, fixed, center, Point3D::default(), 1., 4.);
    node.own_body(&physics, body);
    node.own_joint(&physics, joint);
    assert!(read_dynamic_pose::<u8>(&mut w, id, &physics, body));
    assert!(!read_dynamic_pose::<u8>(&mut w, id, &physics, fixed));
    w.get_mut::<AnimationState>(id).unwrap().advance("walk");
    let frame = SceneFrame::<u8>::extract(&w);
    assert_eq!(bridge.sync(&frame).updated, 1);
    assert_eq!(bridge.animation(id).unwrap().clip, "walk");
    assert_eq!(bridge.node(id).unwrap().local().origin(), center);
    bridge.register(1, Rc::new(Prefab3D::new(8)));
    assert_eq!(*bridge.node(id).unwrap().component(), 11);
    w.despawn(id);
    let next = w.spawn((pose,));
    let stats = bridge.sync(&SceneFrame::<u8>::extract(&w));
    assert_eq!((stats.spawned, stats.removed), (1, 1));
    assert!(!token.is_alive());
    assert!(!physics.joint_active(joint));
    assert!(!physics.remove(body));
    assert!(physics.remove(fixed));
    assert_eq!(*bridge.node(next).unwrap().component(), 8);
    assert_eq!(bridge.graph().iter().count(), 1);
    w.get_mut::<Instance3D<u8>>(next).unwrap().prefab = 2;
    let stats = bridge.sync(&SceneFrame::<u8>::extract(&w));
    assert_eq!((stats.missing_prefabs, stats.removed), (1, 1));
    assert!(bridge.node(next).is_none());
}

#[test]
fn extracted_frame_survives_worker_shutdown() {
    let frame = std::thread::spawn(|| {
        let mut w = World::new();
        w.spawn((Instance3D {
            prefab: 3_u8,
            transform: Transform3D::IDENTITY,
        },));
        SceneFrame::<u8>::extract(&w)
    })
    .join()
    .unwrap();
    assert_eq!(frame.rows()[0].instance.prefab, 3);
}
#[test]
fn incremental_sync_tracks_animation_removal_key_changes_and_reset() {
    let mut w = World::new();
    let pose = Instance3D {
        prefab: 1u8,
        transform: Transform3D::IDENTITY,
    };
    let id = w.spawn((pose, AnimationState::new("stand")));
    let other = w.spawn((pose,));
    let mut bridge = SceneBridge::default();
    bridge.register(1u8, Rc::new(Prefab3D::new(4)));
    bridge.register(2, Rc::new(Prefab3D::new(9)));
    assert_eq!(bridge.sync_world(&w).spawned, 2);
    let token = bridge.node(id).unwrap().scope.token();
    assert_eq!(bridge.sync_world(&w), SyncStats::default());
    w.get_mut::<AnimationState>(id).unwrap().advance("walk");
    assert_eq!(bridge.sync_world(&w).updated, 1);
    assert_eq!(bridge.animation(id), Some(AnimationState::new("walk")));
    let prev = w.revision();
    w.get_mut::<Instance3D<u8>>(id).unwrap().prefab = 2;
    assert!(!w.structure_changed(prev));
    assert_eq!(bridge.sync_world(&w).removed, 1);
    assert!(!token.is_alive());
    assert_eq!(*bridge.node(id).unwrap().component(), 9);
    w.remove::<AnimationState>(id);
    w.remove::<Instance3D<u8>>(other);
    assert!(w.structure_changed(prev));
    assert_eq!(bridge.sync_world(&w).removed, 1);
    assert!(bridge.animation(id).is_none());
    assert!(bridge.node(other).is_none());
    w.clear();
    assert_eq!(bridge.sync_world(&w).removed, 1);
    assert_eq!(bridge.graph().iter().count(), 0);
}

#[test]
fn tiled_points_round_trip_and_reject_bad_geometry() -> std::io::Result<()> {
    use crate::map::WorldMap;
    let mut map = WorldMap::new([12, 8], [32, 24])?;
    let id = map.place("exit", [40, 12])?;
    let data = map.to_tiled()?;
    assert_eq!(WorldMap::from_tiled(&data)?, map);
    assert_eq!(map.extent(), Some([384, 192]));
    assert!(map.place("outside", [384, 6]).is_err());
    assert!(WorldMap::new([u32::MAX, 2], [2, 1]).is_err());
    let mut doc: serde_json::Value = serde_json::from_slice(&data)?;
    let parse = |d: &serde_json::Value| WorldMap::from_tiled(&serde_json::to_vec(d).unwrap());
    let row = doc["layers"][0]["objects"][0].clone();
    doc["layers"][0]["objects"]
        .as_array_mut()
        .unwrap()
        .push(row.clone());
    assert!(parse(&doc).is_err());
    doc["layers"][0]["objects"] = serde_json::json!([row]);
    doc["layers"][0]["objects"][0]["point"] = false.into();
    assert!(parse(&doc).is_err());
    doc["layers"][0]["objects"][0]["point"] = true.into();
    doc["layers"][0]["offsetx"] = 4.into();
    assert!(parse(&doc).is_err());
    doc["layers"][0]["offsetx"] = 0.into();
    doc["layers"][0]["objects"][0]["id"] = 0.into();
    assert!(parse(&doc).is_err());
    assert!(map.remove(id));
    assert!(map.place("exit", [0, 0])? > id);
    Ok(())
}

#[test]
fn object_layers_preserve_identity_on_move_and_retire_only_owned_entities() -> std::io::Result<()> {
    use crate::map::*;
    #[derive(Component)]
    struct Health(i32);
    let mut w = World::new();
    let unrelated = w.spawn((Health(1),));
    let mut layer = ObjectLayer::default();
    let mut map = WorldMap::new([12, 8], [32, 24])?;
    let id = map.place("drone", [12, 24])?;
    let old = layer.sync(&mut w, &map)?.spawned[0];
    assert!(w.insert(old, Health(73)).is_ok());
    let before = w.revision();
    assert_eq!(layer.sync(&mut w, &map)?, MapChanges::default());
    assert_eq!(w.revision(), before);
    map.get_mut(id).unwrap().at = [192, 48];
    assert_eq!(layer.sync(&mut w, &map)?.moved, [old]);
    assert_eq!(w.get::<Health>(old).unwrap().0, 73);
    let mut broken = map.clone();
    broken.objects.push(map.objects[0].clone());
    assert!(layer.sync(&mut w, &broken).is_err());
    assert_eq!(layer.entity(id), Some(old));
    map.get_mut(id).unwrap().kind = "signal".into();
    let change = layer.sync(&mut w, &map)?;
    assert_eq!(change.retired, [old]);
    assert!(!w.contains(old));
    assert!(!w.has::<Health>(change.spawned[0]));
    map.remove(id);
    assert_eq!(layer.sync(&mut w, &map)?.retired, change.spawned);
    assert!(w.contains(unrelated));
    Ok(())
}

#[test]
fn undo_is_bounded_and_rejected_edits_keep_the_redo_branch() {
    use crate::map::History;
    let mut history = History::new(1, 2);
    for i in 2..=4 {
        history
            .edit(|n| {
                *n = i;
                Ok::<_, ()>(())
            })
            .unwrap();
    }
    history.mark_saved();
    assert!(history.undo() && history.dirty());
    assert!(
        history
            .edit(|n| {
                *n = 88;
                Err("out of bounds")
            })
            .is_err()
    );
    assert!(history.redo() && !history.dirty());
    assert!(history.undo() && history.undo() && !history.undo());
    assert_eq!(*history.current(), 2);
    history
        .edit(|n| {
            *n = 10;
            Ok::<_, ()>(())
        })
        .unwrap();
    assert!(!history.can_redo());
}

#[test]
fn disconnected_terrain_cannot_be_approved_by_a_partial_path() {
    use crate::navigation::NavGrid;
    assert!(NavGrid::new([0.; 2], [usize::MAX, 88], 1.).is_none());
    let mut nav = NavGrid::new([0.; 2], [5, 4], 1.).unwrap();
    nav.block_disc([1., 0.], 0.5);
    nav.block_disc([0., 1.], 0.5);
    let start = [0., 0.];
    let goal = [3., 3.];
    let blocked = nav.reachable(start, |_| true, |_, _| true);
    assert!(!blocked.near(goal, 1.));
    assert!(!blocked.near([1., 1.], 0.));
    let partial = nav.path_toward(start, goal, |_| true, |_, _| true).unwrap();
    assert_ne!(partial.last(), Some(&goal));
    let wall = |a: [f64; 2], b: [f64; 2]| (a[0] < 2.) == (b[0] < 2.);
    assert!(!nav.reachable([0., 2.], |_| true, wall).near(goal, 0.));
    assert!(
        nav.reachable([0., 2.], |_| true, |_, _| true)
            .near(goal, 0.)
    );
}

#[test]
fn contested_objective_resets_progress_and_rewards_only_the_first_capture() {
    use crate::objectives::*;
    let mut point = ControlPoint::default();
    assert!(point.advance(Some(1), 2).is_none());
    assert!(point.advance(None, 2).is_none());
    assert_eq!(point.held, 0);
    assert!(point.advance(Some(1), 2).is_none());
    assert!(point.advance(Some(2), 2).is_none());
    assert_eq!(
        point.advance(Some(2), 2),
        Some(Capture {
            owner: 2,
            previous: None,
            first: true
        })
    );
    assert!(point.advance(Some(2), 1).is_none());
    assert_eq!(
        point.advance(Some(1), 1),
        Some(Capture {
            owner: 1,
            previous: Some(2),
            first: false
        })
    );
}

#[test]
fn scene_save_respects_writer_lock_and_stale_revisions() -> std::io::Result<()> {
    use crate::map::{MapFile, WorldMap};
    use std::fs::{self, File};
    let path = std::env::temp_dir().join(format!("xrack-replace-{}.xrscene", std::process::id()));
    let mut map = WorldMap::new([4, 4], [16, 16])?;
    let mut writer = MapFile::new(&path);
    writer.save(&map)?;
    let mut other = MapFile::new(&path);
    let stale = other.load(|_| Ok(()))?;
    map.place("entry", [2, 3])?;

    let lock = File::options().read(true).write(true).open(&path)?;
    lock.try_lock().map_err(std::io::Error::other)?;
    assert!(writer.save(&map).is_err());
    drop(lock);
    assert_eq!(fs::read(&path)?, stale.to_scene()?);

    writer.save(&map)?;
    assert_eq!(
        other.save(&stale).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(other.load(|_| Ok(()))?, map);
    fs::remove_file(path)
}

#[test]
fn file_sessions_preserve_tiled_metadata_and_external_edits() -> std::io::Result<()> {
    use crate::map::*;
    let path = std::env::temp_dir().join(format!("xrack-game-{}-scene.tmj", std::process::id()));
    let mut map = WorldMap::new([4, 4], [16, 16])?;
    let id = map.place("entry", [2, 3])?;
    let mut doc: serde_json::Value = serde_json::from_slice(&map.to_tiled()?)?;
    doc["layers"][0]["objects"][0]["name"] = "North Gate".into();
    let mut file = std::fs::File::create_new(&path)?;
    serde_json::to_writer(&mut file, &doc)?;
    drop(file);
    let mut editor = MapFile::new(&path);
    assert!(editor.save(&map).is_err());
    let mut active = editor.load(|_| Ok(()))?;
    active.get_mut(id).unwrap().at = [34, 30];
    editor.save(&active)?;
    let copy: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert_eq!(copy["layers"][0]["objects"][0]["name"], "North Gate");
    assert_eq!(copy["layers"][0]["objects"][0]["x"], 34);
    std::fs::write(&path, b"other changes")?;
    assert!(editor.load(|_| Ok(())).is_err());
    assert!(editor.save(&map).is_err());
    assert_eq!(std::fs::read(&path)?, b"other changes");
    std::fs::remove_file(&path)
}

#[test]
fn linked_placements_keep_sibling_overrides_and_round_trip() -> std::io::Result<()> {
    use crate::map::WorldMap;
    let mut map = WorldMap::new([10, 10], [100, 100])?;
    let a = map.place("oak", [100, 100])?;
    let b = map.place("bench", [200, 100])?;
    let index = map.capture_prefab("garden".into(), &[a, b])?;
    let second = map.instantiate(index, [450, 500])?;
    let third = map.instantiate(index, [650, 500])?;
    map.get_mut(second[0]).unwrap().at = [426, 520];
    map.get_mut(a).unwrap().at = [125, 100];
    map.get_mut(a).unwrap().kind = "pine".into();
    map.apply_prefab(a)?;
    assert_eq!(map.get_mut(second[0]).unwrap().at, [426, 520]);
    assert_eq!(map.get_mut(second[0]).unwrap().kind, "pine");
    assert_eq!(map.get_mut(third[0]).unwrap().at, [625, 500]);
    map.translate_group(second[0], [44, 20])?;
    assert_eq!(map.get_mut(second[0]).unwrap().at, [470, 540]);
    assert!(
        map.scene
            .overridden(map.objects.iter().find(|o| o.id == second[0]).unwrap())
    );
    let bytes = map.to_tiled()?;
    assert_eq!(WorldMap::from_tiled(&bytes)?, map);
    map.reset_instance(second[1])?;
    assert_eq!(map.get_mut(second[0]).unwrap().at, [469, 520]);
    let before = map.clone();
    assert!(map.capture_prefab("duplicate".into(), &[a]).is_err());
    assert!(map.instantiate(index, [1, 1]).is_err());
    assert!(map.translate_group(a, [i64::MAX, -1]).is_err());
    assert_eq!(map, before);
    map.remove(a);
    assert!(map.scene.parent(b).is_none());
    assert_eq!(map.scene.instances().len(), 2);
    map.validate()
}

#[test]
fn terrain_mesh_and_interpolation_share_a_diagonal() -> std::io::Result<()> {
    use crate::terrain::*;
    let terrain = Terrain::sample(
        [1, 1],
        100,
        |[x, z]| if x > 0. && z > 0. { 100 } else { 0 },
        |_| Surface::Grass,
    )?;
    assert_eq!(terrain.elevation([-0.25, -0.25]), 0.);
    assert_eq!(terrain.elevation([0., 0.]), 0.);
    assert_eq!(terrain.elevation([0.25, 0.25]), 0.5);
    assert_eq!(terrain.elevation([1., 1.]), 1.);
    assert!(terrain.mesh(|_, _| [0.25, 0.5, 0.25])?.is_loaded());
    assert!(terrain.textured_mesh([2, 2], vec![255; 4]).is_err());
    assert!(Terrain::sample([usize::MAX, 5], 100, |_| 0, |_| Surface::Grass).is_err());
    Ok(())
}

#[test]
fn water_blocks_crossing_and_a_bridge_reopens_only_the_painted_span() -> std::io::Result<()> {
    use crate::terrain::*;
    let base = Terrain::sample([24, 24], 50, |_| 0, |_| Surface::Grass)?;
    let mut t = base.clone();
    t.stroke([0., -6.], [0., 6.], 0.8, Brush::Paint(Surface::Water), true)?;
    let wet = |surface| surface == Surface::Water;
    assert!(!t.clear([-4., 0.], [4., 0.], 0.4, wet));
    t.stroke(
        [-2., 0.],
        [2., 0.],
        1.1,
        Brush::Paint(Surface::Bridge),
        true,
    )?;
    assert!(t.clear([-4., 0.], [4., 0.], 0.4, wet));
    assert!(!t.clear([-4., 0.], [4., 0.], 1.2, wet));
    assert!(!t.clear([4., -2.], [-4., -2.], 0.2, wet));
    t.stroke([-2., 0.], [2., 0.], 1.6, Brush::Raise(30), true)?;
    assert_eq!(t.elevation([0., 0.]), 0.30);
    assert!(t.symmetric());
    t.stroke([-2., 0.], [2., 0.], 1.6, Brush::Smooth, true)?;
    assert!(t.elevation([0., 0.]) < 0.30);
    t.stroke([0., 0.], [0., 0.], 1.6, Brush::Flatten(-15), true)?;
    assert_eq!(t.elevation([0., 0.]), -0.15);
    t.stroke([0., 0.], [0., 0.], 1.6, Brush::Restore(&base), true)?;
    assert_eq!(t.elevation([0., 0.]), 0.);
    assert_eq!(t.surface([0., 0.]), Surface::Grass);
    assert!(t.symmetric());
    let mut map = crate::map::WorldMap::new([12, 12], [32, 32])?;
    map.scene.terrain = Some(t);
    let bytes = map.to_tiled()?;
    assert_eq!(crate::map::WorldMap::from_tiled(&bytes)?, map);
    let mut bad: serde_json::Value = serde_json::from_slice(&bytes)?;
    let value = &mut bad["properties"][0]["value"];
    let mut scene: serde_json::Value = serde_json::from_str(value.as_str().unwrap())?;
    scene["terrain"]["heights"] = serde_json::json!([1, 2]);
    *value = scene.to_string().into();
    assert!(crate::map::WorldMap::from_tiled(&serde_json::to_vec(&bad)?).is_err());
    Ok(())
}

#[test]
fn shoreline_rounding_does_not_trap_an_agent_after_replanning() {
    let grid = crate::navigation::NavGrid::new([0., 0.], [10, 6], 1.).unwrap();
    let land = |p: [f64; 2]| p[0] < 3.9;
    let start = [3.7, 2.];
    let goal = [0., 4.];
    let cross = |a, b| land(a) && land(b);
    let route = grid.path_toward(start, goal, land, cross).unwrap();
    assert_eq!(route.first(), Some(&start));
    assert_eq!(route.last(), Some(&goal));
    assert!(route.windows(2).all(|w| cross(w[0], w[1])));
    assert!(grid.reachable(start, land, cross).near(goal, 0.));
}

#[test]
fn lifetime_expiry_is_one_shot_and_visible_at_the_dependency_boundary() {
    use crate::gameplay::{Expired, Lifetime};
    use xrack_ecs::{EventReader, Schedule};
    let mut w = World::new();
    let spark = w.spawn((Lifetime::despawn_after(0),));
    let buff = w.spawn((Lifetime::notify_after(2),));
    let mut events = EventReader::<Expired>::default();
    let mut tick = Schedule::new();
    tick.system("timers", &[], Lifetime::system());
    tick.read("cleanup", &["timers"], move |w, _| {
        assert!(!w.contains(spark));
        assert!(w.contains(buff));
        assert_eq!(w.current_events::<Expired>().len(), 1);
    });
    tick.run(&mut w).unwrap();
    assert_eq!(w.current_events::<Expired>(), [Expired(spark)]);
    assert_eq!(w.get::<Lifetime>(buff).unwrap().remaining(), 1);
    w.advance_events();
    tick.run(&mut w).unwrap();
    assert_eq!(w.current_events::<Expired>(), [Expired(buff)]);
    assert_eq!(
        events.read(&w).copied().collect::<Vec<_>>(),
        [Expired(spark), Expired(buff)]
    );
    let mut later = Schedule::new();
    later.system("timers", &[], Lifetime::system());
    w.advance_events();
    let before = w.revision();
    later.run(&mut w).unwrap();
    assert_eq!(w.changed::<Lifetime>(before).count(), 0);
    assert!(w.current_events::<Expired>().is_empty());
    w.insert(buff, Lifetime::despawn_after(1)).unwrap();
    later.run(&mut w).unwrap();
    assert!(!w.contains(buff));
    assert_eq!(
        events.read(&w).copied().collect::<Vec<_>>(),
        [Expired(buff)]
    );
}

#[test]
fn unrelated_simulation_churn_preserves_bindings_and_tracks_typed_writes() {
    use xrack_ecs::{Execution, Read, Schedule, Write};
    #[derive(Component)]
    struct Counter(u32);
    #[derive(Component)]
    struct Charge(u32);
    let mut w = World::new();
    let pose = Instance3D {
        prefab: 1u8,
        transform: Transform3D::IDENTITY,
    };
    let hero = w.spawn((pose, AnimationState::new("idle"), Counter(0), Charge(0)));
    let mut bridge = SceneBridge::default();
    bridge.register(1u8, Rc::new(Prefab3D::new(())));
    assert_eq!(bridge.sync_world(&w).spawned, 1);
    let handle = bridge.node(hero).unwrap().scope.token();
    let temp = w.spawn((Counter(18),));
    w.despawn(temp);
    let mut systems = Schedule::new();
    systems.set_execution(Execution::Parallel);
    systems
        .each::<(Read<Counter>, Write<AnimationState>)>("anim", &[], |_, (c, mut state), _| {
            if c.0 != 0 {
                state.advance("move");
            }
        })
        .each::<(Write<Charge>, Read<Counter>)>("charge", &[], |_, (mut q, _), _| q.0 += 1);
    let before = w.revision();
    systems.run(&mut w).unwrap();
    assert!(!w.component_changed::<AnimationState>(before));
    assert_eq!(bridge.sync_world(&w), SyncStats::default());
    assert!(handle.is_alive());
    w.get_mut::<Counter>(hero).unwrap().0 += 1;
    systems.run(&mut w).unwrap();
    assert_eq!(bridge.sync_world(&w).updated, 1);
    assert_eq!(bridge.animation(hero), Some(AnimationState::new("move")));
    w.despawn(hero);
    let next = w.spawn((pose,));
    let stats = bridge.sync_world(&w);
    assert_eq!((stats.removed, stats.spawned), (1, 1));
    assert!(!handle.is_alive());
    assert!(bridge.node(next).is_some());
    w.clear();
    assert_eq!(bridge.sync_world(&w).removed, 1);
}

#[test]
fn complete_frames_reconcile_equal_counts_with_new_ids_and_prefab_keys() {
    let mut w = World::new();
    let pose = Instance3D {
        prefab: 1u8,
        transform: Transform3D::IDENTITY,
    };
    let first = w.spawn((pose,));
    let second = w.spawn((pose, AnimationState::new("idle")));
    let mut bridge = SceneBridge::default();
    for key in [1u8, 2] {
        bridge.register(key, Rc::new(Prefab3D::new(key)));
    }
    assert_eq!(bridge.sync(&SceneFrame::extract(&w)).spawned, 2);
    let keep = bridge.node(first).unwrap().scope.token();
    let retire = bridge.node(second).unwrap().scope.token();
    w.get_mut::<AnimationState>(second).unwrap().advance("run");
    assert_eq!(bridge.sync(&SceneFrame::extract(&w)).updated, 1);
    assert!(retire.is_alive());
    w.get_mut::<Instance3D<u8>>(second).unwrap().prefab = 2;
    let stats = bridge.sync(&SceneFrame::extract(&w));
    assert_eq!((stats.removed, stats.spawned), (1, 1));
    assert!(!retire.is_alive());
    assert_eq!(*bridge.node(second).unwrap().component(), 2);
    w.despawn(second);
    let next = w.spawn((Instance3D {
        prefab: 2u8,
        ..pose
    },));
    let stats = bridge.sync(&SceneFrame::extract(&w));
    assert_eq!((stats.removed, stats.spawned), (1, 1));
    assert!(keep.is_alive());
    assert!(bridge.node(second).is_none());
    assert!(bridge.node(next).is_some());
    assert_eq!(bridge.sync(&SceneFrame::extract(&w)), SyncStats::default());
}

#[test]
fn app_validates_before_clock_and_interpolates_the_last_two_poses() -> Result<(), GameError> {
    use crate::transform::*;
    use std::time::Duration;
    use xrack_ecs::{Stage, System};
    let mut app = GameApp::new(Duration::from_millis(20))?;
    app.add_plugin(AnimationPlugin)?;
    assert!(matches!(
        app.add_plugin(AnimationPlugin),
        Err(GameError::DuplicatePlugin(_))
    ));
    app.set_max_steps(2);
    let parent = app.world.spawn((LocalTransform::at(1., 0., 0.),));
    let child = app
        .world
        .spawn_child(
            parent,
            (
                LocalTransform::at(2., 0., 0.),
                AnimationState::new("run"),
                Playback {
                    clip: "run",
                    paused: false,
                },
                Instance3D {
                    prefab: 1u8,
                    transform: Transform3D::IDENTITY,
                },
            ),
        )
        .unwrap();
    app.propagate();
    app.schedule.system(
        "move",
        &[],
        System::write(move |w, _| {
            let t = w.resource::<FixedTime>().unwrap().tick;
            w.insert(parent, LocalTransform::at(1. + t as f64, 0., 0.))
                .unwrap();
        })
        .in_stage(Stage::Update),
    );
    let stats = app.advance(Duration::from_millis(90))?;
    assert_eq!(
        stats,
        Advance {
            steps: 2,
            dropped: Duration::from_millis(40),
            alpha: 0.5
        }
    );
    let frame = SceneFrame::<u8>::interpolated(&app.world, 2, 0.5);
    assert_eq!(frame.rows()[0].instance.transform.origin().x, 4.5);
    assert_eq!(frame.rows()[0].animation.unwrap().frame, 2);
    app.pause(true);
    assert_eq!(app.advance(Duration::from_secs(10))?.steps, 0);
    app.step()?;
    assert_eq!(app.time().tick, 3);
    let other = app.world.spawn((LocalTransform::at(-5., 0., 0.),));
    reparent_preserving_world(&mut app.world, child, Some(other)).unwrap();
    app.propagate();
    assert_eq!(
        app.world
            .get::<GlobalTransform>(child)
            .unwrap()
            .current
            .origin()
            .x,
        6.
    );
    let cursor = app.world.revision();
    app.propagate();
    assert_eq!(cursor, app.world.revision());
    app.schedule.add("bad", &["absent"], |_, _| panic!());
    assert!(app.step().is_err());
    assert_eq!(app.time().tick, 3);
    Ok(())
}
#[test]
fn ecs_physics_handles_motion_contacts_and_component_removal() -> Result<(), GameError> {
    use crate::{physics::*, transform::*};
    let dt = std::time::Duration::from_millis(20);
    let mut app = GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -9.8, 0.), dt)?)?;
    let floor = app.world.spawn((
        LocalTransform::at(0., -0.5, 0.),
        Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(16., 1., 16.))),
    ));
    let ball = app.world.spawn((
        LocalTransform::at(0., 2., 0.),
        Body::new(BodyMode::Dynamic { mass: 1. }, Shape::Sphere(0.5)),
    ));
    let mut entered = false;
    for _ in 0..80 {
        app.step()?;
        entered |= app
            .world
            .current_events::<Contact>()
            .iter()
            .any(|c| c.touching && c.a == floor && c.b == ball);
    }
    assert!(entered);
    assert_eq!(app.host.body_count(), 2);
    let height = app
        .world
        .get::<GlobalTransform>(ball)
        .unwrap()
        .current
        .origin()
        .y;
    assert!((0.40..0.6).contains(&height));
    let joint = app.world.spawn((Joint {
        first: floor,
        second: ball,
        anchor: Point3D::new(0., 0.5, 0.),
        spherical: true,
    },));
    app.step()?;
    assert_eq!(app.host.joint_count(), 1);
    app.world.despawn(joint);
    app.world.remove::<Body>(ball);
    app.step()?;
    assert_eq!((app.host.body_count(), app.host.joint_count()), (1, 0));
    let mover = app.world.spawn((
        LocalTransform::at(0., 3., 0.),
        Body::new(BodyMode::Kinematic, Shape::Sphere(0.5)),
    ));
    app.step()?;
    app.world
        .insert(mover, LocalTransform::at(1., 3., 0.))
        .unwrap();
    app.step()?;
    app.world.clear();
    app.step()?;
    assert_eq!(app.host.body_count(), 0);
    Ok(())
}

#[test]
fn scene_reflection_survives_tiled_and_per_field_prefab_overrides() -> std::io::Result<()> {
    use xrack_ecs::{ComponentData, Fields, Reflect, Registry};
    #[derive(Component, Reflect, Default, Clone)]
    struct Movement {
        #[inspect(min=-30,max=30)]
        speed: i32,
        active: bool,
    }
    let data = |speed: &str, active: &str| {
        ComponentData::from([(
            "Movement".into(),
            Fields::from([
                ("speed".into(), speed.into()),
                ("active".into(), active.into()),
            ]),
        )])
    };
    let mut map = crate::map::WorldMap::new([10, 10], [32, 32])?;
    let id = map.place("spawn", [20, 10])?;
    map.set_components(id, data("12", "true"))?;
    let index = map.capture_prefab("walker".into(), &[id])?;
    let copy = map.instantiate(index, [120, 100])?[0];
    map.set_components(copy, data("5", "true"))?;
    map.set_components(id, data("16", "false"))?;
    map.apply_prefab(id)?;
    assert_eq!(map.scene.components(copy).unwrap(), &data("5", "false"));
    let mut restored = crate::map::WorldMap::from_tiled(&map.to_tiled()?)?;
    let mut registry = Registry::default();
    registry.register::<Movement>("Movement").unwrap();
    let (w, layer) = restored.instantiate_world(&registry)?;
    let actor = layer.entity(copy).unwrap();
    assert_eq!(w.get::<Movement>(actor).unwrap().speed, 5);
    restored.reset_instance(copy)?;
    assert_eq!(
        restored.scene.components(copy).unwrap(),
        &data("16", "false")
    );
    restored.set_components(id, data("999", "true"))?;
    assert!(restored.instantiate_world(&registry).is_err());
    assert_eq!(w.get::<Movement>(actor).unwrap().speed, 5);
    restored.remove(id);
    assert!(restored.scene.components(id).is_none());
    Ok(())
}

#[test]
fn validate_prefab_templates_and_list_overrides_without_rewriting()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{AssetRef, ComponentData, Fields, Reflect, Registry};
    #[derive(Component, Clone, Default, Reflect)]
    struct Path {
        points: Vec<i32>,
        asset: AssetRef,
        enabled: bool,
    }
    let mut r = Registry::default();
    r.register_versioned::<Path>("Path", 2)?;
    let data = |name: &str| {
        ComponentData::from([(
            "Path".into(),
            Fields::from([
                ("$version".into(), "2".into()),
                ("enabled".into(), "true".into()),
                ("asset".into(), name.into()),
                ("points.len".into(), "2".into()),
                ("points[0]".into(), "4".into()),
                ("points[1]".into(), "5".into()),
            ]),
        )])
    };
    let mut map = crate::map::WorldMap::new([10, 10], [32, 32])?;
    let root = map.place("a", [20, 20])?;
    map.set_components(root, data("tree.obj"))?;
    let prefab = map.capture_prefab("route".into(), &[root])?;
    let copy = map.instantiate(prefab, [90, 20])?[0];
    let mut invalid = data("tree.obj");
    invalid
        .get_mut("Path")
        .unwrap()
        .insert("$version".into(), "3".into());
    map.set_components(copy, invalid)?;
    let before = map.clone();
    assert!(map.validate_components(&r).is_err());
    assert_eq!(before, map);
    map.set_components(copy, data("tree.obj"))?;
    map.validate_components(&r)?;
    let sibling = map.instantiate(prefab, [160, 20])?[0];
    assert_eq!(
        map.scene.components(sibling).unwrap()["Path"]["$version"],
        "2"
    );
    let mut changed = map.scene.components(copy).unwrap().clone();
    changed
        .get_mut("Path")
        .unwrap()
        .insert("points[1]".into(), "9".into());
    map.set_components(copy, changed)?;
    let mut shorter = map.scene.components(root).unwrap().clone();
    let fields = shorter.get_mut("Path").unwrap();
    fields.insert("points.len".into(), "1".into());
    fields.remove("points[1]");
    fields.insert("enabled".into(), "false".into());
    map.set_components(root, shorter)?;
    map.apply_prefab(root)?;
    let map = crate::map::WorldMap::from_tiled(&map.to_tiled()?)?;
    let (world, layer) = map.instantiate_world(&r)?;
    let custom = world.get::<Path>(layer.entity(copy).unwrap()).unwrap();
    assert_eq!(custom.points, [4, 9]);
    assert!(!custom.enabled);
    assert_eq!(
        world
            .get::<Path>(layer.entity(sibling).unwrap())
            .unwrap()
            .points,
        [4]
    );
    assert!(map.validate_assets(&r, |_| false).is_err());
    map.validate_assets(&r, |key| key == "tree.obj")?;
    Ok(())
}

#[test]
fn checkpoint_and_prefab_resolve_entity_references() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{save::SceneSave, transform::LocalTransform};
    use xrack_ecs::{Component, EntityRef, FieldEdit, Reflect, Registry};
    #[derive(Default, Component, Reflect, Clone)]
    struct Tracker {
        follow: Option<EntityRef>,
    }
    let mut reg = Registry::default();
    reg.register::<Tracker>("track")?;
    let mut map = crate::map::WorldMap::new([20, 20], [32, 32])?;
    let a = map.place("a", [10, 10])?;
    let b = map.place("b", [20, 20])?;
    let data = reg
        .edit_fields(
            "track",
            None,
            &[
                FieldEdit::Set("follow", "true"),
                FieldEdit::Set("follow.value", &b.to_string()),
            ],
        )?
        .stored;
    map.set_components(a, [("track".into(), data)].into())?;
    let prefab = map.capture_registered("friends".into(), &[a, b], &reg)?;
    let copy = map.instantiate(prefab, [200, 200])?;
    assert_eq!(
        map.scene.components(copy[0]).unwrap()["track"]["follow.value"],
        copy[1].to_string()
    );
    map.apply_registered(copy[0], &reg)?;
    map.reset_instance(copy[0])?;
    let (mut world, layer) = map.instantiate_world(&reg)?;
    let first = layer.entity(copy[0]).unwrap();
    let target = world.get::<Tracker>(first).unwrap().follow.unwrap();
    assert_eq!(layer.resolve(&world, target), layer.entity(copy[1]));
    world.insert(first, LocalTransform::at(7., 1., 3.)).unwrap();
    let time = FixedTime {
        tick: 51,
        delta: std::time::Duration::from_millis(20),
    };
    let raw = SceneSave::capture(&map, &layer, &world, &reg, time)?.encode()?;
    let save = SceneSave::decode(&raw)?;
    let mut unsupported: serde_json::Value = serde_json::from_slice(&raw)?;
    for version in [0, 1, 3] {
        unsupported["version"] = version.into();
        assert!(SceneSave::decode(&serde_json::to_vec(&unsupported)?).is_err());
    }
    let loaded = save.restore(&map, &reg)?;
    assert_eq!(loaded.time, time);
    let id = loaded.layer.entity(copy[0]).unwrap();
    assert!(!loaded.world.contains(first));
    assert_eq!(
        loaded.world.get::<LocalTransform>(id).unwrap().0.origin().x,
        7.
    );
    assert_eq!(
        loaded.layer.resolve(&loaded.world, target),
        loaded.layer.entity(copy[1])
    );
    assert!(layer.resolve(&loaded.world, target).is_none());
    let mut damaged: serde_json::Value = serde_json::from_slice(&raw)?;
    damaged["rows"][1]["id"] = serde_json::json!(a);
    assert!(
        SceneSave::decode(&serde_json::to_vec(&damaged)?)?
            .restore(&map, &reg)
            .is_err()
    );
    map.remove(b);
    assert!(save.restore(&map, &reg).is_err());
    assert!(map.instantiate_world(&reg).is_err());
    Ok(())
}

#[test]
fn cast_is_atomic_and_buffs_mitigate_damage_before_defeat() -> Result<(), GameError> {
    use crate::{combat::*, transform::LocalTransform};
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let a = app
        .world
        .spawn((Attributes::default(), LocalTransform::at(0., 0., 0.)));
    let b = app
        .world
        .spawn((Attributes::default(), LocalTransform::at(5., 0., 0.)));
    app.add_plugin(CombatPlugin)?;
    app.propagate();
    let skill = Skill {
        range: 4,
        ..Default::default()
    };
    assert_eq!(
        cast(&mut app.world, a, b, &skill),
        Err(Rejected::OutOfRange)
    );
    assert_eq!(app.world.get::<Vitals>(a).unwrap().mana, 100);
    let buff = Skill {
        kind: SkillKind::Shield,
        strength: 7,
        duration: 2,
        cooldown: 0,
        ..skill
    };
    cast(&mut app.world, b, b, &buff).unwrap();
    cast(&mut app.world, b, b, &buff).unwrap();
    let attack = Skill {
        range: 6,
        cooldown: 2,
        ..skill
    };
    assert_eq!(
        cast(&mut app.world, a, b, &attack),
        Ok(CombatEvent::Cast {
            source: a,
            target: b,
            kind: SkillKind::Damage,
            amount: 1,
            absorbed: 14
        })
    );
    assert_eq!(app.world.get::<Vitals>(b).unwrap().health, 99);
    assert_eq!(
        cast(&mut app.world, a, b, &attack),
        Err(Rejected::Gate(crate::gameplay::CastError::CoolingDown))
    );
    assert_eq!(app.world.get::<Vitals>(a).unwrap().mana, 92);
    let enhance = Skill {
        kind: SkillKind::Empower,
        ..buff
    };
    cast(&mut app.world, b, b, &enhance).unwrap();
    app.step()?;
    assert_eq!(app.world.get::<Vitals>(b).unwrap().power.amount, 7);
    app.step()?;
    assert_eq!(app.world.get::<Vitals>(b).unwrap().power.amount, 0);
    cast(
        &mut app.world,
        b,
        b,
        &Skill {
            kind: SkillKind::Heal,
            ..buff
        },
    )
    .unwrap();
    assert_eq!(app.world.get::<Vitals>(b).unwrap().health, 100);
    cast(
        &mut app.world,
        a,
        b,
        &Skill {
            strength: 999,
            ..attack
        },
    )
    .unwrap();
    assert_eq!(cast(&mut app.world, b, b, &buff), Err(Rejected::Defeated));
    assert_eq!(
        app.world
            .current_events::<CombatEvent>()
            .iter()
            .filter(|e| matches!(e, CombatEvent::Defeated { .. }))
            .count(),
        1
    );
    Ok(())
}
#[test]
fn reactive_tree_switches_state_and_blends_once_per_step() -> Result<(), GameError> {
    use crate::{animation::*, brain::*, combat::*, map::Placement, transform::LocalTransform};
    let step = std::time::Duration::from_millis(20);
    let mut app = GameApp::new(step)?;
    let a = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(0., 0., 0.),
        Brain::default(),
        Skill {
            target: xrack_ecs::EntityRef::new(2),
            range: 2,
            cooldown: 90,
            ..Skill::default()
        },
        Animator::default(),
    ));
    let b = app.world.spawn((
        Placement {
            id: 2,
            kind: "target".into(),
            at: [1, 1],
        },
        Attributes::default(),
        LocalTransform::at(5., 0., 0.),
        Animator::default(),
    ));
    app.add_plugin(CombatPlugin)?
        .add_plugin(BrainPlugin)?
        .add_plugin(AnimatorPlugin)?;
    app.step()?;
    assert_eq!(app.world.get::<Decision>(a).unwrap().active, Some(2));
    let mut hits = 0;
    let mut cues = 0;
    let mut footsteps = 0;
    let mut blends = 0;
    for _ in 0..80 {
        app.step()?;
        let player = app.world.get::<Player>(a).unwrap();
        let sample = player.sample(app.world.get::<Animator>(a).unwrap(), step);
        if sample.target == "Cast" && sample.blend > 0. {
            assert!(sample.blend < 1.);
            blends += 1;
        }
        for event in app.world.current_events::<AnimationEvent>() {
            match *event {
                AnimationEvent::Cue {
                    entity,
                    state: Pose::Cast,
                } if entity == a => cues += 1,
                AnimationEvent::Step(entity) if entity == a => footsteps += 1,
                AnimationEvent::Changed {
                    entity,
                    to: Pose::Hurt,
                    ..
                } if entity == b => hits += 1,
                _ => {}
            }
        }
    }
    assert_eq!((hits, cues, blends), (1, 1, 4));
    assert!(footsteps > 0);
    assert_eq!(app.world.get::<Decision>(a).unwrap().active, Some(1));
    assert_eq!(app.world.get::<Vitals>(b).unwrap().health, 85);
    app.pause(true);
    let before = app.world.get::<Player>(a).unwrap().clone();
    app.advance(std::time::Duration::from_secs(4))?;
    assert_eq!(&before, app.world.get::<Player>(a).unwrap());
    Ok(())
}

#[test]
fn authored_graphs_validate_links_and_preserve_order() {
    use crate::{animation::*, brain::*, graph::*};
    let mut graph = Graph::from_rules(&Brain::default());
    let plan = graph.compile(Domain::Behavior).unwrap();
    assert_eq!(
        plan.choose(|c| c == Condition::Always, |_| true),
        Some((7, Task::Seek))
    );
    assert_eq!(plan.choose(|_| true, |_| true), Some((3, Task::Cast)));
    graph.wires.swap(0, 2);
    assert_eq!(
        graph
            .compile(Domain::Behavior)
            .unwrap()
            .choose(|_| true, |_| true),
        Some((5, Task::Wait))
    );
    let before = graph.clone();
    for (from, to) in [(2, 1), (1, 1), (1, 2), (3, 4), (2, 100)] {
        assert!(
            graph
                .connect(
                    Domain::Behavior,
                    Wire {
                        from,
                        to,
                        ..Default::default()
                    }
                )
                .is_err()
        );
        assert_eq!(graph, before);
    }
    graph.remove(2).unwrap();
    assert!(graph.wires.iter().all(|w| w.from != 2 && w.to != 2));
    let anim = Graph::from_animator(&Animator::default());
    anim.validate(Domain::Motion).unwrap();
    assert_eq!(anim.transition(1, Pose::Hurt, 0).unwrap().to, 4);
    assert_eq!(anim.transition(4, Pose::Idle, 0).unwrap().to, 1);
}
#[test]
fn edited_state_edges_change_playback_and_survive_checkpoint()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{animation::*, graph::*, transform::LocalTransform};
    let mut graph = Graph::from_animator(&Animator::default());
    graph.wires = vec![
        Wire {
            from: 1,
            to: 3,
            guard: Guard::After(2),
            blend: 4,
            ..Default::default()
        },
        Wire {
            from: 3,
            to: 1,
            guard: Guard::After(5),
            blend: 2,
            ..Default::default()
        },
    ];
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let id = app.world.spawn((
        LocalTransform::default(),
        Animator::default(),
        MotionGraph { graph },
    ));
    app.add_plugin(AnimatorPlugin)?;
    for _ in 0..6 {
        app.step()?;
    }
    let w = &app.world;
    let player = w.get::<Player>(id).unwrap();
    assert_eq!(player.node, 3);
    let sample = player.sample_graph(
        w.get::<Animator>(id).unwrap(),
        w.get::<MotionGraph>(id),
        app.time().delta,
    );
    assert_eq!(
        (sample.source, sample.target, sample.blend),
        ("Idle", "Cast", 0.5)
    );
    let mut reg = xrack_ecs::Registry::default();
    reg.register::<Player>("player")?;
    reg.register::<MotionGraph>("motion")?;
    let mut target = World::new();
    let e = target.spawn(());
    reg.apply(&mut target, e, &reg.capture_checked(w, id)?)?;
    assert_eq!(target.get::<Player>(e), Some(player));
    assert_eq!(target.get::<MotionGraph>(e), w.get::<MotionGraph>(id));
    Ok(())
}
#[test]
fn chained_skill_preflights_all_effects_and_charges_once() -> Result<(), GameError> {
    use crate::{combat::*, transform::LocalTransform};
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let extra = SkillEffect {
        stat: "ward".into(),
        percent: 50,
        strength: 4,
        ..Default::default()
    };
    let source = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(0., 0., 0.),
        EffectChain {
            effects: vec![extra],
        },
    ));
    let target = app
        .world
        .spawn((Attributes::default(), LocalTransform::at(1., 0., 0.)));
    app.add_plugin(CombatPlugin)?;
    app.propagate();
    let w = &mut app.world;
    let before = w.revision();
    assert!(cast(w, source, target, &Skill::default()).is_err());
    assert_eq!(before, w.revision());
    w.insert(
        source,
        StatSheet {
            values: vec![Stat {
                name: "ward".into(),
                base: 20,
                bonus: 4,
                percent: 50,
            }],
        },
    )
    .unwrap();
    cast(w, source, target, &Skill::default()).unwrap();
    let hero = w.get::<Vitals>(source).unwrap();
    assert_eq!((hero.mana, hero.cooldown, hero.shield.amount), (92, 45, 22));
    assert_eq!(w.get::<Vitals>(target).unwrap().health, 85);
    assert_eq!(w.current_events::<CombatEvent>().len(), 2);
    Ok(())
}

#[test]
fn spawn_pool_recycles_storage_and_restores_the_live_roster()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{combat::Attributes, map::WorldMap, save::SceneSave, spawn::*};
    use xrack_ecs::{Reflect, Registry, Resource};
    #[derive(Resource, Reflect, Default)]
    struct Score(u32);
    let mut reg = Registry::default();
    reg.register::<Attributes>("attributes")?;
    reg.register::<Spawned>("spawned")?;
    let mut source = WorldMap::new([10, 10], [32, 32])?;
    let first = source.place("unit", [20, 20])?;
    source.set_components(first, [("attributes".into(), Default::default())].into())?;
    let mut map = source.clone();
    let (mut world, mut layer) = map.instantiate_world(&reg)?;
    let mut pool = SpawnPool::new(1);
    let (a, id) = pool.spawn(&mut world, &mut layer, &mut map, &reg, first, [42, 42])?;
    assert!(
        pool.spawn(&mut world, &mut layer, &mut map, &reg, first, [48, 48])
            .is_err()
    );
    world.get_mut::<Attributes>(id).unwrap().power = 100;
    pool.retire(&mut world, &mut layer, &mut map, &reg, a)?;
    let (b, new) = pool.spawn(&mut world, &mut layer, &mut map, &reg, first, [78, 80])?;
    assert_eq!(pool.reused(), 1);
    assert_ne!(id, new);
    assert_ne!(a, b);
    assert!(!world.contains(id));
    assert_eq!(world.get::<Attributes>(new).unwrap().power, 5);
    world.insert_resource(Score(87));
    let time = FixedTime {
        tick: 78,
        delta: std::time::Duration::from_millis(20),
    };
    let mut save = SceneSave::capture_live(&source, &map, &layer, &world, &reg, time)?;
    save.capture_resource::<Score>(&world, "score")?;
    let mut restored = SceneSave::decode(&save.encode()?)?.restore(&source, &reg)?;
    assert!(restored.restore_resource::<Score>("score")?);
    assert_eq!(restored.world.resource::<Score>().unwrap().0, 87);
    assert!(restored.layer.entity(a).is_none());
    let live = restored.layer.entity(b).unwrap();
    assert_ne!(live, new);
    assert_eq!(
        restored.world.get::<Spawned>(live).unwrap().prototype,
        first
    );
    Ok(())
}

#[test]
fn equipment_loot_and_feedback_share_the_combat_tick() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        combat::*,
        effects::{Cue, Feedback, FeedbackEvent, FeedbackPlugin, Trigger},
        inventory::*,
        transform::LocalTransform,
    };
    let dt = std::time::Duration::from_millis(20);
    let mut app = GameApp::new(dt)?;
    let mut bag = Inventory::default();
    bag.grant(
        Item {
            slot: 1,
            power: 10,
            ..Default::default()
        },
        1,
    )
    .unwrap();
    bag.equip(1, true).unwrap();
    let actor = app
        .world
        .spawn((LocalTransform::default(), Attributes::default(), bag));
    let target = app.world.spawn((
        LocalTransform::at(1., 0., 0.),
        Attributes {
            health: 25,
            ..Default::default()
        },
        LootTable {
            seed: 77,
            entries: vec![DropEntry {
                item: Item {
                    id: 7,
                    limit: 3,
                    ..Default::default()
                },
                count: 2,
                weight: 1,
            }],
        },
        Feedback {
            cues: vec![Cue {
                trigger: Trigger::Defeat,
                sound: 4,
                particles: 8,
            }],
        },
    ));
    use crate::{
        activity::{ActivityPlugin, Facts},
        objectives::{Objective, QuestAdvanced, QuestLog, QuestStage},
    };
    app.world
        .insert(
            actor,
            QuestLog {
                stages: vec![
                    QuestStage {
                        objective: Objective::Collect(7),
                        target: 2,
                        fact: "gate".into(),
                        award: 1,
                    },
                    QuestStage {
                        objective: Objective::Defeat,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();
    app.add_plugin(ActivityPlugin)?;
    app.add_plugin(CombatPlugin)?.add_plugin(FeedbackPlugin)?;
    app.propagate();
    app.schedule.system(
        "test.cast",
        &[],
        xrack_ecs::System::write(move |world, _| {
            let _ = cast(world, actor, target, &Skill::default());
        }),
    );
    app.step()?;
    assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 0);
    assert_eq!(app.world.get::<Inventory>(actor).unwrap().count(7), 2);
    assert_eq!(app.world.current_events::<LootEvent>().len(), 1);
    let cues = app.world.current_events::<FeedbackEvent>();
    assert_eq!(app.world.resource::<Facts>().unwrap().value("gate"), 1);
    assert_eq!(app.world.current_events::<QuestAdvanced>().len(), 1);
    assert_eq!(app.world.get::<QuestLog>(actor).unwrap().stage, 1);
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].position, [1., 0., 0.]);
    assert_eq!(cues[0].cue.particles, 8);
    assert_eq!(cues[0].tick, 1);
    app.step()?;
    assert!(app.world.current_events::<FeedbackEvent>().is_empty());
    assert!(app.world.current_events::<LootEvent>().is_empty());
    assert!(app.world.current_events::<QuestAdvanced>().is_empty());
    assert_eq!(app.world.resource::<Facts>().unwrap().value("gate"), 1);
    Ok(())
}

#[test]
fn camera_sweep_retracts_and_recovers_without_clipping_the_owner() -> Result<(), GameError> {
    use crate::{physics::*, transform::LocalTransform};
    let dt = std::time::Duration::from_millis(20);
    let mut app = GameApp::with_host(dt, PhysicsBridge::new(Vector3D::default(), dt)?)?;
    let target = app.world.spawn((
        LocalTransform::default(),
        Body::new(BodyMode::Fixed, Shape::Sphere(0.4)),
        FollowCamera {
            focus_height: 0.,
            offset: [0., 0., -4.],
            ..Default::default()
        },
    ));
    let wall = app.world.spawn((
        LocalTransform::at(0., 0., -2.),
        Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(5., 5., 0.2))),
    ));
    app.step()?;
    let blocked = app
        .host
        .follow_camera(&app.world, target, Some(4.), dt)
        .unwrap();
    assert!(
        blocked.blocked && (1.5..2.).contains(&blocked.distance),
        "{blocked:?}"
    );
    app.world.despawn(wall);
    app.step()?;
    let clear = app
        .host
        .follow_camera(&app.world, target, Some(blocked.distance), dt)
        .unwrap();
    assert!(!clear.blocked && clear.distance > blocked.distance && clear.distance < 4.);
    Ok(())
}

#[test]
fn deferred_agent_keeps_moving_but_never_replays_a_cast() -> Result<(), GameError> {
    use crate::{brain::*, combat::*, map::Placement, transform::LocalTransform};
    let dt = std::time::Duration::from_millis(20);
    let mut app = GameApp::new(dt)?;
    let target = app.world.spawn((
        Placement {
            id: 2,
            kind: "target".into(),
            at: [0, 0],
        },
        LocalTransform::at(3., 0., 0.),
        Attributes::default(),
    ));
    let actor = app.world.spawn((
        Placement {
            id: 1,
            kind: "actor".into(),
            at: [0, 0],
        },
        LocalTransform::default(),
        Attributes::default(),
        Blackboard {
            flags: 1,
            interval: 3,
        },
        Brain {
            rules: vec![
                Rule::new(Condition::Remembered(0), Task::Cast),
                Rule::new(Condition::Always, Task::Seek),
            ],
            ..Default::default()
        },
        Skill {
            cooldown: 0,
            cost: 0,
            target: xrack_ecs::EntityRef::new(2),
            ..Default::default()
        },
    ));
    app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
    app.step()?;
    let health = app.world.get::<Vitals>(target).unwrap().health;
    assert!(health < 100);
    assert!(
        app.world
            .get_mut::<Blackboard>(actor)
            .unwrap()
            .set(0, false)
    );
    for _ in 0..2 {
        app.step()?;
    }
    assert_eq!(app.world.get::<Vitals>(target).unwrap().health, health);
    app.step()?;
    let x = app.world.get::<LocalTransform>(actor).unwrap().0.origin().x;
    app.step()?;
    assert!(x > 0. && app.world.get::<LocalTransform>(actor).unwrap().0.origin().x > x);
    Ok(())
}

#[test]
fn partitioned_brain_casts_only_on_a_granted_step() -> Result<(), GameError> {
    use crate::{
        brain::*,
        combat::*,
        partition::{PersistentId, SimStep, SimulationTier},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let actor = app.world.spawn((
        PersistentId(9),
        LocalTransform::default(),
        Attributes::default(),
        Blackboard {
            flags: 0,
            interval: 0,
        },
        Brain {
            rules: vec![Rule::new(Condition::Always, Task::Cast)],
            ..Default::default()
        },
        Skill {
            kind: SkillKind::Heal,
            cooldown: 0,
            cost: 1,
            ..Default::default()
        },
    ));
    app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
    app.step()?;
    assert!(app.world.current_events::<SkillActivation>().is_empty());
    app.world
        .insert(
            actor,
            SimStep {
                tier: SimulationTier::Reduced,
                tick: 2,
                elapsed: 2,
            },
        )
        .unwrap();
    app.step()?;
    assert_eq!(app.world.current_events::<SkillActivation>().len(), 1);
    app.step()?;
    assert!(app.world.current_events::<SkillActivation>().is_empty());
    Ok(())
}

#[test]
fn shared_skills_keep_local_target_and_cost_and_invalidate_stale_owners() -> Result<(), GameError> {
    use crate::{combat::*, map::Placement, transform::LocalTransform};
    use xrack_ecs::EntityRef;
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let def = app.world.spawn((
        Placement {
            id: 1,
            kind: "source".into(),
            at: [0, 0],
        },
        Skill {
            cost: 90,
            strength: 12,
            cooldown: 10,
            ..Default::default()
        },
        EffectChain {
            effects: vec![SkillEffect::default()],
        },
    ));
    let actor = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(0., 0., 0.),
        Skill {
            target: EntityRef::new(7),
            cost: 3,
            ..Default::default()
        },
        SkillLink {
            source: EntityRef::new(1),
            local_cost: true,
            ..Default::default()
        },
    ));
    let other = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(1., 0., 0.),
        Skill::default(),
        SkillLink {
            source: EntityRef::new(1),
            ..Default::default()
        },
    ));
    app.add_plugin(CombatPlugin)?;
    app.propagate();
    let world = &mut app.world;
    assert_eq!(equipped_skill(world, other).unwrap().cost, 90);
    world.get_mut::<Skill>(def).unwrap().strength = 21;
    let resolved = equipped_skill(world, actor).unwrap();
    assert_eq!((resolved.strength, resolved.target.id()), (21, Some(7)));
    let local = *world.get::<Skill>(actor).unwrap();
    cast(world, actor, other, &local).unwrap();
    let v = world.get::<Vitals>(actor).unwrap();
    assert_eq!((v.mana, v.cooldown, v.shield.amount), (97, 10, 5));
    assert_eq!(world.get::<Vitals>(other).unwrap().health, 76);
    world.despawn(def);
    assert_eq!(
        check(world, actor, other, &local),
        Err(Rejected::InvalidSkillSource)
    );
    assert_eq!(world.get::<Vitals>(actor).unwrap().mana, 97);
    Ok(())
}

#[test]
fn timed_feedback_and_mixer_rewind_follow_simulation_time() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::{
        animation::{Animator, AnimatorPlugin},
        content::mix::{Mixer, Voice},
        effects::*,
        transform::LocalTransform,
    };
    use std::time::Duration;
    let step = Duration::from_millis(20);
    let mut app = GameApp::new(step)?;
    app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        Animator::default(),
        CueTrack {
            markers: vec![
                MotionCue {
                    frame: 2,
                    period: 3,
                    sound: 4,
                    particles: 9,
                    ..Default::default()
                },
                MotionCue {
                    frame: 3,
                    sound: 5,
                    ..Default::default()
                },
            ],
        },
    ));
    app.add_plugin(AnimatorPlugin)?.add_plugin(FeedbackPlugin)?;
    let mut mixer = Mixer::new(48000, 1, 8)?;
    let mut cues = vec![];
    for _ in 0..7 {
        app.step()?;
        for event in app.world.current_events::<FeedbackEvent>() {
            cues.push((event.tick, event.cue.sound));
            mixer.enqueue_feedback(
                event.tick,
                event,
                step,
                Voice {
                    mono: vec![0.5; 800].into(),
                    position: [0.; 3],
                    gain: 1.,
                    radius: 3.,
                    obstruction: 0.,
                    bus: 0,
                    repeat: true,
                },
            )?;
        }
    }
    assert_eq!(cues, [(2, 4), (3, 5), (5, 4)]);
    let mut audio = vec![[1.; 2]; 4096];
    mixer.set_paused(true);
    mixer.render([0.; 3], [1., 0., 0.], &mut audio)?;
    assert!(audio.iter().all(|p| *p == [0.; 2]));
    assert_eq!(mixer.cursor(), 0);
    mixer.set_paused(false);
    mixer.render([0.; 3], [1., 0., 0.], &mut audio)?;
    assert!(audio.iter().any(|p| p[0] > 0.));
    assert!(mixer.rewind(2, Duration::ZERO).is_err());
    assert_eq!(mixer.cursor(), 4096);
    mixer.rewind(2, step)?;
    assert_eq!(mixer.cursor(), 1920);
    mixer.render([0.; 3], [1., 0., 0.], &mut audio)?;
    assert!(audio.iter().all(|p| *p == [0.; 2]));
    Ok(())
}

#[test]
fn simultaneous_character_snapshot_matches_serial_and_falls_back_for_dynamics() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use xrack_runtime::{CharacterJob, PhysicsWorld3D, Point3D, Vector3D};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn dispatch(jobs: Vec<CharacterJob>, run: fn(&mut CharacterJob)) -> Vec<CharacterJob> {
        CALLS.fetch_add(1, Ordering::Relaxed);
        xrack_ecs::run_batch(jobs, run)
    }
    let make = || {
        let w = PhysicsWorld3D::new(Vector3D::new(0., -9.81, 0.), 0.02);
        assert!(
            w.add_box(
                Point3D::new(0., -0.5, 0.),
                Vector3D::new(48., 1., 48.),
                0.,
                0.5,
                0.
            ) > 0
        );
        let ids = (0..128)
            .map(|i| {
                let id = w.add_character(
                    Point3D::new((i % 16) as f64 * 2. - 15., 1., (i / 16) as f64 * 2. - 8.),
                    0.32,
                    1.12,
                );
                assert!(id > 0);
                assert!(w.set_character_movement(id, Vector3D::new(1., 0., 0.)));
                id
            })
            .collect::<Vec<_>>();
        (w, ids)
    };
    let (a, ids) = make();
    let (b, other) = make();
    let (c, limited) = make();
    let calls = std::cell::Cell::new(0);
    let limit = std::num::NonZeroUsize::new(3).unwrap();
    let bounded = |jobs, run| {
        calls.set(calls.get() + 1);
        xrack_ecs::run_batch_with_limit(jobs, limit, run)
    };
    for frame in 0..20 {
        if frame == 11 {
            assert!(a.jump_character(ids[5], 4.));
            assert!(b.jump_character(other[5], 4.));
            assert!(c.jump_character(limited[5], 4.));
        }
        assert!(a.step());
        assert!(b.step_with(Some(dispatch)));
        assert!(c.step_with_character_jobs(bounded));
        for ((&x, &y), &z) in ids.iter().zip(&other).zip(&limited) {
            assert_eq!(b.position(y), c.position(z));
            assert_eq!(b.character_state(y), c.character_state(z));
            assert_eq!(b.character_support(y), c.character_support(z));
            assert_eq!(a.position(x), b.position(y));
            assert_eq!(a.character_grounded(x), b.character_grounded(y));
        }
    }
    assert_eq!(CALLS.load(Ordering::Relaxed), 20);
    assert_eq!(calls.get(), 20);
    assert!(c.set_character_hit_reports(limited[0], true));
    assert!(c.step_with_character_jobs(bounded));
    assert_eq!(calls.get(), 20);
    assert!(b.set_character_hit_reports(other[0], true));
    assert!(b.step_with(Some(dispatch)));
    assert!(b.set_character_hit_reports(other[0], false));
    assert!(b.add_sphere(Point3D::new(0., 3., 0.), 0.15, 1., 0.5, 0.) > 0);
    assert!(b.step_with(Some(dispatch)));
    assert_eq!(CALLS.load(Ordering::Relaxed), 20);
}

#[test]
fn policies_equipment_and_status_stacks_preflight_as_one_cast()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        combat::*,
        inventory::*,
        rules::{AbilityPolicy, Grant, Stack as Mode, Tag, Tags},
        transform::LocalTransform,
    };
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let mut tags = Tags::default();
    let power = Tag::new("power")?;
    let aura = Tag::new("power.fire")?;
    for _ in 0..2 {
        tags.grant(
            &Grant {
                tag: aura.clone(),
                ticks: 2,
                stacking: Mode::Accumulate(2),
            },
            0,
        )?;
    }
    let mut bag = Inventory::default();
    bag.grant(
        Item {
            id: 7,
            slot: 1,
            power: 4,
            ..Default::default()
        },
        1,
    )
    .unwrap();
    bag.equip(7, true).unwrap();
    let actor = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(0., 0., 0.),
        bag,
        tags,
        Modifiers {
            entries: vec![
                Modifier {
                    attribute: Attribute::Power,
                    tag: Some(power.clone()),
                    equipped: 7,
                    flat: 3,
                    percent: 10,
                    ..Default::default()
                },
                Modifier {
                    attribute: Attribute::Cost,
                    flat: -5,
                    ..Default::default()
                },
            ],
        },
        AbilityPolicy {
            required: vec![power.clone()],
            immune: vec![Tag::new("immune")?],
            apply: vec![Grant {
                tag: Tag::new("debuff.chill")?,
                ticks: 3,
                ..Default::default()
            }],
            ..Default::default()
        },
    ));
    let mut guard = Tags::default();
    guard.set(Tag::new("immune.ice")?, true);
    let target = app
        .world
        .spawn((Attributes::default(), guard, LocalTransform::at(1., 0., 0.)));
    app.add_plugin(CombatPlugin)?;
    app.propagate();
    let skill = Skill {
        cost: 9,
        strength: 10,
        cooldown: 0,
        ..Default::default()
    };
    let before = app.world.revision();
    assert!(cast(&mut app.world, actor, target, &skill).is_err());
    assert_eq!(before, app.world.revision());
    app.world
        .get_mut::<Tags>(target)
        .unwrap()
        .set(Tag::new("immune.ice")?, false);
    cast(&mut app.world, actor, target, &skill).unwrap();
    // ((5 base + 4 item + 2 * 3 bonus) * 120%) + 10 strength - 2 armor.
    assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 74);
    assert_eq!(app.world.get::<Vitals>(actor).unwrap().mana, 96);
    assert_eq!(
        app.world
            .get::<Tags>(target)
            .unwrap()
            .count(&Tag::new("debuff")?, 1),
        1
    );
    app.world
        .get_mut::<Inventory>(actor)
        .unwrap()
        .equip(7, false)
        .unwrap();
    assert_eq!(modified(&app.world, actor, Attribute::Power, "", 5), 5);
    app.step()?;
    app.step()?;
    assert!(check(&app.world, actor, target, &skill).is_err());
    assert_eq!(app.world.get::<Tags>(actor).unwrap().count(&power, 2), 0);
    Ok(())
}

#[test]
fn windup_can_be_interrupted_and_rechecks_target_before_spending() -> Result<(), GameError> {
    use crate::{brain::*, combat::*, map::Placement, transform::LocalTransform};
    use xrack_ecs::EntityRef;
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    let caster = app.world.spawn((
        Attributes::default(),
        LocalTransform::at(0., 0., 0.),
        Skill {
            cost: 8,
            ..Default::default()
        },
        CastTiming {
            windup: 2,
            ..Default::default()
        },
    ));
    let target = app.world.spawn((
        Placement {
            id: 9,
            at: [0, 0],
            kind: "enemy".into(),
        },
        Attributes::default(),
        LocalTransform::at(1., 0., 0.),
    ));
    app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
    app.propagate();
    let order = CastOrder {
        target: EntityRef::new(9),
    };
    assert!(app.world.insert(caster, order.clone()).is_ok());
    app.step()?;
    assert!(app.world.has::<PendingCast>(caster));
    assert_eq!(app.world.current_events::<CastStarted>().len(), 1);
    app.world.get_mut::<Vitals>(caster).unwrap().health -= 1;
    app.step()?;
    assert_eq!(app.world.current_events::<CastInterrupted>().len(), 1);
    assert_eq!(app.world.get::<Vitals>(caster).unwrap().mana, 100);
    assert!(app.world.insert(caster, order).is_ok());
    app.step()?;
    app.step()?;
    app.world.despawn(target);
    app.step()?;
    assert!(!app.world.has::<PendingCast>(caster));
    assert_eq!(app.world.get::<Vitals>(caster).unwrap().cooldown, 0);
    assert!(app.world.current_events::<SkillActivation>().is_empty());
    Ok(())
}

#[test]
fn boarding_and_blocked_exit_preserve_the_reserved_seat() -> Result<(), GameError> {
    use crate::{map::Placement, physics::*, transform::LocalTransform};
    use xrack_runtime::Vector3D;
    let step = std::time::Duration::from_millis(20);
    let mut app = GameApp::with_host(step, PhysicsBridge::new(Vector3D::default(), step)?)?;
    let car = app.world.spawn((
        Placement {
            id: 3,
            at: [0, 0],
            kind: "truck".into(),
        },
        LocalTransform::at(0., 1., 0.),
        Body::new(
            BodyMode::Dynamic { mass: 1000. },
            Shape::Box(Vector3D::new(2., 0.5, 4.)),
        ),
        Vehicle::default(),
        Cabin {
            seats: vec![
                Seat::default(),
                Seat {
                    center: [0.5, 0.6, 0.],
                    ..Default::default()
                },
            ],
        },
    ));
    let driver = app
        .world
        .spawn((LocalTransform::at(-2., 1., 0.), CharacterMotor::default()));
    let passenger = app
        .world
        .spawn((LocalTransform::at(-3., 1., 0.), CharacterMotor::default()));
    let wall = app.world.spawn((
        LocalTransform::at(1.8, 1.7, 0.),
        Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(0.5, 3., 2.))),
    ));
    app.step()?;
    assert!(app.host.board(&mut app.world, driver, car, 0, 0.1).is_err());
    app.host.board(&mut app.world, driver, car, 0, 4.)?;
    assert!(
        app.host
            .board(&mut app.world, passenger, car, 0, 4.)
            .is_err()
    );
    app.step()?;
    assert_eq!(app.host.body_count(), 3);
    app.host.board(&mut app.world, passenger, car, 1, 5.)?;
    assert!(PhysicsBridge::drive(&mut app.world, passenger, 1., 0., 0.).is_err());
    assert!(PhysicsBridge::drive(&mut app.world, driver, 1., f64::NAN, 0.).is_err());
    PhysicsBridge::drive(&mut app.world, driver, 0.6, 0.2, 0.)?;
    assert_eq!(app.world.get::<Vehicle>(car).unwrap().throttle, 0.6);
    assert!(app.host.dismount(&mut app.world, driver).is_err());
    assert!(app.world.has::<Rider>(driver));
    app.world.despawn(wall);
    app.step()?;
    app.host.dismount(&mut app.world, driver)?;
    app.step()?;
    assert!(!app.world.has::<Rider>(driver));
    assert!(app.world.has::<Grounding>(driver));
    assert_eq!(app.host.body_count(), 2);
    let vehicle = app.world.get::<Vehicle>(car).unwrap();
    assert_eq!((vehicle.throttle, vehicle.brake), (0., 1.));
    assert!(PhysicsBridge::drive(&mut app.world, driver, 0.5, 0., 0.).is_err());
    app.world.despawn(car);
    app.step()?;
    assert!(!app.world.has::<Rider>(passenger));
    app.step()?;
    assert!(app.world.has::<Grounding>(passenger));
    Ok(())
}

#[test]
fn animation_plugin_batches_frames_but_preserves_paused_rows() -> Result<(), GameError> {
    let mut app = GameApp::new(std::time::Duration::from_millis(20))?;
    app.add_plugin(AnimationPlugin)?;
    app.schedule.set_execution(xrack_ecs::Execution::Parallel);
    app.schedule.set_profiling(true);
    for n in 0..10000 {
        app.world.spawn((
            AnimationState::new("walk"),
            Playback {
                clip: "walk",
                paused: n % 3 == 0,
            },
        ));
    }
    let before = app.world.revision();
    xrack_ecs::ComputeBudget::new(std::num::NonZeroUsize::MAX).run(|| app.step())?;
    let timing = app
        .schedule
        .timings()
        .iter()
        .find(|s| s.name == "xrack.animation")
        .unwrap();
    assert_eq!(timing.rows, Some(10000));
    if xrack_ecs::warm_up_row_pool() > 1 {
        assert!(timing.row_batches > 1);
    }
    assert_eq!(app.world.changed::<AnimationState>(before).count(), 6666);
    for (_, state, playback) in app.world.join::<AnimationState, Playback>() {
        assert_eq!(state.frame, u32::from(!playback.paused));
    }
    Ok(())
}

#[test]
fn cross_thread_deltas_reject_gaps_and_recover_after_overflow() {
    let mut world = World::new();
    let ids: Vec<_> = (0..320)
        .map(|_| {
            world.spawn((
                Instance3D {
                    prefab: 1u8,
                    transform: Transform3D::IDENTITY,
                },
                AnimationState::new("walk"),
            ))
        })
        .collect();
    let mut bridge = SceneBridge::default();
    bridge.register(1u8, Rc::new(Prefab3D::new(())));
    let initial = SceneDelta::extract(&world, None);
    assert_eq!(bridge.sync_delta(&initial).unwrap().spawned, ids.len());
    world.remove::<AnimationState>(ids[0]);
    let skipped = SceneDelta::<u8>::extract(&world, bridge.revision());
    assert!(!skipped.is_full());
    assert_eq!(skipped.rows().len(), 1);
    world.despawn(ids[1]);
    let late = SceneDelta::<u8>::extract(&world, Some(skipped.revision()));
    assert!(bridge.sync_delta(&late).is_none());
    assert!(bridge.node(ids[1]).is_some());
    let delta = SceneDelta::extract(&world, bridge.revision());
    assert_eq!(delta.removed(), [ids[1]]);
    assert_eq!(bridge.sync_delta(&delta).unwrap().removed, 1);
    assert!(bridge.animation(ids[0]).is_none());
    for &id in &ids[3..] {
        world.despawn(id);
    }
    let snapshot = SceneDelta::<u8>::extract(&world, bridge.revision());
    assert!(snapshot.is_full());
    assert_eq!(bridge.sync_delta(&snapshot).unwrap().removed, 317);
    assert!(bridge.node(ids[2]).is_some());
    let mut view = crate::spatial::SceneIndex::<u8>::new(&world, 8.);
    world.despawn(ids[2]);
    assert_eq!(view.view(&world, [-1.; 2], [1.; 2]).rows().len(), 1);
}
