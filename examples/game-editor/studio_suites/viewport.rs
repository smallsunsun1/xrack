use super::*;

#[test]
fn orbit_and_pan_keep_gizmo_alignment_and_do_not_edit_the_document()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("camera-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("save");
    ui.click("model");
    ui.click("camera-tools");
    let authored = ui.component().get_indirect_mode();
    for expected in [1, 2, 3, 4, 0] {
        ui.click("viewport-quality");
        assert_eq!(ui.component().get_preview_quality(), expected);
        assert_eq!(ui.component().get_indirect_mode(), authored);
        assert!(!ui.component().get_dirty());
    }
    ui.click("orbit");
    drag(&mut ui, [555., 360.], [650., 321.])?;
    assert!(ui.component().get_eye_x().abs() > 1.);
    ui.click("near");
    assert!(ui.component().get_view_height() < 26.);
    ui.click("pan");
    drag(&mut ui, [510., 323.], [580., 343.])?;
    assert!(ui.component().get_aim_x().abs() > 0.1);
    ui.click("focus-actor");
    assert!(!ui.component().get_dirty());
    let center = [
        ui.component().get_axis_x() + 240.,
        ui.component().get_axis_y() + 130.,
    ];
    assert_eq!(center, [600., 370.]);
    let handle = ui.component().get_axes()[0].clone();
    let start = [
        (center[0] + handle.dx) as f32,
        (center[1] + handle.dy) as f32,
    ];
    let end = [
        (center[0] + 2. * handle.dx) as f32,
        (center[1] + 2. * handle.dy) as f32,
    ];
    let old = ui.component().get_points()[0].clone();
    drag(&mut ui, start, end)?;
    let point = ui.component().get_points()[0].clone();
    assert!(point.x > old.x);
    assert_eq!(point.z, old.z);
    ui.click("undo");
    let y = ui.component().get_axes()[1].clone();
    drag(
        &mut ui,
        [600., (370. + y.dy) as f32],
        [600., (370. + y.dy - 35.) as f32],
    )?;
    assert!(ui.component().get_points()[0].base_y > old.base_y);
    ui.click("reset-view");
    assert_eq!(ui.component().get_view_height(), 26.);
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn regional_marquee_deduplicates_descendants_and_restores_history()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("marquee-{}.xrscene", std::process::id()));
    let (mut ui, _scope) = studio::open(&path, &[])?;
    let all = ui.get_points();
    ui.invoke_send("rectangle".into(), 0., 0., 720., 480.);
    assert_eq!(ui.get_selected_count(), all.len() as i64);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    let next = ui.get_points();
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let delta = next[0].x - all[0].x;
    assert!(delta > 0.);
    for (old, new) in all.iter().zip(next) {
        assert!(((new.x - old.x) - delta).abs() < 1e-6);
    }
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].x, all[0].x);
    ui.invoke_action("cell-focus".into());
    assert!(ui.get_isolated() && ui.get_points().len() < all.len());
    let distant: usize = ui.get_distant().iter().map(|g| g.count as usize).sum();
    assert_eq!(ui.get_points().len() + distant, all.len());
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), all.len());
    ui.invoke_send("align".into(), 1., 0., 0., 0.);
    ui.invoke_action("projection".into());
    assert!(ui.get_perspective());
    assert!(ui.get_camera_fov() > 1.);
    ui.invoke_action("projection".into());
    assert!(!ui.get_perspective());
    Ok(())
}

