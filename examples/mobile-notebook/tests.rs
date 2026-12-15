#![cfg(test)]

mod storage;

use notebook_ui::Notebook;
use pollster::block_on;
use std::{cell::RefCell, fs, rc::Rc, time::Duration};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_platform_winit::{ApplicationStateStore, StateWriteOutcome};
use xrack_runtime::Component;
use xrack_testing::{Rect, Size, UiDriver};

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

#[test]
fn recovery_keeps_the_saved_text_and_orders_edits_undo_and_discard() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("notebook/draft.txt");
    let store = ApplicationStateStore::new(root.path());
    let writer = store.writer(storage::RECOVERY_KEY, Duration::from_secs(60))?;
    let reopen = || storage::restore(&path, &ApplicationStateStore::new(root.path()));
    assert_eq!(reopen()?.status, "New draft");
    storage::save(&path, DRAFT)?;
    for text in ["调整日期 🗓️\nThursday", ""] {
        let outdated = storage::stage_edit(&writer, DRAFT.into(), "partial".into());
        let latest = storage::stage_edit(&writer, DRAFT.into(), text.into());
        writer.request_flush();
        assert_eq!(block_on(outdated)?, StateWriteOutcome::Superseded);
        assert_eq!(block_on(latest)?, StateWriteOutcome::Applied);
        let document = reopen()?;
        assert_eq!(document.draft, text);
        assert_eq!(document.saved, DRAFT);
        assert_eq!(document.status, "Unsaved edits recovered");
    }
    let undo = storage::stage_edit(&writer, DRAFT.into(), DRAFT.into());
    writer.request_flush();
    assert_eq!(block_on(undo)?, StateWriteOutcome::Applied);
    assert_eq!(store.load(storage::RECOVERY_KEY)?, None);
    let pending = storage::stage_edit(&writer, DRAFT.into(), "oops".into());
    block_on(storage::clear_recovery(&writer))?;
    assert_eq!(block_on(pending)?, StateWriteOutcome::Superseded);
    let document = reopen()?;
    assert_eq!(document.draft, DRAFT);
    assert_eq!(document.status, "Draft restored");
    Ok(())
}

#[test]
fn interrupted_save_and_invalid_recovery_cannot_replace_the_saved_file() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("notebook/draft.txt");
    let store = ApplicationStateStore::new(root.path());
    let writer = store.writer(storage::RECOVERY_KEY, Duration::ZERO)?;
    block_on(storage::stage_edit(&writer, String::new(), "older".into()))?;
    assert_eq!(storage::restore(&path, &store)?.draft, "older");
    storage::save(&path, DRAFT)?;
    // Simulate process death after replacing the file but before clearing its backup.
    let document = storage::restore(&path, &store)?;
    assert_eq!(document.draft, DRAFT);
    assert_eq!(document.status, "Draft restored");
    assert_eq!(store.load(storage::RECOVERY_KEY)?, None);
    store.save(storage::RECOVERY_KEY, b"{")?;
    let document = storage::restore(&path, &store)?;
    assert_eq!(document.draft, DRAFT);
    assert_eq!(document.status, "Could not read recovery copy");
    assert_eq!(store.load(storage::RECOVERY_KEY)?, Some(vec![b'{']));
    fs::write(&path, [0xff])?;
    assert!(storage::restore(&path, &store).is_err());
    assert_eq!(fs::read(&path)?, [0xff]);
    Ok(())
}

