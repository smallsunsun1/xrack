use super::*;

#[test]
fn workbench_joint_validation_playback_and_restore_use_stable_references()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-physics-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("level.xrscene");
    let mut map = xrack_game::map::WorldMap::new([32, 20], [32, 32])?;
    let mover = map.place("mover", [480, 320])?;
    let anchor = map.place("anchor", [530, 320])?;
    for id in [mover, anchor] {
        map.set_components(
            id,
            [
                ("Motion".into(), [("height".into(), "4".into())].into()),
                (
                    "Collider".into(),
                    [
                        ("$version".into(), "2".into()),
                        ("radius".into(), "40".into()),
                    ]
                    .into(),
                ),
            ]
            .into(),
        )?;
    }
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), mover as f64, 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-bodies");
    assert_eq!(ui.component().get_work_rows().len(), 2);
    ui.update(|app| app.invoke_send("wb-pick".into(), 1., 0., 0., 0.));
    ui.click("body-box");
    ui.click("body-radius-up");
    ui.click("bounce-up");
    ui.click("apply-body");
    assert!(
        ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("use-gravity");
    ui.click("apply-body");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    assert_eq!(ui.component().get_points()[0].collider_size, 1.);
    let tip = |app: &Studio| {
        let axis = &app.get_axes()[0];
        [
            (240. + app.get_axis_x() + axis.dx) as f32,
            (130. + app.get_axis_y() + axis.dy) as f32,
        ]
    };
    let from = tip(ui.component());
    let at = ui.component().get_axis_x();
    assert!(!ui.component().get_joint_path().is_empty());
    drag(&mut ui, from, [from[0] + 38., from[1]])?;
    let shifted = ui.component().get_axis_x();
    assert!((shifted - at).abs() > 1., "{}", ui.component().get_notice());
    ui.click("undo");
    assert_eq!(ui.component().get_axis_x(), at);
    ui.click("redo");
    assert_eq!(ui.component().get_axis_x(), shifted);
    ui.click("save");
    let loaded = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let data = loaded.scene.components(mover).unwrap();
    assert_eq!(data["JointLink"]["target"], anchor.to_string());
    assert_ne!(data["JointLink"]["anchor_x"], "0");
    assert_eq!(data["Collider"]["shape"], "box");
    assert_eq!(data["Motion"]["gravity"], "true");
    ui.click("play");
    let start = ui.component().get_points()[0].base_y;
    ui.update(|app| {
        for _ in 0..40 {
            app.invoke_action("step".into());
            assert!(!app.get_failed(), "{}", app.get_notice());
        }
    });
    assert!((ui.component().get_points()[0].base_y - start).abs() < 0.05);
    ui.click("save-game");
    ui.click("restore-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("stop");
    ui.click("work-launch");
    ui.click("work-bodies");
    ui.click("ball-link");
    ui.click("apply-body");
    ui.click("work-close");
    ui.click("play");
    ui.click("step-one");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_binding_updates_the_active_motion_graph_and_base_clip_in_one_edit()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Reflect;
    use xrack_game::{
        animation::Pose,
        graph::{MotionGraph, NodeKind},
    };
    let dir = std::env::temp_dir().join(format!("work-graph-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-bind".into(), 0., 0., 0., 0.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let data = xrack_game::map::WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let actor = data.scene.components(1).unwrap();
    assert_eq!(actor["Animator"]["idle"], "Travel");
    let graph = MotionGraph::from_fields(&actor["MotionGraph"])?;
    assert!(
        graph
            .graph
            .nodes
            .iter()
            .any(|n| matches!(&n.kind,NodeKind::State{pose:Pose::Idle,clip,..} if clip=="Travel"))
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_fk_ik_drag_authors_missing_track_once_and_restores_pose()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-rig-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.31);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let bone =
        |app: &Studio, name: &str| app.get_work_data().model.animation_node("Idle", 0.31, name);
    let before = bone(ui.component(), "Left tip");
    assert!(before.valid());
    let initial = ui.component().get_work_lines().len();
    let tip = ui
        .component()
        .get_work_bones()
        .iter()
        .position(|m| m.label == "Left tip")
        .unwrap();
    field(&mut ui, 0, "bone-pick");
    ui.click("rig-fk");
    let r = ui.bounds("work-orbit");
    let start = [r.x + 122., r.y + 195.];
    drag(&mut ui, start, [start[0] + 27., start[1]])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let fk = bone(ui.component(), "Left tip");
    assert_ne!(before.origin, fk.origin);
    ui.click("clip-undo");
    assert_eq!(bone(ui.component(), "Left tip"), before);
    field(&mut ui, tip, "bone-pick");
    assert_eq!(ui.component().get_work_data().joint, "Left tip");
    ui.click("rig-ik");
    drag(&mut ui, start, [r.x + r.width + 17., start[1]])?;
    assert_eq!(bone(ui.component(), "Left tip"), before);
    assert!(!ui.component().get_dirty());
    let parent = bone(ui.component(), "Left");
    field(&mut ui, 0, "bone-pick");
    assert_eq!(ui.component().get_work_data().joint, "Left");
    let hit = ui
        .layout_at(&element_path(&ui, tip, "bone-pick"))
        .unwrap()
        .bounds;
    let start = [hit.x + 8., hit.y + 8.];
    drag(&mut ui, start, [start[0] + 15., start[1] + 5.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_data().joint, "Left tip");
    let after = bone(ui.component(), "Left tip");
    assert_eq!(
        ui.component().get_work_lines().len(),
        initial + 1,
        "{} / {} / {} / hit {hit:?}",
        ui.component().get_command(),
        ui.component().get_notice(),
        ui.component().get_work_data().joint
    );
    assert_ne!(after.origin, before.origin);
    let data = ui.component().get_work_data();
    let v = ui.component().get_work_yaw();
    let (s, c) = v.sin_cos();
    let k = data.k * 296. / 3.5;
    let (x, y, z) = (
        after.origin.x - before.origin.x,
        after.origin.y - before.origin.y,
        after.origin.z - before.origin.z,
    );
    assert!(
        ((x * c - z * s) * k - 15.).abs() < 0.2,
        "{before:?} {after:?}"
    );
    assert!(((5. * y - 1.9 * (s * x + c * z)) / 28.61_f64.sqrt() * k + 5.).abs() < 0.2);
    assert_eq!(parent.origin, bone(ui.component(), "Left").origin);
    ui.click("clip-undo");
    assert_eq!(bone(ui.component(), "Left tip"), before);
    assert_eq!(ui.component().get_work_lines().len(), initial);
    ui.click("clip-redo");
    assert_eq!(bone(ui.component(), "Left tip"), after);
    ui.click("work-close");
    ui.click("save");
    let (mut next, _scope) = studio::open_project(&dir, false)?;
    next.invoke_action("play".into());
    assert!(next.get_playing(), "{}", next.get_notice());
    assert_eq!(
        next.get_points()[0]
            .model
            .animation_node("Idle", 0.31, "Left tip"),
        after
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_native_window_edits_mounted_document_and_redocks_to_selection()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-dock-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.23);
    let mut ui = UiDriver::headless(app, Size::new(1560., 960.));
    ui.click("asset-float");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 1);
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(1090., 703.));
    child.click("clip-step");
    assert!((ui.component().get_work_seconds() - 0.23 - 1. / 30.).abs() < 1e-6);
    child.click("insert-key");
    assert!(
        ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    child.click("asset-right");
    assert!(!ui.component().get_work_floating());
    assert_eq!(ui.component().get_work_side(), 2);
    assert!(ui.component().secondary_windows().unwrap().is_empty());
    ui.update(|a| a.invoke_send("select".into(), 2., 0., 0., 0.));
    assert!(ui.component().get_work_data().title.starts_with("#2"));
    assert_eq!(ui.component().get_work_seconds(), 0.);
    ui.update(|a| a.invoke_send("select".into(), 1., 0., 0., 0.));
    assert!((ui.component().get_work_seconds() - 0.23 - 1. / 30.).abs() < 1e-6);
    ui.click("asset-float");
    let registration = ui.component().secondary_windows().unwrap();
    registration[0].closed();
    ui.update(|_| {});
    assert!(!ui.component().get_work_floating());
    assert_eq!(ui.component().get_work_mode(), 5);
    ui.click("asset-float");
    ui.update(|a| a.invoke_action("play".into()));
    assert!(ui.component().get_playing());
    assert!(ui.component().secondary_windows().unwrap().is_empty());
    assert_eq!(ui.component().get_work_mode(), 0);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_free_blend_grid_edits_survive_play_and_export_validation()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("blend-grid-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-free".into());
    assert!(app.get_work_data().free_space);
    app.invoke_action("wb-space-add".into());
    assert!(app.get_failed());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_send("wb-space-pad".into(), 0., 0.28, 0.42, 0.);
    app.invoke_action("wb-space-add".into());
    app.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_work_lines().len(), 6);
    assert!(!app.get_work_data().curve.is_empty());
    app.invoke_send("wb-space-pad".into(), 0., -0.25, 0.4, 0.);
    app.invoke_action("wb-space-move".into());
    assert_eq!(app.get_work_lines()[5].label, "6   Cast   (-25, 40)");
    app.invoke_action("wb-space-auto".into());
    app.invoke_action("wb-space-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("play".into());
    let mix = &app.get_points()[0].mix;
    let (h, v) = (mix.side_weight, mix.vertical_weight);
    assert!(
        [
            (mix.center.as_str(), (1. - v) * (1. - h)),
            (mix.side.as_str(), (1. - v) * h),
            (mix.vertical.as_str(), v)
        ]
        .into_iter()
        .any(|(n, w)| n == "Cast" && w > 0.999),
        "{}",
        app.get_notice()
    );
    assert_eq!(studio::check_project(&root, 10)?, 10);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_rig_constraints_reject_cycles_solve_live_and_bake_contacts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("rig-graph-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.25);
    let select = |app: &mut Studio, label: &str| {
        let node = app
            .get_work_bones()
            .iter()
            .find(|m| m.label == label)
            .unwrap()
            .node;
        app.invoke_send("wb-bone".into(), node as f64, 0., 0., 0.);
    };
    select(&mut app, "Left");
    app.invoke_action("wb-control-source".into());
    select(&mut app, "Right");
    app.invoke_action("wb-control-link".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-control-source".into());
    select(&mut app, "Left");
    app.invoke_action("wb-control-link".into());
    assert!(app.get_failed(), "cycle must not be committed");
    app.invoke_action("wb-control-clear".into());
    for label in ["Left tip", "Right tip"] {
        select(&mut app, label);
        app.invoke_action("wb-control-foot".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    select(&mut app, "Left");
    app.invoke_send("wb-control-limit".into(), 65., 0., 0., 0.);
    assert_eq!(app.get_work_data().limit, 65);
    let before = app
        .get_work_data()
        .model
        .animation_node("Idle", 0.25, "Left tip");
    app.invoke_action("wb-control-preview".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let solved = app
        .get_work_data()
        .model
        .animation_node("Idle", 0.25, "Left tip");
    assert!(
        solved.origin.y < before.origin.y,
        "{before:?} -> {solved:?}"
    );
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        before
    );
    app.invoke_action("wb-control-live".into());
    assert!(app.get_work_data().live_rig);
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let (mut loaded, _scope) = studio::open_project(&root, false)?;
    loaded.invoke_action("play".into());
    assert!(loaded.get_playing(), "{}", loaded.get_notice());
    assert_eq!(loaded.get_points()[0].overrides.snapshot().len(), 4);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.25);
    app.invoke_action("wb-control-bake".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        solved
    );
    assert!(!app.get_work_data().live_rig);
    app.invoke_action("wb-undo".into());
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        before
    );
    assert!(app.get_work_data().live_rig);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_retarget_transfers_rotations_between_two_assets_without_moving_the_bind_joints()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-retarget-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let source = std::fs::read_to_string(dir.join("assets/prism.gltf"))?
        .replace("[-0.22,0.65,0]", "[-0.44,0.58,0]")
        .replace("[0.22,0.65,0]", "[0.44,0.58,0]");
    std::fs::write(dir.join("assets/donor.gltf"), &source)?;
    let manifest = dir.join("assets.json");
    std::fs::write(&manifest,std::fs::read_to_string(&manifest)?.replacen("\"assets\": {",r#""assets": {"donor.gltf":{"file":"assets/donor.gltf","inputs":["assets/donor.gltf"],"revision":1},"#,1))?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let original = app.get_points()[0].model.clone();
    let left = |m: &xrack_runtime::scene3d::MeshAsset3D| m.animation_node("Idle", 0.32, "Left");
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 8., 0., 0., 0.);
    assert_eq!(app.get_work_rows().len(), 2);
    assert!(
        app.get_work_rows()
            .iter()
            .any(|e| e.chosen && e.label == "donor.gltf")
    );
    assert_eq!(app.get_work_lines().len(), 6);
    app.invoke_send("wb-map-input".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_work_data().input_clip, "Travel");
    assert!(!app.get_work_data().warning, "{}", app.get_work_data().info);
    let after = left(&app.get_work_data().model);
    assert_eq!(after.origin, left(&original).origin);
    assert_ne!(after.axis_x, left(&original).axis_x);
    assert_eq!(left(&app.get_points()[0].model), left(&original));
    let slot = app
        .get_work_lines()
        .iter()
        .find(|line| line.label.contains("→  Left   "))
        .unwrap()
        .key;
    app.invoke_send("wb-map-select".into(), slot as f64, 0., 0., 0.);
    app.invoke_action("wb-map-influence".into());
    assert!(app.get_work_lines()[slot as usize].label.ends_with("75%"));
    assert_ne!(left(&app.get_work_data().model).axis_x, after.axis_x);
    for _ in 0..4 {
        app.invoke_action("wb-map-influence".into());
    }
    assert_eq!(left(&app.get_work_data().model), after);
    app.invoke_action("wb-map-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(left(&app.get_points()[0].model), after);
    assert_eq!(left(&app.get_points()[1].model), left(&original));
    app.invoke_action("wb-close".into());
    app.invoke_action("undo".into());
    assert_eq!(left(&app.get_points()[0].model), left(&original));
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let (mut next, _scope) = studio::open_project(&dir, false)?;
    next.invoke_action("play".into());
    assert_eq!(left(&next.get_points()[0].model), after);
    assert_eq!(
        std::fs::read_to_string(dir.join("assets/donor.gltf"))?,
        source
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn skeletal_subtree_mask_leaves_opposite_wing_on_base_clip()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MeshAnimationBlend, MeshAnimationLayer, MeshAsset, MeshPlayback};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-tree".into());
    for _ in 0..8 {
        app.invoke_action("wb-space-mask".into());
        if app.get_work_data().mask == "Left" {
            break;
        }
    }
    assert_eq!(app.get_work_data().mask, "Left");
    app.invoke_send("wb-space-pad".into(), 0., 1., 0., 0.);
    let preview = app.get_work_data();
    let layer = &preview.mix.layers.snapshot()[0];
    let mesh = &preview.model;
    let Some(MeshAsset::Animated(rig)) = mesh.asset() else {
        panic!("expected animated model")
    };
    let index = |name: &str| {
        rig.nodes()
            .iter()
            .position(|n| mesh.node_at(n.source_node.into()).name == name)
            .unwrap()
    };
    let (left, right) = (index("Left"), index("Right"));
    let clip = |name: &str| MeshPlayback {
        clip: name.to_owned(),
        time: 0.2,
        looping: true,
    };
    let mut base = MeshAnimationBlend {
        from: clip(&preview.mix.center),
        ..Default::default()
    };
    let rest = rig.sampled_transforms(&base);
    base.layers = vec![
        MeshAnimationLayer::new(
            clip(&layer.clip),
            layer.root_node.clone(),
            layer.weight,
            &layer.mode,
        )
        .unwrap(),
    ]
    .into();
    let pose = rig.sampled_transforms(&base);
    assert_ne!(pose[left], rest[left]);
    assert_eq!(pose[right], rest[right]);
    Ok(())
}

#[test]
fn rig_bakes_clip_and_extracts_root_translation_transactionally()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("root-motion");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let tip = a
        .get_work_bones()
        .iter()
        .find(|n| n.label == "Left tip")
        .unwrap()
        .node;
    a.invoke_send("wb-rig-length".into(), 2., 0., 0., 0.);
    a.invoke_send("wb-bone".into(), tip as f64, 0., 0., 0.);
    a.invoke_action("wb-control-foot".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-pole".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert_eq!(a.get_work_data().pole_axis, 1);
    a.invoke_action("wb-control-sequence".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert!(!a.get_work_data().live_rig);
    a.invoke_action("save".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    studio::check_project(&root, 5)?;
    let data = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let saved = &data.scene.components(1).unwrap()["ClipEdits"];
    assert!(saved["pages.len"].parse::<usize>()? > 1);
    a.invoke_action("wb-undo".into());
    a.invoke_action("wb-control-root".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-root".into());
    assert!(a.get_failed());
    a.invoke_action("wb-close".into());
    a.invoke_action("save".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let track = &map.scene.cinematic.as_ref().unwrap().actors[&1];
    assert!(track.poses.len() > 3 && track.poses.values().any(|v| v.mm != track.poses[&0].mm));
    assert_eq!(track.clips[&0].name, "Idle");
    studio::check_project(&root, 10)?;
    a.invoke_action("undo".into());
    a.invoke_action("film-open".into());
    assert_eq!(a.get_film_lanes().len(), 1);
    Ok(())
}
