use super::*;

#[test]
fn component_controls_and_visual_tools_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("inspector-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    ui.click("rotate-tool");
    drag(&mut ui, [457., 340.], [547., 340.])?;
    assert_eq!(ui.component().get_points()[0].yaw, 30.);
    ui.click("scale-tool");
    drag(&mut ui, [457., 340.], [507., 340.])?;
    assert_eq!(ui.component().get_points()[0].size_factor, 1.25);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].size_factor, 1.);
    ui.click("redo");
    ui.click("inspect");
    ui.click("next-component");
    assert!(
        ui.component()
            .get_component_name()
            .starts_with("Appearance")
    );
    assert_eq!(ui.component().get_fields()[0].value, "30");
    field(&mut ui, 0, "field-more");
    assert_eq!(ui.component().get_points()[0].yaw, 45.);
    ui.click("next-component");
    assert!(ui.component().get_component_name().starts_with("Collider"));
    ui.click("toggle-component");
    assert_eq!(ui.component().get_points()[0].collider_size, 0.8);
    field(&mut ui, 0, "field-switch");
    assert!(!ui.component().get_points()[0].round_body);
    field(&mut ui, 1, "field-more");
    assert_eq!(ui.component().get_points()[0].collider_size, 1.);
    ui.click("body-tool");
    ui.click("save");
    ui.click("play");
    ui.click("step-one");
    assert!(
        display_status(ui.component()).contains("2 rigid bodies"),
        "{}",
        ui.component().get_notice()
    );
    ui.click("stop");
    ui.click("toggle-component");
    assert_eq!(ui.component().get_points()[0].collider_size, 0.);
    let (saved, _scope) = studio::open(&file, &[])?;
    let point = &saved.get_points()[0];
    assert_eq!(
        (
            point.yaw,
            point.size_factor,
            point.collider_size,
            point.round_body
        ),
        (45., 1.25, 1., false)
    );
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn freeform_number_commit_and_rejected_edit_keep_the_document_consistent()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("xrack-typed-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("-4");
    assert_eq!(
        ui.scene().find("value-input").unwrap().text("text"),
        Some("-4")
    );
    field(&mut ui, 1, "value-input");
    assert_eq!(
        ui.component().get_fields()[0].value,
        "-4",
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.focused(), Some("value-input"));
    ui.fill_focused("123");
    field(&mut ui, 0, "value-input");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_fields()[1].value, "0");
    ui.click("undo");
    assert!(!ui.component().get_attached());
    ui.click("redo");
    assert_eq!(
        ui.component().get_fields()[0].value,
        "-4",
        "{}",
        ui.component().get_notice()
    );
    Ok(())
}

