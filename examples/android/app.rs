use touch_ui::TouchDemo;
use xrack_platform_winit::{AndroidApp, DesktopWindow, run_android, spawn_local};

// android-activity calls the Rust ABI entry point on its event-loop thread.
#[unsafe(no_mangle)]
fn android_main(activity: AndroidApp) {
    let folder_app = activity.clone();
    let result = run_android(activity, |desktop| {
        let mut app = TouchDemo::new();
        app.set_folder_import_available(true);
        let weak = app.as_weak();
        let reader = weak.clone();
        app.on_read_notes(move |paths| {
            let (Some(mut app), Some(notes)) =
                (reader.upgrade(), pocket_tasks_notes::read_notes(&paths))
            else {
                return false;
            };
            app.set_notes(notes);
            true
        });
        let window = desktop.open_with_viewport(app, |app, viewport| {
            let wide = viewport.width >= 615.0;
            if app.get_wide() != wide {
                app.set_wide(wide);
            }
            let compact = viewport.height < 300.0;
            if app.get_compact() != compact {
                app.set_compact(compact);
            }
        })?;
        let mut app = weak
            .upgrade()
            .ok_or("The Pocket Tasks window was released.")?;
        desktop.on_application_state_changed(|state| eprintln!("Pocket Tasks state: {state:?}"))?;
        let route = weak.clone();
        desktop.on_open_url(move |url| {
            let notes = match url {
                "xrack-pocket://notes" => true,
                "xrack-pocket://tasks" => false,
                _ => return,
            };
            if let Some(mut app) = route.upgrade() {
                app.set_show_readings(false);
                app.set_show_notes(notes);
            }
        })?;
        pocket_tasks_notes::folders::register(&mut app, desktop, window.clone(), folder_app);
        app.on_transfer_note(move |notes, operation| {
            let Some(mut app) = weak.upgrade() else {
                return;
            };
            let weak = weak.clone();
            let window = window.clone();
            app.set_transfer_pending(true);
            app.set_transfer_status(String::new());
            if spawn_local(async move {
                let (result, success, canceled) = match operation.as_str() {
                    "save" => (
                        export_note(&window, &notes, false).await,
                        "Saved to Files",
                        "Save canceled",
                    ),
                    "bundle" => (
                        export_note(&window, &notes, true).await,
                        "Bundle exported",
                        "Export canceled",
                    ),
                    "share" => (
                        window.share_text(notes).await,
                        "Share target selected",
                        "Share canceled",
                    ),
                    "share-bundle" => (
                        share_note_bundle(&window, &notes).await,
                        "Share target selected",
                        "Share canceled",
                    ),
                    _ => (Err("Unknown note transfer operation.".into()), "", ""),
                };
                if let Some(mut app) = weak.upgrade() {
                    app.set_transfer_pending(false);
                    app.set_transfer_status(match result {
                        Ok(true) => success.into(),
                        Ok(false) => canceled.into(),
                        Err(error) => error,
                    });
                }
            })
            .is_err()
            {
                app.set_transfer_pending(false);
                app.set_transfer_status("The UI event loop is unavailable.".into());
            }
        });
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Pocket Tasks could not start: {error}");
    }
}

async fn export_note(window: &DesktopWindow, notes: &str, bundle: bool) -> Result<bool, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    if bundle {
        let paths = pocket_tasks_notes::write_bundle(staging.path(), notes)
            .map_err(|error| error.to_string())?;
        return window.export_files(paths).await;
    }
    let path = staging.path().join("inspection-notes.txt");
    std::fs::write(&path, notes).map_err(|error| error.to_string())?;
    window.export_file(path).await
}

async fn share_note_bundle(window: &DesktopWindow, notes: &str) -> Result<bool, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    let paths = pocket_tasks_notes::write_bundle(staging.path(), notes)
        .map_err(|error| error.to_string())?;
    window.share_files(paths).await
}
