mod storage;

use notebook_ui::Notebook;
use std::{cell::RefCell, fs, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

const DRAFT: &str = "巡检完成\nReplace the gasket tomorrow.";

#[test]
fn persistent_draft_survives_cache_eviction_and_export_edits() -> std::io::Result<()> {
    let sandbox = tempfile::tempdir()?;
    let path = sandbox.path().join("files/notebook/draft.txt");
    let cache = sandbox.path().join("cache/notebook");
    assert_eq!(storage::load(&path)?, None);
    storage::save(&path, DRAFT)?;

    let edited = "Unsaved edits";
    let copy = storage::ExportCopy::stage(&cache, edited)?;
    let copy_path = copy.path().to_owned();
    assert_eq!(fs::read_to_string(&copy_path)?, edited);
    drop(copy);
    assert!(!copy_path.exists());
    fs::remove_dir(&cache)?;
    assert_eq!(storage::load(&path)?.as_deref(), Some(DRAFT));
    assert_eq!(
        fs::read_to_string(storage::ExportCopy::stage(&cache, DRAFT)?.path())?,
        DRAFT
    );
    storage::save(&path, "")?;
    assert_eq!(storage::load(&path)?.as_deref(), Some(""));
    Ok(())
}

fn exercise<C: Component>(
    component: C,
    loaded: impl FnOnce(&mut C),
    saved: impl FnOnce(&mut C),
    awakened: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 550.0));
    assert!(ui.try_click("save").is_err());
    assert!(ui.try_click("export-copy").is_err());
    ui.update(loaded);
    assert!(ui.try_click("save").is_err());
    ui.click("editor");
    ui.fill_focused(DRAFT);
    assert_eq!(ui.node("draft-state").text("text"), Some("Unsaved changes"));
    ui.click("save");
    ui.update(saved);
    assert_eq!(ui.node("draft-state").text("text"), Some("Draft saved"));
    assert!(ui.try_click("save").is_err());
    ui.click("export-copy");
    assert_eq!(ui.node("wake").text("text"), Some("Keep screen awake"));
    ui.click("wake");
    ui.update(awakened);
    assert_eq!(ui.node("wake").text("text"), Some("Allow screen sleep"));
}

#[test]
fn notebook_edit_and_save_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let mut app = Notebook::new();
    let save = actions.clone();
    let export = actions.clone();
    let wake = actions.clone();
    app.on_save_draft(move || save.borrow_mut().push("save-draft"));
    app.on_export_draft(move || export.borrow_mut().push("export-draft"));
    app.on_toggle_screen_awake(move || wake.borrow_mut().push("toggle-screen-awake"));
    exercise(
        app,
        |app| app.set_busy(false),
        |app| {
            assert_eq!(app.get_draft(), DRAFT);
            app.set_saved_draft(app.get_draft());
            app.set_status("Draft saved".into());
        },
        |app| app.set_screen_awake(true),
    );
    let expected = ["save-draft", "export-draft", "toggle-screen-awake"];
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("notebook.xr"), "notebook.xr")?;
    let app = load_mlir(&compiled.mlir)?.create("Notebook")?;
    for name in expected {
        let actions = actions.clone();
        app.on(
            name,
            Rc::new(move |_| {
                actions.borrow_mut().push(name);
                Ok(None)
            }),
        )?;
    }
    exercise(
        app,
        |app| app.set("busy", HostValue::Bool(false)).unwrap(),
        |app| {
            let draft = HostValue::String(DRAFT.into());
            assert_eq!(app.get("draft").unwrap(), draft);
            app.set("saved-draft", draft).unwrap();
            app.set("status", HostValue::String("Draft saved".into()))
                .unwrap();
        },
        |app| app.set("screen-awake", HostValue::Bool(true)).unwrap(),
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
