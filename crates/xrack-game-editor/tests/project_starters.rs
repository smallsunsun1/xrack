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
