use super::*;

#[test]
fn play_edits_are_isolated_and_project_reopens_without_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-export-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("game.xrscene");
    let obj = dir.join("hut.obj");
    let mat = dir.join("hut.mtl");
    std::fs::write(&mat, "newmtl clay\nKd 0.2 0.5 0.4\n")?;
    std::fs::write(
        &obj,
        "mtllib hut.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl clay\nf 1 2 3\n",
    )?;
    let (app, _scope) = studio::open(&path, std::slice::from_ref(&obj))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    let x = ui.component().get_points()[0].x;
    drag(&mut ui, [457., 340.], [489., 340.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_points()[0].x > x + 1.);
    ui.click("inspect");
    field(&mut ui, 0, "field-more");
    field(&mut ui, 1, "field-more");
    field(&mut ui, 2, "field-switch");
    assert!(
        ui.component().get_fields()[2].value == "true",
        "{}",
        ui.component().get_inspector()
    );
    ui.click("save");
    let x = ui.component().get_points()[0].x;
    let child = ui.component().get_points()[1].x;
    let y = ui.component().get_points()[0].oy;
    ui.click("play");
    assert!(
        ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("play");
    assert!(ui.component().get_paused());
    for _ in 0..5 {
        ui.click("step-one");
    }
    assert!(ui.component().get_points()[0].x > x);
    assert!(ui.component().get_points()[0].oy < y);
    assert!(
        (ui.component().get_points()[1].x - child - (ui.component().get_points()[0].x - x)).abs()
            < 1e-5
    );
    field(&mut ui, 0, "field-more");
    assert!(ui.component().get_failed());
    ui.click("stop");
    assert_eq!(ui.component().get_points()[0].x, x);
    assert!(!ui.component().get_dirty());
    ui.click("export-project");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("export-project");
    assert!(ui.component().get_failed());
    std::fs::remove_file(obj)?;
    std::fs::remove_file(mat)?;
    let project = dir.join("game.xrgame");
    let (reopened, _scope) = studio::open_project(&project, true)?;
    assert!(reopened.get_playing());
    assert_eq!(reopened.get_points()[0].oy, y);
    assert!(
        reopened
            .get_library()
            .iter()
            .any(|a| a.label.contains("hut.obj"))
    );
    std::fs::remove_file(project.join("assets/0000/hut.mtl"))?;
    assert!(studio::open_project(&project, true).is_err());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn clock_drives_spawn_and_pause_freezes_it() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("clock-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let start = ui.component().get_points().last().unwrap().clone();
    ui.click("play");
    drag(&mut ui, [601., 271.], [601., 271.])?;
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    let moved = ui.component().get_points().last().unwrap().clone();
    assert!(
        moved.x > start.x && moved.z < start.z,
        "{}",
        ui.component().get_status()
    );
    ui.click("play");
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    assert_eq!(ui.component().get_points().last().unwrap().z, moved.z);
    ui.click("stop");
    assert_eq!(ui.component().get_points().last().unwrap().z, start.z);
    Ok(())
}

#[test]
fn patrol_route_editor_updates_nested_rows_and_simulates() -> Result<(), Box<dyn std::error::Error>>
{
    let path = std::env::temp_dir().join(format!("route-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    for _ in 0..3 {
        ui.click("next-component");
    }
    assert!(ui.component().get_component_name().starts_with("Patrol"));
    assert!(!ui.component().get_attached());
    ui.click("waypoint");
    drag(&mut ui, [525., 335.], [525., 335.])?;
    assert_eq!(ui.component().get_knots().len(), 1);
    assert_eq!(ui.component().get_fields()[0].key, "points[0].x");
    assert_eq!(ui.component().get_fields()[0].value, "4");
    drag(&mut ui, [525., 455.], [525., 455.])?;
    ui.click("waypoint");
    assert_eq!(ui.component().get_knots().len(), 2);
    assert_eq!(ui.component().get_fields()[1].value, "6");
    drag(&mut ui, [525., 455.], [565., 455.])?;
    assert_eq!(ui.component().get_fields()[0].value, "6");
    ui.click("undo");
    assert_eq!(ui.component().get_fields()[0].value, "4");
    ui.click("earlier");
    assert_eq!(ui.component().get_fields()[1].key, "points[0].z");
    assert_eq!(ui.component().get_fields()[1].value, "6");
    ui.click("later");
    ui.click("drop-point");
    assert_eq!(ui.component().get_knots().len(), 1);
    ui.click("undo");
    assert_eq!(ui.component().get_knots().len(), 2);
    ui.click("prev-fields");
    assert_eq!(ui.component().get_fields()[0].key, "mode");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "ping-pong");
    field(&mut ui, 0, "field-reset");
    assert_eq!(ui.component().get_fields()[0].value, "loop");
    ui.click("next-fields");
    field(&mut ui, 2, "field-more");
    assert_eq!(ui.component().get_fields()[2].value, "5");
    ui.click("save");
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let fields = &map.scene.components(1).unwrap()["Patrol"];
    assert_eq!(fields["points[0].wait"], "5");
    assert_eq!(fields["points[1].z"], "6");
    let start = ui.component().get_points()[0].clone();
    ui.click("play");
    ui.click("step-one");
    let after = ui.component().get_points()[0].clone();
    assert!(after.x > start.x);
    assert_eq!(after.z, start.z);
    ui.click("stop");
    assert_eq!(ui.component().get_points()[0].x, start.x);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn unsupported_collider_records_are_rejected_without_replacing_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let path = std::env::temp_dir().join(format!("old-collider-{}.xrscene", std::process::id()));
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    let id = map.place("box", [64, 64])?;
    map.set_components(
        id,
        [(
            "Collider".into(),
            [
                ("sphere".into(), "false".into()),
                ("radius".into(), "80".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    let unsupported = map.to_scene()?;
    std::fs::write(&path, &unsupported)?;
    assert!(studio::open(&path, &[]).is_err());
    assert_eq!(std::fs::read(&path)?, unsupported);
    map.set_components(
        id,
        [(
            "Collider".into(),
            [
                ("$version".into(), "2".into()),
                ("shape".into(), "box".into()),
                ("radius".into(), "80".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(&path, map.to_scene()?)?;
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert!(!ui.component().get_dirty());
    assert!(!ui.component().get_points()[0].round_body);
    map.set_components(
        id,
        [("Collider".into(), [("$version".into(), "99".into())].into())].into(),
    )?;
    let future = map.to_scene()?;
    std::fs::write(&path, &future)?;
    ui.click("files");
    ui.click("reload");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points()[0].collider_size, 1.6);
    ui.click("save");
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&path)?, future);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn behavior_payloads_drive_a_timed_action_and_optional_deadline()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("behavior-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Behavior")?;
    ui.click("toggle-component");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[1].key, "trigger.delay.ticks");
    field(&mut ui, 1, "field-more");
    field(&mut ui, 2, "field-switch");
    ui.click("next-fields");
    assert_eq!(ui.component().get_fields()[0].key, "action.follow.0");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "2");
    field(&mut ui, 1, "field-switch");
    field(&mut ui, 2, "value-input");
    ui.fill_focused("14");
    ui.tab();
    ui.click("save");
    let start = ui.component().get_points()[0].x;
    ui.click("play");
    assert!(
        ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..10 {
        ui.click("step-one");
    }
    assert_eq!(ui.component().get_points()[0].x, start);
    for _ in 0..4 {
        ui.click("step-one");
    }
    let end = ui.component().get_points()[0].x;
    assert!(end > start);
    ui.click("step-one");
    assert_eq!(ui.component().get_points()[0].x, end);
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn savegame_continues_manual_destination_and_falling_body() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = std::env::temp_dir().join(format!("checkpoint-motion-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let map = dir.join("physics.xrscene");
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_action("properties".into());
    for _ in 0..4 {
        app.invoke_send("adjust".into(), 1., 1., 0., 0.);
    }
    app.invoke_send("adjust".into(), 2., 1., 0., 0.);
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    app.invoke_send("canvas".into(), 400., 250., 400., 250.);
    for _ in 0..9 {
        app.invoke_action("step".into());
    }
    app.invoke_action("save-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..10 {
        app.invoke_action("step".into());
    }
    let expected = app.get_points();
    app.invoke_action("restore-game".into());
    assert!(
        app.get_paused() && !app.get_failed(),
        "{}",
        app.get_notice()
    );
    for _ in 0..10 {
        app.invoke_action("step".into());
    }
    let after = app.get_points();
    assert!((after[0].oy - expected[0].oy).abs() < 1e-5);
    assert_eq!(after[10].x, expected[10].x);
    assert_eq!(after[10].z, expected[10].z);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn edit_rules_cast_checkpoint_and_profile_with_actual_controls()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::KeyEvent;
    let root = std::env::temp_dir().join(format!("studio-combat-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    drag(&mut ui, [55., 177.], [55., 177.])?;
    ui.click("logic-tab");
    assert_eq!(ui.component().get_rules().len(), 3);
    field(&mut ui, 0, "rule-task");
    assert_ne!(ui.component().get_rules()[0].task, "Cast ability");
    ui.click("undo");
    assert_eq!(ui.component().get_rules()[0].task, "Cast ability");
    ui.click("add-rule");
    assert_eq!(ui.component().get_rules().len(), 4);
    ui.click("raise-rule");
    assert!(ui.component().get_rules()[2].chosen);
    ui.click("delete-rule");
    assert_eq!(ui.component().get_rules().len(), 3);
    ui.click("motion-view");
    ui.click("transitions");
    assert_eq!(ui.component().get_fields()[0].key, "stride_ticks");
    ui.click("close-panel");
    ui.click("play");
    ui.click("cast");
    ui.click("step-one");
    let first = ui.component().get_points()[1].health;
    assert!(first > 0. && first < 1.);
    ui.click("cast");
    assert!(ui.component().get_failed());
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..6 {
        ui.click("step-one");
    }
    let pose = ui.component().get_points()[1].clone();
    ui.click("restore-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..6 {
        ui.click("step-one");
    }
    let replay = ui.component().get_points()[1].clone();
    assert_eq!(
        (pose.health, pose.x, pose.clip_time, pose.blend),
        (replay.health, replay.x, replay.clip_time, replay.blend)
    );
    ui.click("debug-tab");
    ui.click("step-one");
    assert!(ui.component().get_entity_info().contains("Brain"));
    assert!(ui.component().get_timings().contains("combat.timers"));
    ui.click("render-graph");
    assert_eq!(ui.component().get_panel(), 7);
    assert_eq!(ui.component().get_graph_nodes().len(), 9);
    assert_eq!(ui.component().get_graph_edges().len(), 10);
    assert!(!ui.component().get_graph_attached());
    ui.update(|component| component.invoke_send("render-node".into(), 7., 0., 0., 0.));
    assert!(ui.component().get_graph_info().contains("Coverage mask"));
    ui.click("render-graph");
    assert_eq!(ui.component().get_panel(), 3);
    ui.dispatch_focus_key(
        &KeyEvent {
            key: "F6".into(),
            ..Default::default()
        },
        true,
    );
    assert!(!ui.component().get_has_skill());
    assert!(display_status(ui.component()).contains("Frame 0"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn arena_win_restart_and_inactive_scene_conflict() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-win-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, true)?;
    for _ in 0..6 {
        app.invoke_action("cast".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        for _ in 0..36 {
            app.invoke_action("tick".into());
        }
    }
    assert_eq!(app.get_result(), "Trial complete");
    assert_eq!(app.get_points()[1].health, 0.);
    assert_eq!(app.get_points()[1].clip, "Fallen");
    app.invoke_action("restart".into());
    assert_eq!(app.get_result(), "");
    assert_eq!(app.get_points()[1].health, 1.);
    app.invoke_action("stop".into());
    app.invoke_action("new-scene".into());
    app.invoke_send("scene-change".into(), -1., 0., 0., 0.);
    let conflicting = root.join("level-01.xrscene");
    std::fs::write(&conflicting, "external")?;
    app.invoke_action("save".into());
    assert!(app.get_failed());
    assert_eq!(std::fs::read_to_string(&conflicting)?, "external");
    assert!(!std::fs::read_to_string(root.join("scenes.json"))?.contains("level-01"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn spawned_actor_survives_a_checkpoint_and_can_be_recycled()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("live-pool-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, true)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let count = ui.component().get_points().len();
    ui.click("retire-instance");
    assert!(ui.component().get_failed());
    ui.click("spawn-instance");
    assert_eq!(
        ui.component().get_points().len(),
        count + 1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("step-one");
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("retire-instance");
    assert_eq!(ui.component().get_points().len(), count);
    ui.click("restore-game");
    assert_eq!(
        ui.component().get_points().len(),
        count + 1,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|c| c.invoke_send("select".into(), 13., 0., 0., 0.));
    ui.click("retire-instance");
    ui.click("spawn-instance");
    assert!(ui.component().get_pool_info().contains("Reuse 1"));
    ui.click("stop");
    assert_eq!(ui.component().get_points().len(), count);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn formation_order_restores_a_moving_squad_in_place() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("squad-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, true)?;
    let count = app.get_points().len();
    app.invoke_action("ally".into());
    assert_eq!(app.get_points().len(), count + 1, "{}", app.get_notice());
    app.invoke_send("canvas".into(), 0., 0., 230., 310.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..8 {
        app.invoke_action("step".into());
    }
    let saved = app.get_points();
    app.invoke_action("save-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..24 {
        app.invoke_action("step".into());
    }
    let expected = app.get_points();
    app.invoke_action("restore-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..24 {
        app.invoke_action("step".into());
    }
    let restored = app.get_points();
    for i in [0, count] {
        assert_ne!(saved[i].z, expected[i].z);
        assert_eq!(
            (restored[i].x, restored[i].z),
            (expected[i].x, expected[i].z)
        );
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn author_road_undo_reload_and_bake() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("roads-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&path, &[])?;
    app.invoke_action("flat".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("road".into());
    assert!(app.get_connecting());
    app.invoke_send("select".into(), 3., 0., 0., 0.);
    assert!(app.get_failed() && app.get_lane_lines().is_empty());
    app.invoke_action("road".into());
    app.invoke_send("select".into(), 4., 0., 0., 0.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    let path_data = app.get_lane_lines();
    assert!(!path_data.is_empty() && !app.get_cell_lines().is_empty());
    app.invoke_action("undo".into());
    assert!(app.get_lane_lines().is_empty());
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let (mut again, _scope2) = studio::open(&path, &[])?;
    again.invoke_action("flat".into());
    again.invoke_action("districts".into());
    assert_eq!(again.get_lane_lines(), path_data);
    again.invoke_action("play".into());
    assert!(again.get_playing());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn paused_spawn_becomes_an_undoable_registered_prefab() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    projects::create(&dir, "empty")?;
    let profile = studio::GameProfile::new()?.with::<rotor::RotorModule>()?;
    let path = dir.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = Default::default();
    profile.attach_data(&mut data, "Rotor")?;
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project_with_profile(&dir, true, profile.clone())?;
    app.invoke_action("keep-spawn".into());
    assert!(app.get_failed() && app.get_playing());
    app.invoke_action("spawn".into());
    assert!(app.get_can_keep_spawn());
    app.invoke_action("keep-spawn".into());
    assert!(app.get_failed() && app.get_playing());
    app.invoke_action("pause".into());
    app.invoke_action("step".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("keep-spawn");
    assert!(
        !ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_linked_prefab());
    ui.click("undo");
    assert_eq!(ui.component().get_points().len(), 1);
    ui.click("redo");
    assert_eq!(ui.component().get_points().len(), 2);
    ui.click("save");
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(map.scene.prefabs().len(), 1);
    let fields = map.scene.components(map.objects[1].id).unwrap();
    assert_eq!(fields["Rotor"]["angle"], "7");
    assert!(!fields.keys().any(|name| name.starts_with("studio.")));
    assert_eq!(studio::check_project_with_profile(&dir, 2, profile)?, 2);
    Ok(())
}

#[test]
fn failed_frame_readback_blocks_publication_for_the_whole_project() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("arena.xrgame");
    let output = temp.path().join("release");
    projects::create(&project, "arena")?;
    let report = studio::preflight_with_frames(
        &project,
        studio::GameProfile::new()?,
        studio::Preflight {
            target: "content",
            ticks: 2,
            host: None,
            output: Some(&output),
            patch: None,
        },
        |_, _, _| panic!("An authored project should not launch a connected host"),
        Some(&mut |_| Err(std::io::Error::other("GPU unavailable"))),
        None,
    );
    assert!(!report.ready());
    assert!(!output.exists());
    let result: serde_json::Value = serde_json::from_str(&report.json()?)?;
    assert_eq!(result["published"], false);
    assert_eq!(result["replay"].as_array().unwrap().len(), 2);
    for name in result["levels"].as_array().unwrap() {
        assert!(
            result["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|check| check["level"] == *name
                    && check["stage"] == "studio_frame"
                    && check["error"] == "GPU unavailable"),
            "{result}"
        );
    }
    Ok(())
}

#[test]
fn vector_motor_ports_match_native_callbacks_and_restore() -> std::io::Result<()> {
    use std::{cell::Cell, rc::Rc, time::Duration};
    use xrack_ecs::Inspection;
    use xrack_game::{map::WorldMap, physics::CharacterMotor};
    use xrack_runtime::Vector3D;

    let mut native = motor_ui::ActorLogic::new();
    let velocity = Rc::new(Cell::new(Vector3D::default()));
    let output = velocity.clone();
    native.on_set_velocity(move |v| output.set(v));
    let input = velocity.clone();
    native.on_read_velocity(move || input.get());
    native.invoke_tick(0, 100);
    let v = velocity.get();
    assert_eq!(v, Vector3D::new(2., 0., -1.));

    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let id = map.place("actor", [1500, 1200])?;
    let actor = studio::logic::ActorSource {
        source: include_str!("../samples/motor.xr").into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                studio::logic::NAME.into(),
                Inspection::collect(&actor).stored,
            ),
            (
                "CharacterMotor".into(),
                Inspection::collect(&CharacterMotor::default()).stored,
            ),
        ]
        .into(),
    )?;
    let mut simulation = studio::Simulation::new(map, Default::default(), false)?;
    simulation.advance_to(Duration::from_millis(40))?;
    let loaded = simulation.restored(&simulation.checkpoint()?)?;
    for game in [&simulation, &loaded] {
        let entity = game.session.entity(id).unwrap();
        let motor = game
            .session
            .runtime
            .app
            .world
            .get::<CharacterMotor>(entity)
            .unwrap();
        assert_eq!(motor.velocity, [v.x, v.y, v.z]);
    }
    Ok(())
}

#[test]
fn trial_input_checks_the_entire_clock_and_every_event() -> std::io::Result<()> {
    use std::fs;
    use studio::TrialBatch;
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path();
    fs::write(
        path,
        r#"[{"steps":3,"events":[{"type":"order","x":90,"y":30,"queued":false}]}]"#,
    )?;
    assert_eq!(TrialBatch::read(Some(path), 3)?[0].events.len(), 1);
    assert!(TrialBatch::read(Some(path), 4).is_err());
    for contents in [
        r#"[]"#,
        r#"[{"steps":3,"events":[{"type":"pointer","phase":4,"x":1,"y":0}]}]"#,
        r#"[{"steps":3,"events":[]},{"steps":0,"events":[]}]"#,
        r#"[{"steps":4294967295,"events":[]},{"steps":4,"events":[]}]"#,
    ] {
        fs::write(path, contents)?;
        assert!(TrialBatch::read(Some(path), 3).is_err());
    }
    let full = TrialBatch::read(None, 7200)?;
    assert_eq!(full.len(), 60);
    assert_eq!(full.iter().map(|b| b.steps).sum::<u32>(), 7200);
    let tail = TrialBatch::read(None, 123)?;
    assert_eq!(tail[1].steps, 3);
    assert!(TrialBatch::write_new(path, &tail, 123).is_err());
    assert!(TrialBatch::read(None, 7201).is_err());
    Ok(())
}
