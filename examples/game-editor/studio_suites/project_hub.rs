use super::*;

#[test]
fn watch_applies_complete_imports_and_keeps_dirty_maps() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let dir = std::env::temp_dir().join(format!("watch-editor-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("watch.xrscene");
    let mesh = dir.join("sample.obj");
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    map.place("sample.obj", [64, 64])?;
    std::fs::write(&file, map.to_scene()?)?;
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("files");
    ui.click("watch");
    let first = ui.component().get_points()[0].scale;
    let wait = |ui: &mut UiDriver<Studio>, ready: &dyn Fn(&Studio) -> bool| {
        let start = std::time::Instant::now();
        while !ready(ui.component()) {
            ui.advance_frame(std::time::Duration::from_millis(250));
            assert!(
                start.elapsed().as_secs() < 5,
                "{}",
                ui.component().get_notice()
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    std::fs::write(&mesh, "bad")?;
    wait(&mut ui, &|c| c.get_failed());
    assert_eq!(ui.component().get_points()[0].scale, first);
    std::fs::write(&mesh, "v 0 0 0\nv 10 0 0\nv 0 1 0\nf 1 2 3\n")?;
    wait(&mut ui, &|c| c.get_points()[0].scale < first);
    map.place("oak", [80, 180])?;
    std::fs::write(&file, map.to_scene()?)?;
    wait(&mut ui, &|c| c.get_points().len() == 2);
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    ui.click("right");
    assert!(ui.component().get_dirty());
    map.place("oak", [150, 180])?;
    std::fs::write(&file, map.to_scene()?)?;
    wait(&mut ui, &|c| c.get_notice().contains("Unsaved edits"));
    assert_eq!(ui.component().get_points().len(), 2);
    ui.click("save");
    assert!(ui.component().get_failed());
    assert_eq!(
        WorldMap::from_scene(&std::fs::read(&file)?)?.objects.len(),
        3
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn reloading_logic_rejects_incomplete_batches_and_preserves_runtime_state()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("studio-refresh-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, true)?;
    let path = root.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let set = |map: &mut WorldMap, id: u32, name: &str, key: &str, value: &str| {
        let mut data = map.scene.components(id).unwrap().clone();
        data.get_mut(name).unwrap().insert(key.into(), value.into());
        map.set_components(id, data).unwrap();
    };
    ui.invoke_action("cast".into());
    ui.invoke_action("step".into());
    let position = ui.get_points()[1].x;
    let first = ui.get_points()[1].health;
    assert!(first < 1.);
    set(&mut map, 1, "Skill", "strength", "48");
    set(&mut map, 2, "Brain", "speed", "0");
    std::fs::write(&path, map.to_scene()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(ui.get_failed());
    ui.invoke_send("tune".into(), 2., 0., 0., 0.);
    ui.invoke_action("live".into());
    assert_eq!(ui.get_fields()[2].value, "22");
    set(&mut map, 2, "Brain", "speed", "4");
    std::fs::write(&path, map.to_scene()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_eq!(ui.get_fields()[2].value, "48");
    assert_eq!(ui.get_points()[1].x, position);
    assert_eq!(ui.get_points()[1].health, first);
    assert!(display_status(&ui).contains("Frame 1"));
    ui.invoke_action("cast".into());
    assert!(ui.get_failed(), "cooldown must survive the reload");
    for _ in 0..35 {
        ui.invoke_action("step".into());
    }
    ui.invoke_action("cast".into());
    ui.invoke_action("step".into());
    assert!((first - ui.get_points()[1].health - 56. / 180.).abs() < 1e-6);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn workspace_dependencies_guard_install_rollback_and_uninstall()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("extensions");
    projects::create(&root, "empty")?;
    let file = temp.path().join("ext.json");
    let package = |id: &str, n: u32, deps: &str| {
        format!(
            r#"{{"format":1,"api":1,"id":"{id}","title":"{id}","version":[1,{n},0],"requires":{deps},"entries":[{{"type":"tool","host":"xrack.align","command":"shift","title":"Shift","values":{{"value":1}}}}]}}"#
        )
    };
    let a = package("a", 0, "{}");
    let b = package("b", 1, r#"{"a":{"min":[1,1,0],"before":[2,0,0]}}"#);
    std::fs::write(&file, &b)?;
    assert!(studio::inspect_extension(&root, &file).is_err());
    assert!(studio::extension_catalog()?.contains("xrack.align"));
    let (mut ui, _guard) = studio::open_project(&root, false)?;
    ui.invoke_action("plugin".into());
    ui.invoke_action("package-open".into());
    ui.set_package_path(file.to_string_lossy().into_owned());
    for body in [a, package("a", 1, "{}"), b.clone()] {
        std::fs::write(&file, &body)?;
        studio::inspect_extension(&root, &file)?;
        ui.invoke_action("package-check".into());
        assert!(ui.get_package_pending(), "{}", ui.get_notice());
        ui.invoke_action("package-install".into());
        assert!(!ui.get_failed(), "{}", ui.get_notice());
    }
    ui.invoke_send("package-pick".into(), 0., 0., 0., 0.);
    assert!(ui.get_package_dependencies().contains("by b Use"));
    for action in [
        "package-toggle",
        "package-rollback",
        "package-remove",
        "package-remove",
    ] {
        ui.invoke_action(action.into());
        assert!(ui.get_package_enabled());
        assert!(ui.get_package_name().contains("1.1.0"));
    }
    assert!(ui.get_failed());
    let cyclic = package("a", 2, r#"{"b":{"min":[1,0,0],"before":[2,0,0]}}"#);
    for body in [
        cyclic,
        b.replace(r#""api":1"#, r#""api":9"#),
        package("a", 2, "{}").replace("[1,2,0]", "[2,0,0]"),
    ] {
        std::fs::write(&file, body)?;
        assert!(studio::inspect_extension(&root, &file).is_err());
        ui.invoke_action("package-check".into());
        assert!(ui.get_failed() && !ui.get_package_pending());
    }
    assert_eq!(ui.get_packages().len(), 2);
    assert!(!ui.get_dirty());
    Ok(())
}

#[test]
fn project_center_keeps_pins_and_recovers_without_changing_the_saved_scene()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let config = tmp.path().join("settings");
    let first = tmp.path().join("Harbor.xrgame");
    let second = tmp.path().join("Summit.xrgame");
    let third = tmp.path().join("Orchard.xrgame");
    for root in [&first, &second, &third] {
        projects::create(root, "empty")?;
    }
    let settings = config.to_string_lossy().into_owned();
    let scene = first.join("scene.xrscene");
    let saved = std::fs::read(&scene)?;
    let changed;
    {
        let (mut ui, _scope) = studio::open_project(&first, false)?;
        ui.invoke_request_file("history-init".into(), settings.clone());
        assert!(!ui.get_history_warning());
        let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
        app.update(|ui| ui.invoke_send("move".into(), 1., 0., 0., 0.));
        changed = app.component().get_points()[0].x;
        app.click("files");
        app.click("hub-checkpoint");
        assert!(
            !app.component().get_failed(),
            "{}",
            app.component().get_notice()
        );
        assert!(first.join(".xrack-recovery").exists());
    }
    assert_eq!(saved, std::fs::read(&scene)?);
    let (mut a, _scope_a) = studio::open_project(&second, false)?;
    a.invoke_request_file("history-init".into(), settings.clone());
    assert!(a.get_recent_files()[0].recovery);
    let (mut b, _scope_b) = studio::open_project(&third, false)?;
    b.invoke_request_file("history-init".into(), settings.clone());
    // Window A pins the first project while B's insertion is still absent
    // from A's view. The stale index must never pin a different file.
    a.invoke_request_file("history-pin".into(), "0".into());
    assert_eq!(a.get_recent_files().len(), 2);
    assert!(a.get_recent_files()[0].pinned);
    b.invoke_request_file("history-refresh".into(), String::new());
    assert_eq!(b.get_recent_files()[0].label, "Harbor.xrgame");
    assert!(b.get_recent_files()[0].pinned);
    b.invoke_request_file("history-search".into(), "sUmMiT".into());
    assert_eq!(b.get_recent_files().len(), 1);
    assert_eq!(b.get_recent_files()[0].label, "Summit.xrgame");
    let key = b.get_recent_files()[0].key.to_string();
    b.invoke_request_file("history-remove".into(), key);
    assert!(b.get_recent_files().is_empty());
    assert!(second.join("scene.xrscene").is_file());
    b.invoke_request_file("history-search".into(), String::new());
    b.invoke_request_file("recent".into(), "0".into());
    assert!(b.get_recoverable());
    b.set_hub(true);
    let mut app = UiDriver::headless(b, Size::new(1200., 740.));
    app.click("hub-restore");
    assert!(!app.component().get_hub());
    assert_eq!(app.component().get_points()[0].x, changed);
    assert_eq!(saved, std::fs::read(&scene)?);
    assert!(app.component().get_dirty());
    let (mut fresh, _scope) = studio::open_project(&second, false)?;
    fresh.invoke_request_file("history-init".into(), settings);
    assert!(fresh.get_recent_files()[0].pinned);
    assert_eq!(fresh.get_recent_files()[0].label, "Harbor.xrgame");
    Ok(())
}

#[test]
fn project_history_rejects_bad_metadata_and_keeps_the_current_workspace()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let a = tmp.path().join("A.xrgame");
    let b = tmp.path().join("B.xrgame");
    for p in [&a, &b] {
        projects::create(p, "empty")?;
    }
    let (mut app, _scope) = studio::open_project(&a, false)?;
    let config = tmp.path().to_string_lossy().into_owned();
    app.invoke_request_file("history-init".into(), config.clone());
    app.invoke_request_file("project".into(), b.to_string_lossy().into_owned());
    std::fs::rename(&a, tmp.path().join("renamed"))?;
    app.invoke_request_file("history-refresh".into(), String::new());
    assert!(!app.get_recent_files()[0].available);
    let history = tmp.path().join("recent-v1.json");
    std::fs::write(&history, b"broken")?;
    app.invoke_request_file("history-init".into(), config);
    assert!(app.get_history_warning());
    let id = app.get_focus_id();
    app.invoke_request_file("recent".into(), "0".into());
    assert!(app.get_failed());
    assert_eq!(app.get_focus_id(), id);
    assert_eq!(std::fs::read(&history)?, b"broken");
    Ok(())
}

#[test]
fn game_manifest_requests_explicit_host_without_leaving_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("workspace");
    let game = tmp.path().join("game");
    projects::create(&project, "empty")?;
    let map =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("scene.xrscene"))?)?;
    studio::GameProject {
        game: "editor-demo",
        validate: |_| Ok(()),
    }
    .create(&game, &[("Entry", map)])?;
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.set_can_connect_host(true);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    let before = ui.get_points()[0].x;
    ui.invoke_request_file("project".into(), game.to_string_lossy().into_owned());
    assert!(ui.get_hub(), "{}", ui.get_notice());
    assert_eq!(ui.get_game_folder(), game.canonicalize()?.to_string_lossy());
    let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
    app.click("host-cancel");
    assert!(app.component().get_game_folder().is_empty());
    assert!(app.component().get_dirty());
    assert_eq!(app.component().get_points()[0].x, before);
    Ok(())
}

#[test]
fn studio_tool_search_uses_page_ids_across_languages() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("tools");
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    studio::configure_language(&mut ui, None);
    ui.invoke_select_language("zh-CN".into());
    ui.set_hub(true);
    let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
    app.click("hub-tools");
    assert!(!app.component().get_hub());
    assert_eq!(app.component().get_work_query(), ">");
    assert_eq!(app.component().get_work_rows().len(), 9);
    for query in [">collision", ">physics", ">关节"] {
        app.update(|ui| {
            ui.set_work_query(query.into());
            ui.invoke_action("wb-search".into());
        });
        let rows = app.component().get_work_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, -6);
        assert!(rows[0].label.contains("物理"));
    }
    app.update(|ui| ui.invoke_send("wb-pick".into(), 0., 0., 0., 0.));
    assert_eq!(
        app.component().get_work_mode(),
        6,
        "{}",
        app.component().get_notice()
    );
    Ok(())
}

#[test]
fn stale_recovery_prompt_cannot_discard_a_more_recent_checkpoint()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("workspace");
    projects::create(&folder, "empty")?;
    let (mut writer, _writer) = studio::open_project(&folder, false)?;
    writer.invoke_send("move".into(), 1., 0., 0., 0.);
    writer.invoke_action("checkpoint".into());
    let (mut reader, _reader) = studio::open_project(&folder, false)?;
    assert!(reader.get_recoverable());
    writer.invoke_send("move".into(), 1., 0., 0., 0.);
    writer.invoke_action("checkpoint".into());
    assert!(!writer.get_failed(), "{}", writer.get_notice());
    let draft = folder.join(".xrack-recovery");
    let latest = std::fs::read(&draft)?;
    for action in ["recover", "discard-recovery"] {
        reader.invoke_action(action.into());
        assert!(reader.get_failed(), "{}", reader.get_notice());
        assert!(reader.get_recoverable());
        assert_eq!(std::fs::read(&draft)?, latest);
    }
    let (mut current, _current) = studio::open_project(&folder, false)?;
    current.invoke_action("recover".into());
    assert_eq!(current.get_points()[0].x, writer.get_points()[0].x);
    Ok(())
}

#[test]
fn quick_find_at_scene_capacity_selects_last_object_and_updates_after_undo()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::{MapFile, WorldMap};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("search.xrscene");
    let mut map = WorldMap::new([256, 128], [16, 16])?;
    for z in 0..64 {
        for x in 0..128 {
            map.place("oak", [8 + 32 * x, 8 + 32 * z])?;
        }
    }
    MapFile::new(&path).save(&map)?;
    let (mut ui, _scope) = studio::open(&path, &[])?;
    ui.invoke_action("cell-focus".into());
    let start = std::time::Instant::now();
    ui.invoke_open_workbench();
    let cold = start.elapsed();
    let mut samples = Vec::new();
    for term in ["#819", "8192", "#8192", "8191", "8189", "8190", "#8192"] {
        let now = std::time::Instant::now();
        ui.set_work_query(term.to_owned());
        ui.invoke_action("wb-search".into());
        samples.push(now.elapsed().as_micros());
        assert!(!ui.get_failed(), "{}", ui.get_notice());
        assert!(!ui.get_work_rows().is_empty(), "{term}");
    }
    eprintln!("Quick Find initial {cold:?}, query times in microseconds {samples:?}");
    ui.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert_eq!(ui.get_focus_id(), 8192, "{}", ui.get_notice());
    ui.invoke_edit_transform(8192, "label".into(), "North Watch".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    for (step, found) in [("", true), ("undo", false), ("redo", true)] {
        if !step.is_empty() {
            ui.invoke_action(step.into());
        }
        ui.invoke_open_workbench();
        ui.set_work_query("#north watch".into());
        ui.invoke_action("wb-search".into());
        assert_eq!(
            ui.get_work_rows()
                .iter()
                .any(|row| row.label.contains("North Watch")),
            found
        );
        ui.invoke_action("wb-close".into());
    }
    Ok(())
}

#[test]
fn named_workspace_preserves_panel_ownership_and_supports_a_temporary_return()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("layouts");
    projects::create(&root, "arena")?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
    {
        let (mut app, _scope) = studio::open_project(&root, false)?;
        app.invoke_preferences("tabs".into(), 0);
        app.invoke_dock(1, 4, 1.);
        app.invoke_dock(3, 4, 1.);
        app.invoke_dock(1, -1, 0.);
        app.set_detached(true);
        app.invoke_action("details-open".into());
        app.set_float_width(407.);
        app.set_float_height(490.);
        app.set_layout_name("  Look development  ".into());
        app.invoke_preferences("create-layout".into(), 0);
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert_eq!(app.get_profiles()[0].label, "Look development");
        assert!(app.get_profiles()[0].floating);
        assert!(app.get_profiles()[0].docked);
        for name in ["look DEVELOPMENT", " ", &"W".repeat(49)] {
            app.set_layout_name(name.into());
            app.invoke_preferences("create-layout".into(), 0);
            assert!(app.get_failed());
            assert_eq!(app.get_profiles().len(), 1);
        }
        app.set_detached(false);
        app.set_details_open(false);
        app.invoke_preset(1);
        app.set_layout_name("Blocking".into());
        app.invoke_preferences("create-layout".into(), 0);
        assert!(app.get_profiles()[1].quad);
        assert!(!app.get_dirty());
    }
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert_eq!(app.get_profiles().len(), 2);
    app.invoke_preferences("restore".into(), 0);
    assert!(app.get_tabbed() && app.get_detached());
    assert_eq!(app.get_float_active(), 1);
    assert_eq!(app.get_float_tabs().len(), 2);
    assert_eq!(app.get_float_width(), 407.);
    assert!(app.get_details_open());
    assert!(app.get_can_return_layout());
    app.invoke_preferences("previous-layout".into(), 0);
    assert!(app.get_quad());
    assert!(!app.get_tabbed() && !app.get_detached());
    assert!(!app.get_details_open());
    app.invoke_preferences("previous-layout".into(), 0);
    assert!(app.get_tabbed());
    assert_eq!(app.get_float_active(), 1);
    app.invoke_preferences("reset".into(), 0);
    assert!(!app.get_tabbed() && !app.get_detached());
    assert_eq!(app.get_profiles().len(), 2);
    assert_eq!(app.get_unsaved(), 0);
    assert_eq!(original, std::fs::read(root.join("arena.xrscene"))?);
    Ok(())
}

#[test]
fn workspace_picker_can_cancel_destructive_edits_and_reuse_free_slots()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("profiles");
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut driver = UiDriver::headless(app, Size::new(1200., 740.));
    driver.click("layouts");
    driver.click("layout-name-input");
    driver.fill_focused("Review");
    driver.click("layout-save");
    assert_eq!(driver.component().get_profiles()[0].label, "Review");
    driver.click("rename-profile");
    driver.fill_focused("Modeling");
    driver.click("layout-save");
    assert_eq!(driver.component().get_profiles()[0].label, "Modeling");
    driver.click("panel-outline");
    driver.click("update-profile");
    assert!(!driver.component().get_profiles()[0].wide);
    driver.click("confirm-profile-change");
    assert!(driver.component().get_profiles()[0].wide);
    driver.click("remove-profile");
    driver.click("cancel-profile-change");
    assert_eq!(driver.component().get_profiles().len(), 1);
    driver.click("remove-profile");
    driver.click("confirm-profile-change");
    assert!(driver.component().get_profiles().is_empty());
    for n in 0..12 {
        driver.update(|app| {
            app.set_layout_name(format!("Layout {n}"));
            app.invoke_preferences("create-layout".into(), 0);
        });
        assert!(
            !driver.component().get_failed(),
            "{}",
            driver.component().get_notice()
        );
    }
    driver.update(|app| {
        app.set_layout_name("One more".into());
        app.invoke_preferences("create-layout".into(), 0);
    });
    assert!(driver.component().get_failed());
    assert_eq!(driver.component().get_profiles().len(), 12);
    driver.update(|app| {
        app.invoke_preferences("delete-layout".into(), 4);
        app.set_layout_name("Reused".into());
        app.invoke_preferences("create-layout".into(), 0);
    });
    assert_eq!(driver.component().get_profiles()[4].label, "Reused");
    assert_eq!(driver.component().get_profiles()[5].label, "Layout 5");
    assert_eq!(driver.component().get_unsaved(), 0);
    Ok(())
}

#[test]
fn mixed_switch_resolves_to_one_value_and_reset_detects_secondary_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Component, Reflect};
    #[derive(Default, Clone, Component, Reflect)]
    struct Visibility {
        active: bool,
    }
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("switch.xrscene");
    let (app, _scope) = studio::open_with(&path, &[], |r| r.register::<Visibility>("Visibility"))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Visibility")?;
    ui.click("toggle-component");
    ui.update(|app| app.invoke_send("select".into(), 2., 0., 0., 0.));
    field(&mut ui, 0, "field-switch");
    ui.click("multi");
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    let state = ui.component().get_fields()[0].clone();
    assert!(state.mixed && state.modified);
    assert_eq!(state.value, "false");
    field(&mut ui, 0, "field-switch");
    assert!(!ui.component().get_fields()[0].mixed);
    assert_eq!(ui.component().get_fields()[0].value, "true");
    ui.click("undo");
    assert!(ui.component().get_fields()[0].mixed);
    field(&mut ui, 0, "field-reset");
    assert!(!ui.component().get_fields()[0].mixed);
    assert!(!ui.component().get_fields()[0].modified);
    Ok(())
}

