mod storage;

use notebook_ui::Notebook;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    time::Duration,
};
use storage::ExportCopy;
use xrack_platform_winit::{ApplicationState, Desktop, StateWriteOutcome, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let path = desktop.application_data_dir()?.join("notebook/draft.txt");
    let store = desktop.application_state_store()?;
    let recovery = Rc::new(
        store
            .writer(storage::RECOVERY_KEY, Duration::from_millis(300))
            .map_err(|error| error.to_string())?,
    );
    let background = recovery.clone();
    desktop.on_application_state_changed(move |state| {
        if state != ApplicationState::Active {
            background.request_flush();
        }
    })?;
    let cache = desktop
        .application_cache_dir()
        .map(|path| path.join("notebook"));
    let ui = Notebook::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The notebook window was released")?;

    let load_path = path.clone();
    let load_ui = weak.clone();
    ui.on_load_draft(move || {
        let Some(mut ui) = load_ui.upgrade() else {
            return;
        };
        ui.set_load_failed(false);
        ui.set_status("Loading draft".into());
        let weak = load_ui.clone();
        let path = load_path.clone();
        let store = store.clone();
        if let Err(error) = spawn_local(async move {
            let result = run_file_job(move || storage::restore(&path, &store)).await;
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok(document) => {
                    ui.set_draft(document.draft);
                    ui.set_saved_draft(document.saved);
                    ui.set_status(document.status);
                    ui.set_busy(false);
                }
                Err(error) => {
                    // Keep the editor locked until we know the last saved text.
                    ui.set_load_failed(true);
                    ui.set_status(format!("Could not load draft: {error}"));
                }
            }
        }) {
            ui.set_load_failed(true);
            ui.set_status(error.to_string());
        }
    });
    ui.invoke_load_draft();

    let revision = Rc::new(Cell::new(0u64));
    let edit_revision = revision.clone();
    let edit_ui = weak.clone();
    let edits = recovery.clone();
    ui.on_draft_edited(move |draft| {
        let Some(mut ui) = edit_ui.upgrade() else {
            return;
        };
        let current = edit_revision.get().wrapping_add(1);
        edit_revision.set(current);
        let base = ui.get_saved_draft();
        let dirty = base != draft;
        let result = storage::stage_edit(&edits, base, draft);
        ui.set_status(
            if dirty {
                "Backing up edits"
            } else {
                "Clearing backup"
            }
            .into(),
        );
        let weak = edit_ui.clone();
        let revision = edit_revision.clone();
        if let Err(error) = spawn_local(async move {
            let result = result.await;
            let Some(mut ui) = weak.upgrade() else { return };
            if current != revision.get() || ui.get_busy() {
                return;
            }
            match result {
                Ok(StateWriteOutcome::Applied) => {
                    ui.set_status(
                        if dirty {
                            "Recovery copy saved"
                        } else {
                            "No unsaved changes"
                        }
                        .into(),
                    );
                }
                Ok(StateWriteOutcome::Superseded) => {}
                Err(error) => ui.set_status(format!("Recovery failed: {error}")),
            }
        }) {
            ui.set_status(error.to_string());
        }
    });

    let save_ui = weak.clone();
    let save_revision = revision.clone();
    let save_recovery = recovery.clone();
    ui.on_save_draft(move || {
        let Some(mut ui) = save_ui.upgrade() else {
            return;
        };
        if ui.get_busy() {
            return;
        }
        let weak = save_ui.clone();
        let path = path.clone();
        save_revision.set(save_revision.get().wrapping_add(1));
        let recovery = save_recovery.clone();
        ui.set_busy(true);
        ui.set_status("Saving draft".into());
        let draft = ui.get_draft();
        if let Err(error) = spawn_local(async move {
            let result = run_file_job(move || {
                storage::save(&path, &draft)?;
                Ok(draft)
            })
            .await;
            let result = match result {
                Ok(draft) => Ok((draft, storage::clear_recovery(&recovery).await)),
                Err(error) => Err(error),
            };
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok((draft, cleanup)) => {
                    ui.set_saved_draft(draft);
                    ui.set_status(match cleanup {
                        Ok(()) => "Draft saved".into(),
                        Err(error) => format!("Draft saved but could not remove backup: {error}"),
                    });
                }
                Err(error) => ui.set_status(format!("Could not save draft: {error}")),
            }
            ui.set_busy(false);
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });

    let discard_ui = weak.clone();
    let discard_revision = revision.clone();
    ui.on_discard_edits(move || {
        let Some(mut ui) = discard_ui.upgrade() else {
            return;
        };
        if ui.get_busy() || ui.get_draft() == ui.get_saved_draft() {
            return;
        }
        discard_revision.set(discard_revision.get().wrapping_add(1));
        ui.set_busy(true);
        ui.set_status("Discarding edits".into());
        let weak = discard_ui.clone();
        let writer = recovery.clone();
        if let Err(error) = spawn_local(async move {
            let result = storage::clear_recovery(&writer).await;
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok(()) => {
                    let saved = ui.get_saved_draft();
                    ui.set_draft(saved);
                    ui.set_status("Edits discarded".into());
                }
                Err(error) => ui.set_status(format!("Could not discard edits: {error}")),
            }
            ui.set_busy(false);
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });

    let awake_ui = weak.clone();
    let awake_window = window.clone();
    let awake_request = RefCell::new(None);
    ui.on_toggle_screen_awake(move || {
        let Some(mut ui) = awake_ui.upgrade() else {
            return;
        };
        let mut request = awake_request.borrow_mut();
        if request.take().is_some() {
            ui.set_screen_awake(false);
        } else {
            match awake_window.keep_screen_awake() {
                Ok(guard) => {
                    *request = Some(guard);
                    ui.set_screen_awake(true);
                }
                Err(error) => ui.set_status(error),
            }
        }
    });

    let staged_export = Rc::new(RefCell::new(None));
    let finished = staged_export.clone();
    let finished_ui = weak.clone();
    ui.on_export_finished(move |status| {
        finished.borrow_mut().take();
        if let Some(mut ui) = finished_ui.upgrade() {
            ui.set_export_source(String::new());
            ui.set_status(status);
            ui.set_busy(false);
        }
    });
    ui.on_export_draft(move || {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        let cache = match &cache {
            Ok(path) => path.clone(),
            Err(error) => {
                ui.set_status(error.clone());
                return;
            }
        };
        let staged_export = staged_export.clone();
        let weak = weak.clone();
        let draft = ui.get_draft();
        revision.set(revision.get().wrapping_add(1));
        ui.set_busy(true);
        ui.set_status("Preparing export".into());
        if let Err(error) = spawn_local(async move {
            let result = run_file_job(move || ExportCopy::stage(&cache, &draft)).await;
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok(copy) => {
                    let Some(path) = copy.path().to_str().map(str::to_owned) else {
                        ui.invoke_export_finished("The staged export path is not UTF-8.".into());
                        return;
                    };
                    *staged_export.borrow_mut() = Some(copy);
                    ui.set_export_source(path);
                    ui.invoke_show_export();
                }
                Err(error) => ui.invoke_export_finished(format!("Could not export: {error}")),
            }
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });
    Ok(())
}

async fn run_file_job<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (send, receive) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-notebook-io".into())
        .spawn(move || {
            let _ = send.send(work());
        })?;
    receive.await.map_err(io::Error::other)?
}
