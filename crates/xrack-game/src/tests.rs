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
