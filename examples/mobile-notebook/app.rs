mod storage;

use notebook_ui::Notebook;
use std::{cell::RefCell, io};
use storage::ExportCopy;
use xrack_platform_winit::{Desktop, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let path = desktop.application_data_dir()?.join("notebook/draft.txt");
    let cache = desktop
        .application_cache_dir()
        .map(|path| path.join("notebook"));
    let ui = Notebook::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The notebook window was released")?;

    let load_path = path.clone();
    let load_ui = weak.clone();
    spawn_local(async move {
        let result = run_file_job(move || storage::load(&load_path)).await;
        let Some(mut ui) = load_ui.upgrade() else {
            return;
        };
        match result {
            Ok(Some(draft)) => {
                ui.set_draft(draft.clone());
                ui.set_saved_draft(draft);
                ui.set_status("Draft restored".into());
            }
            Ok(None) => ui.set_status("New draft".into()),
            Err(error) => ui.set_status(format!("Could not load draft: {error}")),
        }
        ui.set_busy(false);
    })
    .map_err(|error| error.to_string())?;

    let save_ui = weak.clone();
    ui.on_save_draft(move || {
        let Some(mut ui) = save_ui.upgrade() else {
            return;
        };
        if ui.get_busy() {
            return;
        }
        let weak = save_ui.clone();
        let path = path.clone();
        ui.set_busy(true);
        ui.set_status("Saving draft".into());
        let draft = ui.get_draft();
        if let Err(error) = spawn_local(async move {
            let result = run_file_job(move || {
                storage::save(&path, &draft)?;
                Ok(draft)
            })
            .await;
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok(draft) => {
                    ui.set_saved_draft(draft);
                    ui.set_status("Draft saved".into());
                }
                Err(error) => ui.set_status(format!("Could not save draft: {error}")),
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
        let window = window.clone();
        let weak = weak.clone();
        let draft = ui.get_draft();
        ui.set_busy(true);
        ui.set_status("Preparing export".into());
        if let Err(error) = spawn_local(async move {
            let result = match run_file_job(move || ExportCopy::stage(&cache, &draft)).await {
                Ok(copy) => window.export_file(copy.path()).await,
                Err(error) => Err(error.to_string()),
            };
            let Some(mut ui) = weak.upgrade() else { return };
            ui.set_status(match result {
                Ok(true) => "Copy exported".into(),
                Ok(false) => "Export canceled".into(),
                Err(error) => format!("Could not export: {error}"),
            });
            ui.set_busy(false);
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
