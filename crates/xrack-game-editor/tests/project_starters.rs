//! Exercise the same project hub actions in AOT and live Studio.
use xrack_game_editor as studio;
use xrack_runtime::{EventLoopError, EventLoopRegistration};

#[test]
fn source_starters_leave_the_current_scene_open() -> Result<(), Box<dyn std::error::Error>> {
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