#[test]
fn released_drag_is_one_edit_and_cancel_discards_its_preview()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("preview-drag-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    ui.click("rotate-tool");
    let send = |ui: &mut UiDriver<Studio>, phase, at| {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at,
        })
    };
    for (release, expected) in [(970., 0.), (547., 30.)] {
        send(&mut ui, ContactPhase::Down, [457., 340.])?;
        send(&mut ui, ContactPhase::Move, [502., 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, 15.);
        send(&mut ui, ContactPhase::Move, [547., 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, 30.);
        send(&mut ui, ContactPhase::Up, [release, 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, expected);
    }
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    Ok(())
}

#[test]
fn live_inspector_saves_restores_and_never_changes_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-save-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let map = dir.join("test.xrscene");
    let (app, _scope) = studio::open(&map, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Patrol")?;
    ui.click("toggle-component");
    ui.click("save");
    let original = std::fs::read(&map)?;
    let start = ui.component().get_points()[0].x;
    ui.click("play");
    ui.click("live-edit");
    assert!(ui.component().get_live() && ui.component().get_paused());
    field(&mut ui, 1, "field-more");
    assert_eq!(ui.component().get_fields()[1].value, "4");
    for _ in 0..20 {
        ui.click("step-one");
    }
    let saved = ui.component().get_points()[0].x;
    assert!((saved - start - 1.6).abs() < 1e-8);
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let save = map.with_extension("xrsave");
    assert!(save.is_file());
    for _ in 0..30 {
        ui.click("step-one");
    }
    let expected = ui.component().get_points()[0].clone();
    ui.click("stop");
    assert_eq!(ui.component().get_fields()[1].value, "3");
    assert!(!ui.component().get_dirty());
    assert_eq!(std::fs::read(&map)?, original);
    let (app, _scope) = studio::open(&map, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("play");
    ui.click("restore-game");
    assert!(
        ui.component().get_paused(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_points()[0].x, saved);
    assert!(display_status(ui.component()).contains("Frame 20"));
    for _ in 0..30 {
        ui.click("step-one");
    }
    let actual = ui.component().get_points()[0].clone();
    assert_eq!((actual.x, actual.z), (expected.x, expected.z));
    std::fs::write(&save, b"damaged")?;
    ui.click("restore-game");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points()[0].z, actual.z);
    assert!(display_status(ui.component()).contains("Frame 50"));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn catalog_custom_components_dependencies_and_batch_history()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Component, Reflect};
    #[derive(Component, Reflect, Default, Clone)]
    struct Traits {
        rank: u32,
    }
    #[derive(Component, Reflect, Default, Clone)]
    struct Stats {
        #[inspect(label = "Run speed", max = 2)]
        speed: i32,
    }
    let file = std::env::temp_dir().join(format!("registered-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open_with(&file, &[], |r| {
        r.register::<Stats>("Stats")?;
        r.register::<Traits>("Traits")?;
        r.require("Stats", "Traits")
    })?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Stats")?;
    ui.click("toggle-component");
    field(&mut ui, 0, "field-more");
    ui.click("copy-component");
    lookup(&mut ui, "Traits")?;
    assert!(ui.component().get_attached());
    ui.click("toggle-component");
    assert!(ui.component().get_failed());
    lookup(&mut ui, "Stats")?;
    ui.update(|app| app.invoke_send("select".into(), 2., 0., 0., 0.));
    ui.click("paste-component");
    assert_eq!(ui.component().get_fields()[0].value, "1");
    field(&mut ui, 0, "field-more");
    ui.click("multi");
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_selected_count(), 2);
    field(&mut ui, 0, "field-more");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_fields()[0].value, "1");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("0");
    ui.tab();
    ui.click("save");
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    for id in [1, 2] {
        let data = saved.scene.components(id).unwrap();
        assert_eq!(data["Stats"]["speed"], "0");
        assert!(data.contains_key("Traits"));
    }
    ui.click("undo");
    ui.click("save");
    let restored = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    assert_eq!(restored.scene.components(1).unwrap()["Stats"]["speed"], "1");
    assert_eq!(restored.scene.components(2).unwrap()["Stats"]["speed"], "2");
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn spatial_inspector_round_trips_through_play_and_the_scene_report()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Spatial.xrgame");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut drv = UiDriver::headless(app, Size::new(1600., 960.));
    drv.click("enable-spatial");
    assert_eq!(
        drv.component().get_axes_input().len(),
        9,
        "{}",
        drv.component().get_notice()
    );
    drv.update(|app| {
        for (key, value) in [
            ("x", "-3.125"),
            ("y", "1.75"),
            ("roll", "17.5"),
            ("scale_x", "1.25"),
            ("scale_z", "0.8"),
        ] {
            app.invoke_edit_transform(1, key.into(), value.into());
            assert!(!app.get_failed(), "{}", app.get_notice());
        }
        app.invoke_edit_transform(1, "scale_x".into(), "0".into());
        assert!(app.get_failed());
        assert_eq!(app.get_axes_input()[6].value, "1.25");
        app.invoke_action("undo".into());
        assert_eq!(app.get_axes_input()[8].value, "2.6");
        app.invoke_action("redo".into());
        app.invoke_action("save".into());
        assert!(!app.get_dirty(), "{}", app.get_notice());
    });
    let file = root.join("arena.xrscene");
    let saved = std::fs::read(&file)?;
    let map = xrack_game::map::WorldMap::from_scene(&saved)?;
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("spatial-scene.xrscene"),
            &saved,
        )?;
    }
    let pose = map.transform3d(1)?.ok_or("Missing pose")?;
    assert_eq!(
        [pose.x, pose.y, pose.roll, pose.scale_x, pose.scale_z],
        [-3.125, 1.75, 17.5, 1.25, 0.8]
    );
    let report: serde_json::Value = serde_json::from_str(&studio::audit_scenes(&root)?)?;
    assert_eq!(report["scenes"]["arena"]["non_uniform"], 1);
    assert_eq!(
        report["scenes"]["arena"]["stale_anchors"],
        serde_json::json!([])
    );
    assert_eq!(std::fs::read(&file)?, saved);
    drop(drv);
    drop(_scope);
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    assert_eq!(app.get_axes_input().len(), 9);
    assert_eq!(app.get_axes_input()[0].value, "-3.125");
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    let point = app
        .get_points()
        .into_iter()
        .find(|p| p.actor_key == 1)
        .ok_or("actor missing")?;
    assert!((point.axis_scale.x - 1.25).abs() < 1e-6);
    assert!((point.base_y - 1.75).abs() < 1e-6);
    assert!((point.roll - 17.5).abs() < 1e-6);
    app.invoke_action("stop".into());
    assert_eq!(std::fs::read(&file)?, saved);
    Ok(())
}

