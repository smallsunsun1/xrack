use super::*;

#[test]
fn motion_graph_wire_selection_and_guard_changes_survive_disk()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-animation-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("logic-tab");
    ui.click("motion-view");
    ui.click("open-graph");
    ui.click("enable-graph");
    assert_eq!(ui.component().get_graph_edges().len(), 4);
    ui.click("next-wire");
    let i = ui
        .component()
        .get_fields()
        .iter()
        .position(|v| v.key.ends_with("guard"))
        .unwrap();
    field(&mut ui, i, "field-switch");
    assert!(ui.component().get_graph_info().contains("Idle"));
    ui.click("save");
    assert!(!ui.component().get_failed());
    let (mut restored, _scope) = studio::open_project(&root, true)?;
    restored.invoke_action("step".into());
    assert_eq!(restored.get_points()[0].target_clip, "Travel");
    restored.invoke_action("step".into());
    assert_eq!(restored.get_points()[0].target_clip, "Idle");
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn workbench_curve_scrubbing_and_animator_assignments_are_undoable()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-clip-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    let data = ui.component().get_work_data();
    assert_eq!(data.clip, "Idle");
    assert!(data.duration > 1. && !data.curve.is_empty());
    let r = ui.bounds("seek-clip");
    drag(
        &mut ui,
        [r.x + 5., r.y + 10.],
        [r.x + r.width * 0.5, r.y + 10.],
    )?;
    assert!((ui.component().get_work_seconds() - data.duration * 0.5).abs() < 0.05);
    ui.click("clip-step");
    assert!(ui.component().get_work_seconds() > data.duration * 0.5);
    ui.update(|a| a.invoke_send("wb-pick".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_work_data().clip, "Travel");
    ui.update(|a| a.invoke_send("wb-bind".into(), 0., 0., 0., 0.));
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Travel")
    );
    ui.click("work-close");
    ui.click("undo");
    ui.click("work-launch");
    ui.click("work-clips");
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Idle")
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_edits_bone_pose_and_keeps_independent_document_cursors()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-bones-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    let before = ui.component().get_work_data();
    assert!(before.rig.contains("Joint"), "{}", before.rig);
    assert_eq!(ui.component().get_work_bones().len(), 6);
    let [left, right] = ["Left", "Right"].map(|name| {
        ui.component()
            .get_work_bones()
            .iter()
            .position(|m| m.label == name)
            .unwrap()
    });
    let handles = [left, right].map(|i| {
        ui.layout_at(&element_path(&ui, i, "bone-pick"))
            .unwrap()
            .bounds
    });
    assert!(
        handles[0].x < handles[1].x && (handles[0].y - handles[1].y).abs() < 30.,
        "{handles:?}"
    );
    field(&mut ui, right, "bone-pick");
    assert!(ui.component().get_work_bones()[right].selected);
    field(&mut ui, left, "bone-pick");
    assert!(ui.component().get_work_bones()[left].selected);
    ui.click("layer-tools-toggle");
    ui.click("layer-add");
    assert_eq!(
        ui.component().get_work_data().layer_count,
        1,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_data().layer_mode, "additive");
    ui.click("layer-minus");
    ui.click("layer-mix");
    assert_eq!(ui.component().get_work_data().layer_weight, 90);
    assert_eq!(ui.component().get_work_data().layer_mode, "blend");
    ui.click("layer-remove");
    assert_eq!(ui.component().get_work_data().layer_count, 0);
    ui.click("clip-undo");
    assert_eq!(ui.component().get_work_data().layer_weight, 90);
    ui.click("clip-redo");
    ui.click("layer-tools-toggle");
    let track = ui
        .component()
        .get_work_lines()
        .iter()
        .find(|r| r.label.contains("Left"))
        .unwrap()
        .key;
    ui.update(|a| {
        a.invoke_send("wb-channel".into(), track as f64, 0., 0., 0.);
        a.invoke_send("wb-axis".into(), 2., 0., 0., 0.);
        a.set_work_seconds(0.2);
        a.set_work_yaw(1.3);
        a.set_work_text("NaN".into());
    });
    ui.click("insert-key");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_work_data().model, before.model);
    ui.update(|a| a.set_work_text("0.85".into()));
    ui.click("insert-key");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let edited = ui.component().get_work_data().model;
    let bone = |m: &xrack_runtime::scene3d::MeshAsset3D| m.animation_node("Idle", 0.2, "Left");
    assert!(bone(&edited).valid());
    assert_ne!(bone(&edited), bone(&before.model));
    assert_eq!(
        bone(&ui.component().get_points()[1].model),
        bone(&before.model)
    );
    ui.click("work-materials");
    assert_eq!(ui.component().get_work_tabs().len(), 2);
    field(&mut ui, 0, "focus-doc");
    assert_eq!(ui.component().get_work_mode(), 5);
    assert_eq!(ui.component().get_work_seconds(), 0.2);
    assert_eq!(ui.component().get_work_yaw(), 1.3);
    assert_eq!(ui.component().get_work_data().axis, 2);
    assert!(ui.component().get_work_lines()[track as usize].chosen);
    field(&mut ui, 1, "drop-doc");
    assert_eq!(ui.component().get_work_tabs().len(), 1);
    ui.click("next-key");
    assert!(ui.component().get_work_seconds() > 0.2);
    ui.click("prev-key");
    ui.click("remove-pose-key");
    ui.click("clip-undo");
    assert_eq!(bone(&ui.component().get_work_data().model), bone(&edited));
    ui.click("clip-redo");
    assert_eq!(
        bone(&ui.component().get_work_data().model),
        bone(&before.model)
    );
    ui.click("work-close");
    ui.click("undo");
    assert_eq!(bone(&ui.component().get_points()[0].model), bone(&edited));
    ui.click("save");
    let (mut reopened, _scope) = studio::open_project(&dir, false)?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    assert_eq!(bone(&reopened.get_points()[0].model), bone(&edited));
    reopened.invoke_action("stop".into());
    reopened.invoke_send("select".into(), 1., 0., 0., 0.);
    reopened.invoke_open_workbench();
    reopened.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    reopened.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    let static_mesh = dir.join("static.obj");
    std::fs::write(&static_mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    reopened.set_work_text(static_mesh.to_string_lossy().into_owned());
    reopened.invoke_action("wb-relink".into());
    assert!(reopened.get_failed());
    reopened.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    assert_eq!(bone(&reopened.get_work_data().model), bone(&edited));
    reopened.invoke_action("wb-key-reset".into());
    assert_eq!(bone(&reopened.get_work_data().model), bone(&before.model));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_routed_methods_and_events_use_typed_targets_and_shared_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    let dir = std::env::temp_dir().join(format!("xr-routes-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    for (mode, path, action) in [
        (1, "via-skill-target-turn-by", "xr-call"),
        (2, "via-skill-target-ready", "xr-subscribe"),
    ] {
        app.set_xr_palette(true);
        app.invoke_xr_category(mode);
        let slot = app
            .get_xr_fields()
            .iter()
            .find(|r| r.path == path && r.owner == "Skill.target → Appearance")
            .unwrap()
            .slot;
        app.invoke_send(action.into(), slot as f64, 0., 0., 0.);
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert!(app.get_xr_source().contains(path));
        let title = if mode == 1 {
            "→  turn-by"
        } else {
            "←  ready"
        };
        assert!(app.get_xr_cards().iter().any(|card| card.title == title));
    }
    let source = include_str!("../samples/routed.xr");
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for bad in [
        source.replace("skill-target", "skill-cost"),
        source.replace("degrees: int", "degrees: bool"),
        source.replace("via-skill-target-ready", "via-skill-missing-ready"),
    ] {
        app.set_xr_buffer(bad);
        app.invoke_action("xr-apply".into());
        assert!(app.get_failed());
        assert_eq!(app.get_xr_source(), source);
    }
    app.set_xr_buffer(source.into());
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    let mut native = routed_ui::ActorLogic::new();
    let heading = Rc::new(Cell::new(-28i64));
    let v = heading.clone();
    native.on_via_skill_target_turn_by(move |n| {
        v.set((v.get() + n).rem_euclid(360));
        v.get()
    });
    let pitch = Rc::new(Cell::new(0i64));
    let p = pitch.clone();
    let _slot = native.tilt().connect(move |(v, _)| p.set(*v));
    native.invoke_tick(0, 100);
    native.emit_via_skill_target_ready(2);
    assert_eq!(pitch.get(), 2);
    assert_eq!(app.get_points()[0].pitch, 2.);
    assert_eq!(app.get_points()[0].yaw, heading.get() as f64);
    assert_eq!(app.get_points()[1].yaw, heading.get() as f64);
    app.invoke_action("stop".into());
    assert_eq!(app.get_points()[1].yaw, -28.);
    let file = dir.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    // The same receiver is also edited by #2 in its own tick.
    let mut second = map.scene.components(2).unwrap().clone();
    second.insert(
        "XRack".into(),
        [("source".into(), include_str!("../samples/events.xr").into())].into(),
    );
    map.set_components(2, second)?;
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[1].yaw, 334., "{}", app.get_notice());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[1].yaw, 336., "{}", app.get_notice());
    // Retarget a caller without rewriting its aliases. The second actor
    // fails after the first has mutated #3. Neither draft may be published.
    let mut caller = map.scene.components(1).unwrap().clone();
    caller
        .get_mut("Skill")
        .unwrap()
        .insert("target".into(), "3".into());
    map.set_components(1, caller)?;
    let mut failing = map.scene.components(2).unwrap().clone();
    failing.get_mut("XRack").unwrap().insert(
        "source".into(),
        include_str!("../samples/events.xr").replace(
            "let angle = root.turn-by(1);",
            "let angle = root.turn-by(1); if frame == 1 { root.resize(9999); } else { root.resize(100); }",
        ),
    );
    map.set_components(2, failing)?;
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[0].pitch, 3., "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    app.invoke_action("step".into());
    assert!(app.get_failed() && app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    assert_eq!(app.get_points()[1].yaw, 333.);
    // A repeated step cannot skip the failing frame or reuse either draft.
    app.invoke_action("step".into());
    assert!(app.get_failed() && app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    assert_eq!(app.get_points()[1].yaw, 333.);
    app.invoke_action("restart".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    let mut repaired = map.scene.components(2).unwrap().clone();
    repaired
        .get_mut("XRack")
        .unwrap()
        .insert("source".into(), include_str!("../samples/events.xr").into());
    map.set_components(2, repaired)?;
    std::fs::write(&file, map.to_scene()?)?;
    app.invoke_action("reload-logic".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("step".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 37.);
    assert_eq!(app.get_points()[1].yaw, 334.);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_blend_pad_drives_preview_history_and_live_pose()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-space-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    ui.click("open-space");
    assert_eq!(ui.component().get_work_mode(), 7);
    ui.update(|app| {
        app.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
        app.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    });
    let r = ui.bounds("space-pad");
    drag(&mut ui, [r.x + 130., r.y + 114.], [r.x + 155., r.y + 64.])?;
    let p = ui.component().get_work_data().mix;
    assert_eq!((p.x, p.y), (0.25, 0.5));
    assert_eq!(p.side, "Cast");
    assert_eq!(p.vertical, "Travel");
    assert_eq!((p.side_weight, p.vertical_weight), (0.5, 0.5));
    assert!(!ui.component().get_dirty());
    ui.click("space-drive");
    ui.click("apply-space");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("save");
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    app.invoke_action("step".into());
    let m = &app.get_points()[0];
    assert_eq!(m.target_clip, "Cast");
    assert_eq!(m.mix.vertical, "Travel");
    assert_eq!(m.blend, 0.5);
    assert!(m.mix.vertical_time > 0.);
    assert!((m.target_time / p.side_length - m.mix.vertical_time / p.vertical_length).abs() < 1e-7);
    app.invoke_action("stop".into());
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-remove".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_shared_blueprints_validate_all_instances_and_fork()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-reuse-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-library-toggle");
    ui.update(|a| a.set_xr_component_name("Spin".into()));
    ui.click("share-logic");
    assert_eq!(
        ui.component().get_xr_shared(),
        "Spin",
        "{}",
        ui.component().get_notice()
    );
    let original = ui.component().get_xr_source();
    let choose = |a: &mut Studio, id: f64| {
        a.invoke_action("close-panel".into());
        a.invoke_send("select".into(), id, 0., 0., 0.);
        a.invoke_action("xr-open".into());
    };
    ui.update(|a| choose(a, 4.));
    ui.click("xr-library-toggle");
    ui.click("mount-logic");
    assert_eq!(
        ui.component().get_xr_library()[0].count,
        2,
        "{}",
        ui.component().get_notice()
    );
    let mut app = ui.component().as_weak().upgrade().unwrap();
    choose(&mut app, 1.);
    app.set_xr_buffer(include_str!("../samples/routed.xr").into());
    app.invoke_action("xr-apply".into());
    assert!(
        app.get_failed() && app.get_notice().contains("#4"),
        "{}",
        app.get_notice()
    );
    assert_eq!(app.get_xr_source(), original);
    let shared = include_str!("../samples/events.xr");
    app.set_xr_buffer(shared.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    choose(&mut app, 4.);
    assert_eq!(app.get_xr_source(), shared);
    app.invoke_action("undo".into());
    assert_eq!(app.get_xr_source(), original);
    app.invoke_action("redo".into());
    assert_eq!(app.get_xr_source(), shared);
    app.invoke_action("save".into());
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    choose(&mut app, 4.);
    assert_eq!(app.get_xr_shared(), "Spin");
    app.invoke_action("xr-unique".into());
    assert_eq!(app.get_xr_shared(), "");
    app.set_xr_buffer(original.clone());
    app.invoke_action("xr-apply".into());
    choose(&mut app, 1.);
    assert_eq!(app.get_xr_source(), shared);
    assert_eq!(app.get_xr_library()[0].count, 1);
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_two_pinned_windows_and_vertical_split_restore()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("pin-pair-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1650., 1060.));
    ui.click("pin-asset");
    ui.update(|a| a.invoke_send("select".into(), 2., 0., 0., 0.));
    ui.click("pin-asset");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 2);
    let mut a = UiDriver::headless(windows[0].mount().unwrap(), Size::new(534., 576.));
    let mut b = UiDriver::headless(windows[1].mount().unwrap(), Size::new(534., 576.));
    a.click("pin-next");
    assert_eq!(ui.component().get_view_a().clip, "Travel");
    assert_eq!(ui.component().get_view_b().clip, "Idle");
    let old = ui.component().get_view_b().object_yaw;
    b.click("pin-turn-up");
    assert_eq!(
        ui.component().get_view_b().object_yaw,
        (old + 15).rem_euclid(360)
    );
    a.click("pin-bind");
    a.click("pin-dock");
    assert_eq!(ui.component().get_focus_id(), 1);
    assert_eq!(ui.component().get_work_data().clip, "Travel");
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Travel")
    );
    assert_eq!(ui.component().secondary_windows().unwrap().len(), 1);
    ui.update(|a| a.set_work_fraction(0.61));
    ui.click("asset-bottom");
    assert_eq!(ui.component().get_work_side(), 5);
    ui.click("work-close");
    ui.click("save");
    let (restored, _scope) = studio::open_project(&root, false)?;
    assert_eq!(restored.get_work_side(), 5);
    assert!((restored.get_work_fraction() - 0.61).abs() < 1e-6);
    assert!(restored.secondary_windows().unwrap().is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_animation_graph_breaks_after_actual_guard_and_browses_without_replay()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        animation::Animator,
        graph::{Graph, Guard, MotionGraph},
        map::WorldMap,
    };
    let dir = std::env::temp_dir().join(format!("motion-stop-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let path = dir.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut graph = Graph::from_animator(&Animator::default());
    graph.wires[0].guard = Guard::After(1);
    let far = graph.nodes.iter_mut().find(|n| n.id == 4).unwrap();
    far.x = 3200;
    far.y = 1800;
    graph.nodes.swap(0, 3);
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert(
        "MotionGraph".into(),
        Inspection::collect(&MotionGraph { graph }).stored,
    );
    map.set_components(1, data)?;
    std::fs::write(path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_action("motion-break".into());
    assert!(app.get_motion_stop(), "{}", app.get_notice());
    app.invoke_action("play".into());
    for _ in 0..6 {
        app.invoke_action("tick".into());
        if app.get_paused() {
            break;
        }
    }
    assert!(
        app.get_paused() && app.get_motion_trace().contains("After(1)"),
        "{}",
        app.get_motion_trace()
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 2)
    );
    assert!(app.get_graph_edges().iter().any(|n| n.lit));
    let before = app.get_points();
    app.invoke_action("motion-older".into());
    assert!(app.get_motion_history());
    assert!(!app.get_motion_following());
    assert_eq!(app.get_motion_readout().cause, "entry");
    let english = app.get_motion_trace();
    assert!(english.contains("Entry"), "{english}");
    app.invoke_select_language("zh-CN".into());
    assert_ne!(app.get_motion_trace(), english);
    assert_eq!(app.get_motion_readout().cause, "entry");
    app.invoke_select_language("en-US".into());
    assert_eq!(app.get_points(), before);
    app.invoke_action("motion-follow".into());
    assert!(!app.get_motion_history());
    app.invoke_action("step".into());
    assert!(app.get_motion_trace().contains("#2 → #1"));
    assert!(app.get_motion_following());
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.key.ends_with("kind.State.clip") && row.value == "Idle")
    );
    app.set_motion_query("#4".into());
    app.invoke_action("motion-find".into());
    assert!(app.get_graph_offset_x().0 < -2500. && app.get_graph_offset_y().0 < -1500.);
    assert!(!app.get_motion_following());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    app.set_motion_query("does-not-exist".into());
    app.invoke_action("motion-find".into());
    assert!(app.get_failed());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    app.set_motion_query("huRt".into());
    app.invoke_action("motion-find".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("motion-travel".into());
    assert_eq!(app.get_motion_goal(), 4, "{}", app.get_notice());
    assert!(app.get_motion_following());
    for _ in 0..8 {
        app.invoke_action("step".into());
    }
    assert!(
        app.get_motion_trace().contains("Travel"),
        "{}",
        app.get_motion_trace()
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 4)
    );
    app.invoke_action("save-game".into());
    app.invoke_action("restore-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_panel(), 6);
    assert_eq!(app.get_motion_goal(), 4, "{}", app.get_notice());
    app.invoke_send("graph-node".into(), 5., 0., 0., 0.);
    app.invoke_action("step".into());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 5 && n.chosen));
    app.invoke_action("motion-follow".into());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    assert!(app.get_graph_offset_x().0 < -2500. && app.get_graph_offset_y().0 < -1500.);
    app.invoke_action("motion-release".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("step".into());
    assert_eq!(app.get_motion_goal(), 0);
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.label == "#1 · Clip" && row.value == "Idle")
    );
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.key.ends_with("kind.State.clip") && row.value == "Idle")
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 1),
        "{}",
        app.get_motion_trace()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn transition_probe_matches_runtime_priority_and_is_read_only()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Reflect;
    use xrack_game::{animation::Pose, graph::MotionGraph, map::WorldMap};
    let dir = std::env::temp_dir().join(format!("xrack-transitions-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    if !app.get_graph_attached() {
        app.invoke_action("graph-enable".into());
    }
    app.invoke_send("graph-node".into(), 1., 0., 0., 0.);
    app.invoke_action("save".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("probe-test");
    assert!(
        ui.component().get_probe_info().contains("#1 → #2"),
        "{} {}",
        ui.component().get_probe_info(),
        ui.component().get_notice()
    );
    assert!(!ui.component().get_dirty());
    ui.click("edge-edit");
    ui.click("edge-next");
    let original = ui.component().get_edge_blend();
    ui.click("edge-longer");
    assert_eq!(ui.component().get_edge_blend(), original + 1);
    ui.click("edge-delay");
    assert_eq!(ui.component().get_edge_after(), 15);
    ui.click("probe-pose");
    ui.click("probe-test");
    assert_eq!(ui.component().get_motion_probe().other, 1);
    let english = ui.component().get_probe_info();
    assert!(english.contains("Lower-priority matches"), "{english}");
    ui.update(|app| app.invoke_select_language("zh-CN".into()));
    assert_ne!(ui.component().get_probe_info(), english);
    assert_eq!(ui.component().get_motion_probe().other, 1);
    ui.update(|app| app.invoke_select_language("en-US".into()));
    assert_eq!(ui.component().get_edge_priority(), 1);
    ui.click("edge-cost-up");
    assert_eq!(ui.component().get_edge_priority(), 2);
    assert!(ui.component().get_probe_info().contains("#1 → #3"));
    ui.click("edge-cost-down");
    assert_eq!(ui.component().get_edge_priority(), 1);
    assert!(ui.component().get_probe_info().contains("#1 → #2"));
    for mode in [1, 2, 0] {
        ui.click("edge-mode");
        assert_eq!(ui.component().get_edge_advance(), mode);
        let target = if mode == 0 { "#1 → #2" } else { "#1 → #3" };
        assert!(ui.component().get_probe_info().contains(target));
    }
    ui.click("edge-lower");
    assert!(ui.component().get_probe_info().contains("#1 → #3"));
    ui.click("save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let graph = MotionGraph::from_fields(&map.scene.components(1).unwrap()["MotionGraph"])?.graph;
    assert_eq!(graph.transition(1, Pose::Cast, 15).unwrap().to, 3);
    assert_eq!(graph.matching_transitions(1, Pose::Cast, 15).count(), 2);
    ui.click("undo");
    assert!(ui.component().get_probe_info().contains("#1 → #2"));
    ui.click("probe-end");
    assert!(!ui.component().get_probe_active());
    ui.click("state-pose-next");
    assert_eq!(ui.component().get_state_pose(), "Travel");
    ui.click("state-repeat");
    assert!(!ui.component().get_state_loop());
    let clip = ui.component().get_state_clip();
    ui.click("state-clip-next");
    assert_ne!(
        ui.component().get_state_clip(),
        clip,
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn nested_blend_tree_preserves_clips_across_undo_save_and_play()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("blend-tree-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tree-toggle");
    assert!(
        ui.component().get_work_data().tree,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.));
    ui.click("tree-split");
    assert_eq!(ui.component().get_work_lines().len(), 5);
    ui.update(|a| {
        a.invoke_send("wb-space-slot".into(), 4., 0., 0., 0.);
        a.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
        a.invoke_send("wb-space-pad".into(), 0., 0.5, 0., 0.);
    });
    let data = ui.component().get_work_data();
    assert_eq!(data.mix.center, "Idle");
    assert_eq!(data.mix.side, "Travel");
    assert_eq!(data.mix.layers.snapshot()[0].clip, "Cast");
    assert!((data.mix.layers.snapshot()[0].weight - 0.375).abs() < 1e-6);
    assert!(!ui.component().get_dirty());
    ui.click("space-drive");
    ui.click("apply-space");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("save");
    drop((ui, scope));
    let (mut a, _second_scope) = studio::open_project(&dir, false)?;
    a.invoke_action("play".into());
    a.invoke_action("step".into());
    let marker = a.get_points()[0].clone();
    assert_eq!(marker.target_clip, "Travel", "{}", a.get_notice());
    let layers = marker.mix.layers.snapshot();
    assert_eq!(layers[0].clip, "Cast");
    assert!(layers[0].time > 0.);
    studio::check_project(&dir, 5)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn nested_layer_plan_rejects_cycles_stale_review_and_preserves_offsets()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "empty")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let switch = |a: &mut Studio, scene: f64| {
        a.invoke_send("open-scene".into(), scene, 0., 0., 0.);
        a.invoke_action("layer-open".into());
    };
    let add = |a: &mut Studio, name: &str, source: f64| {
        a.set_layer_name(name.to_owned());
        a.invoke_send("layer-choose".into(), source, 0., 0., 0.);
        a.invoke_action("layer-compose".into());
    };
    app.invoke_action("new-scene".into());
    app.invoke_action("new-scene".into());
    switch(&mut app, 1.);
    add(&mut app, "Nested", 2.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    switch(&mut app, 0.);
    add(&mut app, "Root", 1.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_layer_members().len(), 2);
    let leaf = app.get_layer_members()[1].key;
    app.invoke_send("select".into(), leaf as f64, 0., 0., 0.);
    app.invoke_edit_transform(leaf, "x".into(), "530".into());
    assert_eq!(app.get_layer_moved(), 1, "{}", app.get_notice());
    switch(&mut app, 2.);
    add(&mut app, "Cycle", 0.);
    assert!(
        app.get_failed() && app.get_notice().contains("sublevel cycle"),
        "{}",
        app.get_notice()
    );
    app.invoke_edit_transform(1, "x".into(), "546".into());
    switch(&mut app, 0.);
    app.invoke_action("layer-preview".into());
    assert!(
        app.get_layer_review().contains("2 updates"),
        "{} {}",
        app.get_layer_review(),
        app.get_notice()
    );
    app.invoke_edit_transform(leaf, "x".into(), "523".into());
    app.invoke_action("layer-update".into());
    assert!(app.get_failed());
    app.invoke_action("layer-preview".into());
    app.invoke_action("layer-update".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        app.get_layer_members()[1].label.contains("1069.000"),
        "{}",
        app.get_layer_members()[1].label
    );
    app.invoke_action("layer-restore".into());
    assert_eq!(app.get_layer_moved(), 0);
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    studio::check_project(&root, 2)?;
    Ok(())
}

#[test]
fn state_blends_use_stable_node_ids_and_reject_dangling_references() {
    use xrack_game::{
        animation::{StateBlend, StateBlends},
        graph::MotionGraph,
    };
    let mut graph = MotionGraph::default();
    let mut states = StateBlends {
        entries: vec![StateBlend {
            node: graph.graph.entry,
            ..Default::default()
        }],
    };
    graph.graph.nodes.reverse();
    assert!(states.validate(&graph).is_ok());
    states.entries.push(states.entries[0].clone());
    assert!(states.validate(&graph).is_err());
    states.entries.pop();
    graph.graph.nodes.retain(|n| n.id != graph.graph.entry);
    assert!(states.validate(&graph).is_err());
}

#[test]
fn root_motor_uses_collision_and_matching_uses_actual_displacement()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("locomotion");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.scene.terrain = None;
    let mut data = map.scene.components(1).unwrap().clone();
    data.get_mut("Appearance")
        .unwrap()
        .insert("yaw".into(), "0".into());
    map.set_components(1, data)?;
    let wall = map.place("gate", [328, 334])?;
    map.set_components(
        wall,
        [(
            "Collider".to_string(),
            [
                ("$version".into(), "2".into()),
                ("shape".into(), "box".into()),
                ("radius".into(), "60".into()),
                ("bounce".into(), "0".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(path, map.to_scene()?)?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    a.invoke_send("wb-control-match".into(), 0., 0., 0., 0.);
    assert_eq!(a.get_work_data().gait_count, 1, "{}", a.get_notice());
    a.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-control-match".into(), 600., 0., 0., 0.);
    assert_eq!(a.get_work_data().gait_count, 2, "{}", a.get_notice());
    a.invoke_action("wb-control-contacts".into());
    assert!(a.get_failed());
    for label in ["Left tip", "Right tip"] {
        let n = a
            .get_work_bones()
            .iter()
            .find(|b| b.label == label)
            .unwrap()
            .node;
        a.invoke_send("wb-bone".into(), n as f64, 0., 0., 0.);
        a.invoke_action("wb-control-foot".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    a.invoke_action("wb-control-contacts".into());
    assert_eq!(a.get_work_data().foot_count, 2, "{}", a.get_notice());
    assert!(a.get_work_data().live_rig);
    a.invoke_action("wb-control-balance".into());
    assert_eq!(a.get_work_data().balance_cm, 10, "{}", a.get_notice());
    a.invoke_action("wb-close".into());
    a.invoke_action("play".into());
    a.invoke_action("tick".into());
    assert_eq!(a.get_points()[0].mix.center, "Idle", "{}", a.get_notice());
    a.invoke_send("canvas".into(), 0., 0., 470., 220.);
    for _ in 0..6 {
        a.invoke_action("tick".into());
    }
    assert_eq!(a.get_points()[0].mix.center, "Travel", "{}", a.get_notice());
    a.invoke_action("stop".into());
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let track = a
        .get_work_lines()
        .iter()
        .find(|row| row.label.contains("Translation"))
        .unwrap()
        .key;
    a.invoke_send("wb-channel".into(), track as f64, 0., 0., 0.);
    a.invoke_send("wb-axis".into(), 0., 0., 0., 0.);
    a.set_work_seconds(0.4);
    a.set_work_text("3".into());
    a.invoke_action("wb-key-set".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-drive".into());
    assert!(a.get_work_data().driving, "{}", a.get_notice());
    a.invoke_action("wb-close".into());
    a.invoke_action("save".into());
    let (mut b, _scope) = studio::open_project(&root, true)?;
    let start = b.get_points()[0].x;
    let mut far = start;
    for _ in 0..35 {
        b.invoke_action("tick".into());
        assert!(!b.get_failed(), "{}", b.get_notice());
        far = far.max(b.get_points()[0].x);
    }
    assert!(
        far > start + 0.45 && far < start + 1.8,
        "expected the capsule to stop before the wall, travelled {}",
        far - start
    );
    let path = root.join("arena.xrscene");
    let mut slope = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    slope.scene.terrain = Some(xrack_game::terrain::Terrain::sample(
        [36, 20],
        100,
        |[x, _]| (x * 12.).round() as i16,
        |_| xrack_game::terrain::Surface::Grass,
    )?);
    std::fs::write(&path, slope.to_scene()?)?;
    let (mut uphill, _s) = studio::open_project(&root, true)?;
    let initial = uphill.get_points()[0].base_y;
    let mut peak = initial;
    for _ in 0..35 {
        uphill.invoke_action("tick".into());
        assert!(!uphill.get_failed(), "{}", uphill.get_notice());
        let points = uphill.get_points();
        let row = &points[0];
        let ground = slope
            .scene
            .terrain
            .as_ref()
            .unwrap()
            .elevation([row.x, row.z * 20. / 22.5]);
        assert!(
            (row.base_y - ground).abs() < 0.025,
            "x={} y={} surface={ground}",
            row.x,
            row.base_y
        );
        peak = peak.max(row.base_y);
    }
    assert!(
        initial < -0.5 && peak > initial + 0.05 && peak < initial + 0.5,
        "{initial} -> {peak}"
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(path)?)?;
    let library = &saved.scene.components(1).unwrap()["MotionMatching"];
    assert_eq!(library["feet.len"], "2");
    assert_ne!(library["clips[0].support[0]"], "0");
    Ok(())
}

#[test]
fn clip_curves_reach_pose_queries_and_scene_history() -> Result<(), Box<dyn std::error::Error>> {
    use studio::resources::{
        AssetDocument,
        timeline::{KeyEdit, track_view},
    };
    use xrack_game::map::WorldMap;
    use xrack_runtime::scene3d::{MeshAnimationBlend, MeshPlayback};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Curve.xrgame");
    projects::create(&root, "arena")?;
    let source = studio::preview_asset_mesh(&root.join("assets/prism.gltf"))?;
    let path = root.join("Lift.xranim");
    let mut doc = AssetDocument::open(&path, true)?;
    let track = track_view(&source, "Idle", 0)?;
    assert_eq!(track.channel, "translation");
    let mut value = track.sample(0.27)?;
    value[1] += 0.4;
    doc.key_edit(&source, "Idle", 0, KeyEdit::Put { time: 0.27, value })?;
    doc.key_edit(&source, "Idle", 0, KeyEdit::Interpolation("smooth"))?;
    doc.save()?;
    let baked = AssetDocument::open(&path, false)?.baked(&source)?;
    let pose = MeshAnimationBlend {
        from: MeshPlayback {
            clip: "Idle".into(),
            time: 0.27,
            looping: false,
        },
        ..Default::default()
    };
    let triangles = |mesh: &xrack_runtime::MeshAsset3D| {
        let mut points = vec![];
        studio::motion::rig(mesh)
            .unwrap()
            .visit_sampled_triangles(&pose, |tri| points.push(tri));
        points
    };
    let original = triangles(&source);
    let edited = triangles(&baked);
    assert!(!original.is_empty());
    assert_eq!(original.len(), edited.len());
    assert!(edited.iter().flatten().flatten().all(|v| v.is_finite()));
    assert_ne!(original, edited);
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("tools-open".into());
    app.set_prefab_path(path.display().to_string());
    app.invoke_action("gizmo-prefab-animation".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let save = |app: &mut Studio| -> std::io::Result<_> {
        app.invoke_action("save".into());
        WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)
    };
    let map = save(&mut app)?;
    assert!(map.scene.components(1).unwrap().contains_key("ClipEdits"));
    studio::check_project(&root, 30)?;
    app.invoke_action("undo".into());
    assert!(
        !save(&mut app)?
            .scene
            .components(1)
            .unwrap()
            .contains_key("ClipEdits")
    );
    app.invoke_action("redo".into());
    assert_eq!(save(&mut app)?, map);
    Ok(())
}

#[test]
fn studio_clip_editor_renames_active_strips_without_changing_actor_camera()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([16, 8], [16; 2])?;
    let id = map.place("spawn", [96, 72])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let path = tmp.path().join("sheet.png");
    xrack_assets::write_rgba_png(std::fs::File::create(&path)?, [8, 2], &[255; 64])?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, verb: &str, n: i32| {
        ui.update(|s| s.invoke_send(verb.into(), n.into(), 0., 0., 0.));
        assert!(
            !ui.component().get_failed(),
            "{} · {verb}",
            ui.component().get_notice()
        );
    };
    ui.click("tile-mode");
    ui.click("atlas-launch");
    ui.click("atlas-sprite");
    ui.update(|s| s.invoke_load_textures(vec![path.display().to_string()]));
    wait_for_import(&mut ui)?;
    edit(&mut ui, "atlas-cols", 4);
    edit(&mut ui, "atlas-frames", 2);
    edit(&mut ui, "atlas-zoom", 190);
    ui.click("atlas-apply");
    ui.click("clip-open");
    assert!(
        ui.component().get_atlas_form().library,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_sprite_clip_name(), "Idle");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().clip_count,
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("clip-new");
    ui.update(|s| s.set_sprite_clip_name("Swing".into()));
    edit(&mut ui, "atlas-first", 2);
    edit(&mut ui, "atlas-ticks", 1);
    ui.click("clip-mode");
    ui.click("clip-primary");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().clip_count,
        2,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.set_sprite_clip_name("Idle".into()));
    ui.click("atlas-apply");
    assert!(ui.component().get_failed());
    ui.update(|s| s.set_sprite_clip_name("Cast".into()));
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().original,
        "Cast",
        "{}",
        ui.component().get_notice()
    );
    ui.click("clip-back");
    assert_eq!(ui.component().get_sprite_clip_name(), "Idle");
    assert!(!ui.component().get_atlas_form().primary);
    ui.click("clip-next");
    assert_eq!(ui.component().get_sprite_clip_name(), "Cast");
    assert!(ui.component().get_atlas_form().primary);
    ui.click("atlas-close");
    ui.click("all-save");
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let saved = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    assert_eq!(
        saved.scene.components(id).unwrap()["Flipbook"]["active"],
        "Cast"
    );
    let (mut play, _scope) = studio::open_project(&root, true)?;
    assert_eq!(
        saved.scene.components(id).unwrap()["CameraTarget2D"]["zoom"],
        "190"
    );
    assert!((play.get_board_zoom() - 1.9).abs() < 1.0e-12);
    assert_eq!(play.get_stamps()[0].frame, 2);
    play.invoke_action("step".into());
    assert_eq!(play.get_stamps()[0].frame, 3);
    Ok(())
}

#[test]
fn motion_library_actions_are_undoable_and_export_an_independent_graph()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::graph::motion::MotionSet;
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("Actions.xrgame");
    projects::create(&project, "arena")?;
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    let asset = tmp.path().join("Movement.xrmotion");
    ui.set_motion_file(asset.to_string_lossy().into_owned());
    ui.invoke_action("motion-library-export".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let mut library = MotionSet::decode(&std::fs::read(&asset)?)?;
    assert!(!ui.get_dirty());
    library.group("main", "move", 1, &[1, 2])?;
    library.regions.get_mut("move").unwrap().links[0].guard = xrack_game::graph::Guard::After(3);
    std::fs::write(&asset, library.encode()?)?;
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!(ui.get_dirty());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("motion-library-detach".into());
    assert!(ui.get_dirty());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    let map =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("arena.xrscene"))?)?;
    assert_eq!(&map.scene.motion_sets["Movement"], &library);
    let source =
        studio::play::read::<xrack_game::graph::motion::MotionSource>(&map, 1, "MotionSource")
            .unwrap();
    assert_eq!(source.key, "Movement");
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let mut broken = library.clone();
    broken.regions.get_mut("move").unwrap().states[0].clip = "Unavailable".into();
    std::fs::write(&asset, broken.encode()?)?;
    ui.invoke_action("motion-library-import".into());
    assert!(
        ui.get_failed() && ui.get_notice().contains("Unavailable"),
        "{}",
        ui.get_notice()
    );
    assert!(!ui.get_dirty());
    drop((ui, _scope));
    std::fs::remove_file(&asset)?;
    let game = tmp.path().join("game");
    let report = studio::preflight_project(
        &project,
        studio::GameProfile::new()?,
        studio::Preflight {
            target: "content",
            ticks: 145,
            output: Some(&game),
            patch: None,
            host: None,
        },
        |_, _, _| unreachable!(),
    );
    assert!(report.ready(), "{}", report.json()?);
    let data: serde_json::Value = serde_json::from_str(&report.json()?)?;
    let trace = &data["replay"]
        .as_array()
        .unwrap()
        .iter()
        .find(|level| level["level"] == "arena")
        .unwrap()["motion"];
    assert_eq!(trace["actors"], 2);
    assert_eq!(trace["steps"], 145);
    assert_eq!(trace["poses"], 290);
    assert!(trace["events"].as_u64().unwrap() > 4);
    assert!(trace["joint_samples"].as_u64().unwrap() > 290);
    let installed =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(game.join("arena.xrscene"))?)?;
    assert_eq!(&installed.scene.motion_sets["Movement"], &library);

    // Load the documented asset via the editor, without a generated skeleton
    // or an alternate description of its transitions.
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    std::fs::write(&asset, include_bytes!("../samples/hero.xrmotion"))?;
    ui.set_motion_file(asset.to_string_lossy().into_owned());
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("motion-region-open".into());
    assert_eq!(ui.get_motion_region_rows().len(), 3);
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let hero =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("arena.xrscene"))?)?;
    let graph = hero.scene.motion_sets["Hero"].compile()?.graph;
    use xrack_game::animation::Pose;
    assert_eq!(graph.transition(2, Pose::Hurt, 0).unwrap().to, 4);
    assert_eq!(graph.transition(1, Pose::Cast, 0).unwrap().to, 3);
    assert_eq!(graph.transition(3, Pose::Idle, 20).unwrap().to, 1);
    studio::check_project(&project, 24)?;
    Ok(())
}