#[test]
fn drag_hierarchy_to_reparent_and_reject_cycles() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("tree-drag-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let parent = |app: &Studio| app.get_tree().iter().find(|p| p.key == 2).unwrap().parent;
    assert_eq!(parent(ui.component()), -1);
    drag_payload(&mut ui, [75., 176.], [75., 144.]);
    assert_eq!(parent(ui.component()), 1, "{}", ui.component().get_notice());
    drag_payload(&mut ui, [75., 144.], [75., 176.]);
    assert!(ui.component().get_failed());
    assert_eq!(parent(ui.component()), 1);
    ui.click("undo");
    assert_eq!(parent(ui.component()), -1);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn indexed_viewport_keeps_the_outliner_and_picks_the_nearest_collider()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
    };
    let dir = tempfile::tempdir()?;
    let level = dir.path().join("large.xrscene");
    let mut scene = WorldMap::new_scene()?;
    let profile = studio::GameProfile::new()?;
    for p in [[0., 0., 0.], [0., 3.6, 3.]] {
        let id = scene.place_3d("target", None, SceneTransform::at(p))?;
        let mut data = scene.scene.components(id).unwrap().clone();
        profile.attach_data(&mut data, "Collider")?;
        scene.set_components(id, data)?;
    }
    let ids = scene.place_many_3d((0..4100).map(|n| {
        (
            "marker",
            None,
            SceneTransform::at([1500. + f64::from(n) * 75., 0., 0.]),
        )
    }))?;
    MapFile::new(&level).save(&scene)?;
    let (mut app, _scope) = studio::open(&level, &[])?;
    assert!(app.get_preview());
    assert_eq!(app.get_tree().len(), 4102);
    assert_eq!(app.get_points().len(), 2);
    app.invoke_send("canvas".into(), 360., 240., 360., 240.);
    assert_eq!(app.get_focus_id(), 2, "{}", app.get_notice());
    let last = *ids.last().unwrap();
    app.invoke_send("select".into(), last.into(), 0., 0., 0.);
    app.invoke_action("camera-focus".into());
    let points = app.get_points();
    assert!(points.len() < 5);
    assert!(points.iter().any(|p| p.actor_key == i64::from(last)));
    assert!(!app.get_dirty());
    Ok(())
}