#[test]
fn numeric_transforms_are_atomic_and_views_belong_to_each_tab()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-poses-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let original = app.get_axes_input();
    assert_eq!(original.len(), 7);
    app.invoke_edit_transform(1, "x".into(), "312".into());
    assert_eq!(app.get_axes_input()[0].value, "312");
    app.invoke_edit_transform(1, "yaw".into(), "45".into());
    assert_eq!(app.get_axes_input()[4].value, "45");
    app.invoke_edit_transform(1, "scale".into(), "999".into());
    assert!(app.get_failed());
    app.invoke_action("undo".into());
    assert_eq!(app.get_axes_input()[4].value, original[4].value);
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    app.invoke_send("zoom".into(), 1., 0., 0., 0.);
    app.invoke_action("projection".into());
    let height = app.get_view_height();
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_action("flat".into());
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(height, app.get_view_height());
    assert!(app.get_preview() && app.get_perspective());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_edit_transform(1, "x".into(), "321".into());
    assert!(app.get_failed());
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn property_inspector_filters_pins_and_commits_only_valid_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Appearance.yaw".into());
    app.invoke_action("details-open".into());
    assert!(app.get_details_active(), "{}", app.get_notice());
    assert_eq!(app.get_details_kind(), 1);
    let old = app.get_details_value();
    let windows = app.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(windows[0].mount().unwrap(), Size::new(744., 517.));
    ui.click("detail-star");
    assert!(app.get_details_starred());
    app.invoke_send("details-number".into(), 72., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "72", "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 72.);
    app.invoke_send("details-number".into(), 999., 0., 0., 0.);
    assert!(app.get_failed());
    assert_eq!(app.get_details_value(), "72");
    app.invoke_action("undo".into());
    assert_eq!(app.get_details_value(), old);
    app.set_details_search("Appearance.scale".into());
    app.invoke_action("details-filter".into());
    assert_eq!(app.get_details_choices().len(), 4);
    app.invoke_send("details-option".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "100");
    app.set_details_search(String::new());
    app.invoke_action("details-stars".into());
    assert_eq!(app.get_details_rows().len(), 1);
    app.invoke_action("play".into());
    assert!(app.get_details_lock());
    app.invoke_send("details-number".into(), 20., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_action("stop".into());
    assert_eq!(app.get_details_value(), old);
    Ok(())
}

#[test]
fn details_clipboard_and_reset_are_atomic_on_a_mixed_selection()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Appearance.yaw".into());
    app.invoke_action("details-open".into());
    app.invoke_send("details-number".into(), 72., 0., 0., 0.);
    app.invoke_action("details-copy".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    assert!(app.get_details_pasteable());
    app.invoke_action("details-paste".into());
    assert_eq!(app.get_details_value(), "72");
    app.invoke_send("details-number".into(), 32., 0., 0., 0.);
    app.invoke_action("multi".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    assert!(app.get_details_mixed());
    app.invoke_action("details-copy".into());
    assert!(app.get_failed());
    app.invoke_action("details-reset".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 0.);
    assert_eq!(app.get_points()[1].yaw, 0.);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].yaw, 72.);
    assert_eq!(app.get_points()[1].yaw, 32.);
    Ok(())
}