fn exercise<C: Component>(
    component: C,
    failed: impl FnOnce(&mut C),
    loaded: impl FnOnce(&mut C),
    discarded: impl FnOnce(&mut C),
    saved: impl FnOnce(&mut C),
    awakened: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 550.0));
    assert!(ui.try_click("save").is_err());
    assert!(ui.try_click("export-copy").is_err());
    assert!(ui.try_click("retry").is_err());
    ui.update(failed);
    ui.click("retry");
    assert!(ui.try_click("save").is_err());
    ui.update(loaded);
    assert_eq!(ui.node("editor").text("text"), Some("recovered"));
    assert_eq!(
        ui.node("operation-status").text("text"),
        Some("Unsaved edits recovered")
    );
    ui.click("discard");
    ui.update(discarded);
    assert_eq!(ui.node("editor").text("text"), Some("saved"));
    assert!(ui.try_click("discard").is_err());
    assert!(ui.try_click("save").is_err());
    ui.click("editor");
    ui.fill_focused(DRAFT);
    assert_eq!(ui.node("draft-state").text("text"), Some("Unsaved changes"));
    // Rotate the same window with safe insets and a docked keyboard.
    for (size, safe, keyboard_top, width, height) in [
        (
            Size::new(890.0, 390.0),
            [59.0, 0.0, 51.0, 21.0],
            144.0,
            780.0,
            144.0,
        ),
        (
            Size::new(688.0, 375.0),
            [44.0, 0.0, 44.0, 20.0],
            144.0,
            600.0,
            144.0,
        ),
        (
            Size::new(350.0, 680.0),
            [0.0, 41.0, 0.0, 16.0],
            361.0,
            350.0,
            320.0,
        ),
        (
            Size::new(390.0, 844.0),
            [0.0, 59.0, 0.0, 34.0],
            609.0,
            390.0,
            550.0,
        ),
    ] {
        let keyboard = Rect::new(0.0, keyboard_top, size.width, size.height - keyboard_top);
        ui.set_window_geometry(size, safe, Some(keyboard)).unwrap();
        assert_eq!(ui.window_geometry().content_size(), [width, height]);
        assert_eq!(ui.focused(), Some("editor"));
        assert_eq!(ui.node("editor").text("text"), Some(DRAFT));
        for id in ["editor", "save", "discard", "export-copy", "wake"] {
            let rect = ui.bounds(id);
            assert!(
                rect.height >= 44.0
                    && rect.y >= safe[1]
                    && rect.y + rect.height <= keyboard_top
                    && rect.x >= safe[0]
                    && rect.x + rect.width <= size.width - safe[2]
                    && ui.can_hit(id),
                "{id} inaccessible at {width} × {height}: {rect:?}"
            );
        }
        let status = ui.bounds("operation-status");
        assert!(status.y + status.height <= ui.bounds("save").y);
        let state = ui.bounds("draft-state");
        if width >= 600.0 {
            assert_eq!(ui.bounds("save").y, ui.bounds("discard").y);
            assert_eq!(state.y, status.y);
            assert!(state.x + state.width < status.x);
        } else {
            assert!(state.y + state.height <= status.y);
        }
    }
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
    let retry = actions.clone();
    let discard = actions.clone();
    let edit = actions.clone();
    let weak = app.as_weak();
    app.on_load_draft(move || retry.borrow_mut().push("load-draft"));
    app.on_discard_edits(move || discard.borrow_mut().push("discard-edits"));
    app.on_draft_edited(move |text| {
        assert_eq!(text, DRAFT);
        assert_eq!(weak.upgrade().unwrap().get_draft(), text);
        edit.borrow_mut().push("draft-edited");
    });
    let save = actions.clone();
    let export = actions.clone();
    let wake = actions.clone();
    app.on_save_draft(move || save.borrow_mut().push("save-draft"));
    app.on_export_draft(move || export.borrow_mut().push("export-draft"));
    app.on_toggle_screen_awake(move || wake.borrow_mut().push("toggle-screen-awake"));
    exercise(
        app,
        |app| app.set_load_failed(true),
        |app| {
            app.set_load_failed(false);
            app.set_saved_draft("saved".into());
            app.set_draft("recovered".into());
            app.set_status("Unsaved edits recovered".into());
            app.set_busy(false);
        },
        |app| app.set_draft("saved".into()),
        |app| {
            assert_eq!(app.get_draft(), DRAFT);
            app.set_saved_draft(app.get_draft());
            app.set_status("Draft saved".into());
        },
        |app| app.set_screen_awake(true),
    );
    let expected = [
        "load-draft",
        "discard-edits",
        "draft-edited",
        "save-draft",
        "export-draft",
        "toggle-screen-awake",
    ];
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("notebook.xr"), "notebook.xr")?;
    let app = load_mlir(&compiled.mlir)?.create("Notebook")?;
    for name in expected {
        let actions = actions.clone();
        let weak = app.as_weak();
        app.on(
            name,
            Rc::new(move |args| {
                if name == "draft-edited" {
                    assert_eq!(args, &[HostValue::String(DRAFT.into())]);
                    assert_eq!(weak.upgrade().unwrap().get("draft").unwrap(), args[0]);
                } else {
                    assert!(args.is_empty());
                }
                actions.borrow_mut().push(name);
                Ok(None)
            }),
        )?;
    }
    exercise(
        app,
        |app| app.set("load-failed", HostValue::Bool(true)).unwrap(),
        |app| {
            app.set("load-failed", HostValue::Bool(false)).unwrap();
            app.set("saved-draft", HostValue::String("saved".into()))
                .unwrap();
            app.set("draft", HostValue::String("recovered".into()))
                .unwrap();
            app.set(
                "status",
                HostValue::String("Unsaved edits recovered".into()),
            )
            .unwrap();
            app.set("busy", HostValue::Bool(false)).unwrap();
        },
        |app| app.set("draft", HostValue::String("saved".into())).unwrap(),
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