#[test]
fn new_spatial_level_accepts_distant_viewport_drops_and_exports_native_data()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("World.xrgame");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    assert!(path.is_file());
    assert!(!root.join("scene.tmj").exists());
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_preview());
    assert_eq!(app.get_axes_input().len(), 9);
    for (axis, text) in [("x", "2848.125"), ("z", "-3142.375")] {
        app.invoke_edit_transform(1, axis.into(), text.into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("camera-focus".into());
    app.invoke_send("drop".into(), 0., 0., 360., 240.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points().len(), 2);
    app.invoke_action("save".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let bytes = std::fs::read(&path)?;
    let source: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(source["format"], "xrack.scene");
    assert!(source.get("grid").is_none());
    assert!(source["objects"][1]["space"].get("point").is_none());
    let map = WorldMap::from_scene(&bytes)?;
    let node = map.transform3d(2)?.ok_or("Missing spatial drop")?;
    assert!((node.x - 2848.125).abs() < 1e-7 && (node.z + 3142.375).abs() < 1e-7);
    let report: serde_json::Value = serde_json::from_str(&studio::audit_scenes(&root)?)?;
    assert_eq!(
        report["scenes"]["scene"]["outside_map"],
        serde_json::json!([1, 2])
    );
    assert_eq!(
        report["scenes"]["scene"]["stale_anchors"],
        serde_json::json!([])
    );
    let exported = temp.path().join("exported");
    studio::build_project(&root, &exported, false)?;
    let published = WorldMap::from_scene(&std::fs::read(exported.join("scene.xrscene"))?)?;
    assert_eq!(published, map);
    assert_eq!(studio::check_project(&exported, 4)?, 4);
    Ok(())
}

#[test]
fn actor_labels_roundtrip_without_changing_gameplay_class() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("names-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "label".into(), "Player spawn".into());
    assert!(app.get_tree()[0].label.contains("Player spawn"));
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let doc = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    assert_eq!(doc.label(1), Some("Player spawn"));
    assert_eq!(doc.objects[0].kind, "spawn");
    studio::check_project(&root, 4)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn viewport_shortcuts_and_details_commit_through_controls() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("editor-controls-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let key = |app: &mut UiDriver<Studio>, name: &str| {
        let event = xrack_runtime::KeyEvent {
            key: name.to_owned(),
            ..Default::default()
        };
        app.dispatch_focus_key(&event, true);
        app.dispatch_focus_key(&event, false);
    };
    ui.click("move-tool");
    for (name, tool) in [("e", 1), ("r", 2), ("w", 0)] {
        key(&mut ui, name);
        assert_eq!(ui.component().get_tool(), tool, "key {name}");
    }
    key(&mut ui, "g");
    assert!(ui.component().get_clean_view());
    key(&mut ui, "F11");
    assert!(ui.component().get_immersive());
    key(&mut ui, "Escape");
    assert!(!ui.component().get_immersive());
    field(&mut ui, 0, "scalar");
    ui.fill_focused("317");
    field(&mut ui, 1, "scalar");
    assert_eq!(ui.component().get_axes_input()[0].value, "317");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    key(&mut ui, "F2");
    assert_eq!(ui.focused(), Some("actor-name"));
    key(&mut ui, "e");
    key(&mut ui, "h");
    assert_eq!(ui.component().get_tool(), 0);
    assert_eq!(ui.component().get_hidden_count(), 0);
    ui.fill_focused("Spawn A");
    field(&mut ui, 0, "scalar");
    assert!(ui.component().get_tree()[0].label.contains("Spawn A"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn view_deck_shares_selection_drag_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("deck-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let start = ui.component().get_points()[0].x;
    ui.click("quad-layout");
    assert!(ui.component().get_quad());
    let top = ui.component().get_projections()[0].clone();
    assert!((24.0..=48.0).contains(&top.step));
    let at = [600. + top.x as f32, 130. + top.y as f32];
    drag(&mut ui, at, [980., at[1]])?;
    assert_eq!(ui.component().get_points()[0].x, start);
    assert!(!ui.component().get_dirty());
    drag(&mut ui, at, [at[0] + 25., at[1]])?;
    assert!(
        ui.component().get_points()[0].x > start,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_active_view(), 1);
    let front = ui.component().get_projections()[1].clone();
    let at = [240. + front.x as f32, 370. + front.y as f32];
    drag(&mut ui, at, [at[0], at[1] - 19.])?;
    assert_eq!(
        ui.component().get_axes_input()[1].value,
        "2.058",
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert_eq!(ui.component().get_axes_input()[1].value, "0");
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, start);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn right_mouse_flight_and_release_never_edit_objects() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("fly-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_action("projection".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let mouse = |phase, at| PointerStep {
        device: PointerDevice::Mouse,
        contact: 1,
        button: ContactButton::Secondary,
        phase,
        at,
    };
    let key = xrack_runtime::KeyEvent {
        key: "w".into(),
        ..Default::default()
    };
    let eye = ui.component().get_eye_z();
    ui.dispatch_pointer_event(mouse(ContactPhase::Down, [580., 330.]))?;
    ui.dispatch_pointer_event(mouse(ContactPhase::Move, [621., 350.]))?;
    assert!((ui.component().get_eye_z() - eye).abs() < 1e-6);
    assert!(ui.component().get_aim_x().abs() > 0.1);
    ui.dispatch_focus_key(&key, true);
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(17));
    }
    let moved = ui.component().get_eye_z();
    assert!(moved < eye - 0.1, "movement {moved} vs {eye}");
    ui.dispatch_pointer_event(mouse(ContactPhase::Up, [621., 350.]))?;
    for _ in 0..3 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    assert_eq!(ui.component().get_eye_z(), moved);
    assert_eq!(ui.component().get_focus_id(), 1);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn local_handles_nudges_and_drag_share_the_yaw_basis() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("local-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "yaw".into(), "90".into());
    app.invoke_action("tools-open".into());
    let world = app.get_axes()[2].clone();
    let windows = app.secondary_windows().unwrap();
    let mut tools = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    tools.click("show-gizmo");
    tools.click("gizmo-local");
    tools.click("gizmo-fine");
    tools.click("gizmo-turn");
    tools.click("gizmo-size");
    assert!(app.get_local_axes() && app.get_fine_drag());
    assert_eq!(app.get_turn_unit(), 30);
    assert_eq!(app.get_size_unit(), 10);
    let local = app.get_axes()[0].clone();
    assert!((world.dx + local.dx).abs() < 0.01 && (world.dy + local.dy).abs() < 0.01);
    let original = app.get_points()[0].clone();
    tools.click("gizmo-grid");
    tools.click("gizmo-grid");
    tools.click("gizmo-snap");
    assert_eq!(app.get_grid_unit(), "2 px");
    tools.click("nudge-x");
    let moved = app.get_points()[0].clone();
    assert_eq!(original.x, moved.x);
    assert!(moved.z < original.z);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].z, original.z);
    drop((tools, windows, app, scope));
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    assert!(app.get_local_axes() && app.get_fine_drag());
    assert_eq!(app.get_grid_unit(), "2 px");
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn projected_rotation_ring_has_a_real_hit_arc_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("Ring.xrgame");
    projects::create(&dir, "empty")?;
    let (mut ui, _scope) = studio::open_project(&dir, false)?;
    ui.invoke_send("tool".into(), 1., 0., 0., 0.);
    assert!(ui.get_rotation_rings() && ui.get_axis_visible());
    let ring = &ui.get_axes()[1].line;
    let coords: Vec<_> = ring
        .split_whitespace()
        .filter_map(|s| s.trim_start_matches(['M', 'L']).parse::<f64>().ok())
        .collect();
    assert_eq!(coords.len(), 192);
    ui.invoke_send(
        "canvas".into(),
        coords[12],
        coords[13],
        coords[60],
        coords[61],
    );
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!((ui.get_points()[0].yaw.abs() - 90.).abs() < 0.2);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].yaw, 0.);
    Ok(())
}