#[test]
fn catalog_counts_unplaced_assets_and_reviews_unrelated_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("catalog");
    projects::create(&root, "arena")?;
    let path = root.join("assets.json");
    std::fs::copy(
        root.join("assets/prism.gltf"),
        root.join("assets/unassigned.gltf"),
    )?;
    let manifest=std::fs::read_to_string(&path)?.replacen(r#""assets": {"#,r#""assets": {"unassigned.gltf":{"file":"assets/unassigned.gltf","inputs":["assets/unassigned.gltf"],"revision":1},"#,1);
    std::fs::write(path, manifest)?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_open_workbench();
    app.set_work_query("!shift".into());
    app.invoke_action("wb-search".into());
    assert!(!app.get_work_rows().is_empty());
    app.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_panel(), 8, "{}", app.get_notice());
    assert!(!app.get_plugin_staged() && !app.get_dirty());
    app.invoke_action("close-panel".into());
    app.invoke_open_drawer();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("batch-toggle");
    assert_eq!(ui.component().get_unused_count(), 1);
    ui.click("batch-unused-only");
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(
        ui.component().get_content_items()[0].name,
        "unassigned.gltf"
    );
    ui.click("batch-unused-only");
    ui.click("batch-select");
    assert_eq!(ui.component().get_batch_count(), 3);
    ui.click("batch-review");
    let review = ui.component().get_work_data();
    assert!(
        review.review_import && review.info.contains("3 models"),
        "{} {}",
        review.info,
        ui.component().get_notice()
    );
    ui.click("impact-apply");
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_dirty());
    Ok(())
}

#[test]
fn inline_inspector_marks_mixed_values_filters_and_resets_one_transaction()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("inspector");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_edit_transform(1, "yaw".into(), "72".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_edit_transform(2, "yaw".into(), "32".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Appearance")?;
    ui.click("multi");
    ui.update(|u| u.invoke_send("select".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_selected_count(), 2);
    ui.click("changed-fields");
    ui.click("find-field");
    ui.fill_focused("yaw");
    let fields = ui.component().get_fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].key, "yaw");
    assert!(fields[0].mixed && fields[0].modified);
    assert_eq!(ui.node("value-input").text("text").unwrap_or_default(), "");
    field(&mut ui, 0, "field-reset");
    assert!(ui.component().get_fields().is_empty());
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    assert_eq!(ui.component().get_points()[1].yaw, 0.);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 72.);
    assert_eq!(ui.component().get_points()[1].yaw, 32.);
    assert!(ui.component().get_fields()[0].mixed);
    ui.click("expand-fields");
    assert!(ui.component().get_details_open());
    ui.click("show-quick-add");
    assert!(ui.can_hit("find-asset"));
    ui.click("close-quick-add");
    assert!(!ui.can_hit("find-asset"));
    Ok(())
}

#[test]
fn external_numeric_plugin_previews_then_applies_one_selected_value()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("Arena.xrgame");
    projects::create(&project, "arena")?;
    let plugin =
        studio::ProcessPlugin::new(std::path::Path::new(&std::env::var("XRACK_TEST_TUNE")?))?;
    let (mut ui, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("plugin".into());
    ui.invoke_action("plugin-preview".into());
    assert!(ui.get_plugin_staged(), "{}", ui.get_notice());
    assert!(!ui.get_dirty());
    ui.invoke_action("plugin-run".into());
    assert!(ui.get_dirty(), "{}", ui.get_notice());
    ui.invoke_data_action("open".into(), 0, "Attributes".into());
    assert_eq!(ui.get_tuning().value, "205");
    ui.invoke_data_action("pick".into(), 5, String::new());
    assert_eq!(ui.get_tuning().value, "180");
    ui.invoke_data_action("close".into(), 0, String::new());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    Ok(())
}