#[test]
fn search_follows_parked_scenes_and_replaces_a_discarded_redo_branch()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("search");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let matches = |ui: &mut Studio, term: &str| {
        ui.invoke_open_workbench();
        ui.set_work_query(format!("#{term}"));
        ui.invoke_action("wb-search".into());
        let hits = ui.get_work_rows();
        ui.invoke_action("wb-close".into());
        hits
    };
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_edit_transform(1, "label".into(), "Beacon North".into());
    assert_eq!(matches(&mut app, "beacon north").len(), 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(app.get_scene_label().starts_with("scene"));
    assert_eq!(matches(&mut app, "beacon north").len(), 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_action("undo".into());
    assert!(matches(&mut app, "beacon north").is_empty());
    app.invoke_edit_transform(1, "label".into(), "Beacon Ridge".into());
    assert_eq!(matches(&mut app, "beacon ridge").len(), 1);
    assert!(matches(&mut app, "beacon north").is_empty());
    Ok(())
}

#[test]
fn partial_scene_edits_use_real_studio_history_and_incremental_saves()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
    };
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("level.xrscene");
    let mut map = WorldMap::new_scene()?;
    map.place_many_3d((0..4300).map(|i| {
        (
            "unit",
            None,
            SceneTransform::at([f64::from(i) * 4., 0., 0.]),
        )
    }))?;
    MapFile::new(&file).save(&map)?;
    let old = std::fs::read(&file)?;
    let (mut ui, _scope) = studio::open_cells(&file, &[[0, 0]], studio::GameProfile::new()?)?;
    assert_eq!(ui.get_tree().len(), 32);
    ui.invoke_edit_transform(1, "x".into(), "-4.5".into());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let changed = std::fs::read(&file)?;
    assert!(changed.starts_with(&old));
    assert!(changed.len() - old.len() < old.len() / 20);
    assert_eq!(
        WorldMap::from_scene(&changed)?.world_pose(1)?.origin().x,
        -4.5
    );
    ui.invoke_action("undo".into());
    ui.invoke_action("save".into());
    assert_eq!(WorldMap::from_scene(&std::fs::read(file)?)?, map);
    Ok(())
}