#[test]
fn mesh_picking_ignores_empty_triangle_space_and_snaps_vertices()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
        view::OrbitRig,
    };
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("mesh.xrscene");
    let mesh = temp.path().join("panel.obj");
    std::fs::write(&mesh, "v -1 0 0\nv 1 0 0\nv -1 2 0\nf 1 2 3\n")?;
    let mut map = WorldMap::new_scene()?;
    map.place_3d("panel.obj", None, SceneTransform::default())?;
    map.place_3d("panel.obj", None, SceneTransform::at([4., 0., 0.]))?;
    MapFile::new(&path).save(&map)?;
    let (mut app, _scope) = studio::open(&path, &[mesh])?;
    assert!(app.get_points().iter().all(|row| row.file));
    app.invoke_action("tools-open".into());
    app.invoke_action("gizmo-vertices".into());
    assert!(app.get_vertex_snap());
    let camera = OrbitRig::default();
    let miss = camera.project([0.60, 1.2, 0.]);
    app.invoke_send("canvas".into(), miss[0], miss[1], miss[0], miss[1]);
    assert!(app.get_failed(), "An empty corner must not hit a triangle");
    let start = camera.project([-0.72, 0.02, 0.]);
    let end = camera.project([3.25, 0., 0.]);
    app.invoke_send("canvas".into(), start[0], start[1], end[0], end[1]);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        (app.get_points()[0].x - 4.).abs() < 1e-6,
        "{}",
        app.get_points()[0].x
    );
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, 0.);
    Ok(())
}

