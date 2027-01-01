//! Exercise the same project hub actions in AOT and live Studio.
use xrack_game_editor as studio;
use xrack_runtime::{EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

// Both fixtures install the one process-wide event loop for Studio.
static WINDOW_HOST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn play_options_keep_the_game_document_and_reject_external_replacement()
-> Result<(), Box<dyn std::error::Error>> {
    let _host = WINDOW_HOST.lock().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("sample.xrgame");
    std::fs::create_dir(&root)?;
    xrack_templates::populate(&root, "field-kit")?;
    let file = root.join("play.json");
    let original = std::fs::read(&file)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    ui.click("configure-play");
    let play = ui.component().get_play_setup();
    assert!(
        play.opened && !play.dirty && play.custom,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(play.player_id, "captain");
    assert_eq!(play.fade, 96);
    ui.click("setup-auto");
    ui.click("setup-fade-more");
    ui.click("setup-gamepad");
    let edited = ui.component().get_play_setup();
    assert_eq!(
        (edited.fade, edited.layout, edited.gamepad),
        (146, 1, false)
    );
    assert!(edited.dirty);
    ui.click("setup-cancel");
    assert_eq!(std::fs::read(&file)?, original);
    ui.click("configure-play");
    ui.click("setup-next-scene");
    assert!(!ui.component().get_play_setup().actor.is_empty());
    ui.click("setup-vertical");
    ui.click("setup-fade-less");
    ui.click("setup-touch");
    ui.click("setup-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_play_setup().opened);
    let saved = std::fs::read(&file)?;
    assert_ne!(saved, original);
    ui.click("configure-play");
    let edit = ui.component().get_play_setup();
    assert_eq!((edit.fade, edit.layout, edit.touch), (46, 3, false));
    ui.click("setup-hud");
    std::fs::write(&file, &original)?;
    ui.click("setup-apply");
    assert!(ui.component().get_failed());
    assert!(ui.component().get_play_setup().dirty);
    assert_eq!(std::fs::read(&file)?, original);
    ui.click("setup-cancel");
    drop(ui);
    std::fs::write(&file, saved)?;
    let (mut reopened, _new_scope) = studio::open_project(&root, false)?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_project_hud(), "{}", reopened.get_notice());
    Ok(())
}

#[test]
fn source_starters_leave_the_current_scene_open() -> Result<(), Box<dyn std::error::Error>> {
    let _host = WINDOW_HOST.lock().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let root = tempfile::tempdir()?;
    let project = root.path().join("original.xrgame");
    let catalog = xrack_templates::catalog()?;
    let profile =
        studio::GameProfile::new()?.with_project_starters(catalog.iter().map(|item| {
            studio::ProjectStarter {
                id: &item.id,
                entry: &item.entry,
                scene: item.kind == "studio",
                populate: xrack_templates::populate,
            }
        }))?;
    profile.create_project(&project, "empty")?;
    let (mut app, _scope) = studio::open_project_with_profile(&project, false, profile)?;
    let entries = app.get_project_examples();
    assert_eq!(entries.len(), catalog.len() - 1);
    assert!(entries.iter().any(|e| e.label == "rust" && e.chosen));
    assert!(entries.iter().any(|e| e.label == "arena" && !e.chosen));
    let original = app.get_scene_label();
    let source = root.path().join("Counter");
    app.invoke_request_file("example-rust".into(), source.display().to_string());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let entry = source.join("ui/counter.xr");
    assert!(entry.is_file());
    assert_eq!(app.get_starter_entry(), entry.display().to_string());
    assert_eq!(app.get_scene_label(), original);
    std::fs::write(&entry, b"local edits")?;
    app.invoke_request_file("example-rust".into(), source.display().to_string());
    assert!(app.get_failed());
    assert!(app.get_starter_entry().is_empty());
    assert_eq!(std::fs::read(entry)?, b"local edits");
    let arena = root.path().join("arena.xrgame");
    app.invoke_request_file("example-arena".into(), arena.display().to_string());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_scene_label().starts_with("arena"));
    assert!(app.get_starter_entry().is_empty());
    let kit = root.path().join("field-kit.xrgame");
    app.invoke_request_file("example-field-kit".into(), kit.display().to_string());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(kit.join("ui/hud.xr").is_file() && kit.join("play.json").is_file());
    app.invoke_action("play".into());
    assert!(app.get_project_hud(), "{}", app.get_notice());
    app.invoke_action("stop".into());
    app.invoke_request_file(
        "empty".into(),
        root.path().join("other.xrgame").display().to_string(),
    );
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    assert!(!app.get_project_hud());
    Ok(())
}

#[test]
fn field_kit_groups_edit_membership_restore_history_and_drive_actor_state()
-> Result<(), Box<dyn std::error::Error>> {
    let _host = WINDOW_HOST.lock().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("crew.xrgame");
    std::fs::create_dir(&root)?;
    xrack_templates::populate(&root, "field-kit")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("scene-groups");
    assert!(
        ui.component().get_scene_groups_open(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_scene_group_name(), "crew");
    assert_eq!(ui.component().get_scene_group_count(), 2);
    let original = ui.component().get_scene_group_rows()[0].slot;
    ui.click("group-only");
    assert_eq!(ui.component().get_scene_group_actors().len(), 2);
    ui.click("groups-select");
    assert!(!ui.component().get_scene_groups_open());
    assert_eq!(ui.component().get_selected_count(), 2);
    ui.click("scene-groups");
    ui.update(|app| app.set_scene_group_name("alpha".into()));
    ui.click("groups-add");
    assert_eq!(
        ui.component().get_scene_group_count(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_scene_group_rows()[1].slot, original);
    ui.click("group-undo");
    assert_eq!(
        ui.component().get_scene_group_count(),
        0,
        "{}",
        ui.component().get_notice()
    );
    ui.click("group-redo");
    assert_eq!(ui.component().get_scene_group_count(), 2);
    ui.update(|app| app.invoke_send("groups-toggle".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_scene_group_count(), 1);
    ui.update(|app| app.set_scene_group_name("bad ".into()));
    ui.click("groups-add");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_scene_group_rows().len(), 2);
    ui.click("groups-close");
    ui.update(|app| app.invoke_action("save".into()));
    drop((ui, _scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_action("play".into());
    for _ in 0..4 {
        app.invoke_action("tick".into());
    }
    app.invoke_action("groups-open".into());
    assert_eq!(app.get_scene_group_rows().len(), 2, "{}", app.get_notice());
    let crew = app
        .get_scene_group_rows()
        .iter()
        .find(|r| r.label == "crew")
        .unwrap()
        .slot;
    app.invoke_send("groups-pick".into(), crew as f64, 0., 0., 0.);
    assert_eq!(app.get_scene_group_count(), 2);
    app.invoke_action("groups-remove".into());
    assert!(app.get_failed());
    app.set_scene_group_value("4".into());
    app.invoke_action("groups-notify".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("tick".into());
    app.invoke_action("groups-close".into());
    app.invoke_action("xr-open".into());
    app.set_xr_mode(6);
    app.set_xr_palette(true);
    app.invoke_action("xr-search".into());
    let vars = app.get_xr_fields();
    assert_eq!(
        vars.iter().find(|r| r.path == "received").unwrap().value,
        "2"
    );
    assert_eq!(
        vars.iter().find(|r| r.path == "hold-frames").unwrap().value,
        "32"
    );
    Ok(())
}

#[test]
fn project_group_definitions_track_unsaved_levels_without_sharing_membership()
-> Result<(), Box<dyn std::error::Error>> {
    let _host = WINDOW_HOST.lock().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project-groups.xrgame");
    std::fs::create_dir(&root)?;
    xrack_templates::populate(&root, "field-kit")?;
    let manifest = root.join("scenes.json");
    let original = std::fs::read(&manifest)?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("groups-open".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_scene_group_name(), "crew");
    assert_eq!(ui.component().get_scene_group_count(), 0);
    ui.click("groups-project");
    assert!(
        ui.component().get_group_project(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_group_registered());
    assert!(ui.component().get_group_note().contains("formation"));
    assert_eq!(ui.component().get_group_used_in(), 1);
    let levels = ui.component().get_group_levels();
    assert_eq!(levels.len(), 4);
    assert!(levels[0].chosen);
    assert_eq!(levels[1].label, "arena");
    assert_eq!(levels[1].key, 2);
    ui.click("group-forget");
    assert!(!ui.component().get_group_registered());
    assert_eq!(ui.component().get_scene_group_count(), 2);
    ui.click("group-project-undo");
    assert!(ui.component().get_group_registered());
    ui.click("group-project-redo");
    assert!(!ui.component().get_group_registered());
    ui.click("group-project-undo");
    ui.update(|app| app.set_group_note("x".repeat(257)));
    ui.click("group-define");
    assert!(ui.component().get_failed());
    ui.update(|app| app.set_group_note("Formation actors".into()));
    ui.click("group-define");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(std::fs::read(&manifest)?, original);
    ui.update(|app| app.invoke_send("open-scene".into(), 1., 0., 0., 0.));
    assert!(!ui.component().get_group_project());
    assert!(ui.component().get_scene_groups_open());
    assert_eq!(ui.component().get_scene_group_count(), 2);
    ui.update(|app| app.invoke_send("groups-toggle".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_scene_group_count(), 1);
    ui.click("groups-project");
    assert_eq!(ui.component().get_group_levels()[1].key, 1);
    ui.update(|app| app.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert_eq!(ui.component().get_scene_group_count(), 0);
    ui.click("groups-project");
    assert_eq!(ui.component().get_group_levels()[1].key, 1);
    assert_eq!(ui.component().get_group_note(), "Formation actors");
    ui.click("groups-close");
    ui.update(|app| app.invoke_action("save-all".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_ne!(std::fs::read(&manifest)?, original);
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("groups-open".into());
    app.invoke_action("groups-project".into());
    assert_eq!(app.get_group_note(), "Formation actors");
    assert_eq!(app.get_scene_group_count(), 1);
    app.invoke_action("groups-close".into());
    app.invoke_action("play".into());
    app.invoke_action("groups-open".into());
    assert!(app.get_scene_group_rows().is_empty());
    app.invoke_action("groups-project".into());
    assert!(app.get_failed());
    assert!(!app.get_group_project());
    Ok(())
}