#[test]
fn organize_current_scene_from_project_panel_and_keep_save_identity()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::scenes::SceneCatalog;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Scenes.xrgame");
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    ui.click("organize-level");
    assert!(
        ui.component().get_organizing_scene(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_scene_destination(), "arena.xrscene");
    ui.update(|app| app.set_scene_destination("../escape.xrscene".into()));
    ui.click("scene-rename");
    assert!(ui.component().get_failed());
    assert!(root.join("arena.xrscene").is_file());
    ui.update(|app| app.set_scene_destination("acts/forest.xrscene".into()));
    ui.click("scene-rename");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(root.join("acts/forest.xrscene").is_file());
    ui.click("scene-up");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let catalog = SceneCatalog::decode(&std::fs::read(root.join("scenes.json"))?)?;
    assert_eq!(catalog.names()[0], "arena");
    assert_eq!(catalog.entry(), 0);
    assert_eq!(catalog.file(0)?, "acts/forest.xrscene");
    ui.click("scene-file-dismiss");
    ui.click("project-tab");
    ui.click("right");
    ui.update(|app| app.invoke_action("save".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!root.join("arena.xrscene").exists());
    assert!(studio::open_project(&root, false).is_ok());
    Ok(())
}

#[test]
fn local_play_discovers_replaced_sidecars_and_recovers_without_restarting()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("hot");
    projects::create(&root, "arena")?;
    let manifest = std::fs::read(root.join("assets.json"))?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    assert!(app.get_watching());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    let obj = root.join("assets/beacon.obj");
    let mtl = root.join("assets/replacement.mtl");
    let material = std::fs::read_to_string(root.join("assets/beacon.mtl"))?;
    let poll = |app: &mut Studio, failure: bool| {
        let playing = app.get_playing();
        let start = std::time::Instant::now();
        loop {
            app.invoke_action("watch-tick".into());
            let status = app.get_notice();
            if (failure && status.contains("Hot reload failed"))
                || (!failure && status.contains("Models and materials updated"))
            {
                break;
            }
            assert!(start.elapsed().as_secs() < 6, "{status}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.get_playing(), playing);
    };
    std::fs::write(
        &obj,
        std::fs::read_to_string(&obj)?.replace("beacon.mtl", "replacement.mtl"),
    )?;
    poll(&mut app, true);
    std::fs::write(&mtl, &material)?;
    poll(&mut app, false);
    std::fs::write(&mtl, "newmtl broken\nKd bad\n")?;
    poll(&mut app, true);
    std::fs::write(&mtl, format!("{material}\n# fixed\n"))?;
    poll(&mut app, false);
    assert_eq!(std::fs::read(root.join("assets.json"))?, manifest);
    app.invoke_action("stop".into());
    std::fs::write(&mtl, format!("{material}\n# late save\n"))?;
    app.invoke_action("save".into());
    assert!(app.get_failed());
    assert_eq!(std::fs::read(root.join("assets.json"))?, manifest);
    poll(&mut app, false);
    app.invoke_action("save".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let saved = std::fs::read_to_string(root.join("assets.json"))?;
    assert!(saved.contains("assets/replacement.mtl"));
    assert!(!saved.contains("assets/beacon.mtl"));
    studio::open_project(&root, false)?;
    Ok(())
}