#[cfg(unix)]
#[test]
fn region_window_groups_actor_states_and_replaces_branches_with_undo_and_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::EditorPlugin;
    use xrack_game::graph::{MotionGraph, NodeKind, motion::MotionSet};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("Shared.xrgame");
    projects::create(&root, "arena")?;
    let (mut ui, scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("motion-region-open".into());
    assert!(ui.get_motion_regions_open(), "{}", ui.get_notice());
    assert_eq!(ui.get_motion_region_rows().len(), 1);
    assert_eq!(ui.get_motion_state_rows().len(), 5);
    for id in [2, 1] {
        ui.invoke_send("motion-region-toggle".into(), f64::from(id), 0., 0., 0.);
    }
    assert_eq!(ui.get_motion_group_entry(), 2);
    ui.set_motion_group_name("travel".into());
    let mut window = UiDriver::headless(
        ui.secondary_windows().unwrap()[0].mount().unwrap(),
        Size::new(772., 510.),
    );
    window.click("motion-group");
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_eq!(ui.get_motion_region_rows().len(), 2);
    assert_eq!(ui.get_motion_state_rows().len(), 2);
    let path = tmp.path().join("travel.xrmotion");
    ui.set_motion_file(path.to_string_lossy().into_owned());
    ui.invoke_action("motion-region-save".into());
    let mut saved = MotionSet::decode(&std::fs::read(&path)?)?;
    assert_eq!(saved.root, "travel");
    assert_eq!(saved.regions.len(), 1);
    assert_eq!(saved.regions["travel"].entry, 2);
    assert_eq!(saved.regions["travel"].states[1].clip, "Travel");
    saved.regions.get_mut("travel").unwrap().states[1].clip = "Cast".into();
    std::fs::write(&path, saved.encode()?)?;
    ui.invoke_action("motion-region-replace".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!(ui.get_motion_state_rows()[1].label.contains("Cast"));
    ui.invoke_action("undo".into());
    assert!(ui.get_motion_state_rows()[1].label.contains("Travel"));
    ui.invoke_action("redo".into());
    assert!(ui.get_motion_state_rows()[1].label.contains("Cast"));
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    drop((window, ui, scope));
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("motion-region-open".into());
    ui.invoke_send("motion-region-pick".into(), 1., 0., 0., 0.);
    assert!(ui.get_motion_region_path().ends_with("travel"));
    ui.invoke_action("animation-view".into());
    assert_eq!(
        ui.get_clips()[1],
        "Cast",
        "The panel must use the resolved state"
    );
    ui.invoke_send("tune".into(), 4., 1., 0., 0.);
    assert_eq!(ui.get_panel(), 6);
    assert_eq!(ui.get_state_clip(), "Cast");
    ui.invoke_action("graph-clip".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_ne!(ui.get_state_clip(), "Cast");
    assert!(ui.get_motion_state_rows()[1].label.ends_with(" *"));
    ui.invoke_action("undo".into());
    assert!(!ui.get_motion_state_rows()[1].label.ends_with(" *"));
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let graph = studio::play::read::<MotionGraph>(&map, 1, "MotionGraph").unwrap();
    assert!(
        matches!(&graph.graph.node(2).unwrap().kind, NodeKind::State {clip,..} if clip == "Cast")
    );
    assert_eq!(graph.graph.wires.len(), 20);
    drop((ui, _scope));
    let plugin =
        studio::ProcessPlugin::extension(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let model = tmp.path().join("static.stl");
    let mut stl = vec![0; 80];
    stl.extend_from_slice(&1u32.to_le_bytes());
    for value in [0f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.] {
        stl.extend_from_slice(&value.to_le_bytes());
    }
    stl.extend_from_slice(&[0, 0]);
    std::fs::write(&model, stl)?;
    let manifest = std::fs::read(root.join("assets.json"))?;
    let error = plugin
        .model_converter()
        .unwrap()
        .import_project(
            &root,
            &model,
            "prism.gltf",
            true,
            studio::GameProfile::new()?,
        )
        .unwrap_err();
    assert!(error.to_string().contains("missing clip"), "{error}");
    assert_eq!(std::fs::read(root.join("assets.json"))?, manifest);
    studio::check_project(&root, 8)?;
    Ok(())
}
