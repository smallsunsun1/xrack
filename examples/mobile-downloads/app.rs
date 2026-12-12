use std::{
    cell::{Cell, RefCell},
    io::{self, Read},
    rc::Rc,
};
use transfer_ui::DownloadPage;
use xrack_platform_winit::{
    ApplicationState, ApplicationStateStore, Desktop, DownloadState, DownloadStatus,
    MobileDownloads, spawn_local,
};

xrack_platform_winit::mobile_main!(setup);

const KEY: &str = "download-id";

#[derive(Clone, Copy)]
enum Action {
    Restore,
    Start,
    Remove,
    Preview,
    Refresh,
}

struct DownloadsPage {
    downloads: MobileDownloads,
    store: ApplicationStateStore,
    id: RefCell<Option<String>>,
    polling: Cell<bool>,
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let state = Rc::new(DownloadsPage {
        downloads: desktop.downloads()?,
        store: desktop.application_state_store()?,
        id: RefCell::new(None),
        polling: Cell::new(false),
    });
    let mut page = DownloadPage::new();
    page.set_show_url(true);
    page.set_download_url(endpoint());
    let weak = page.as_weak();
    let submit = move |action: Action| {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        let refresh = matches!(action, Action::Refresh);
        if page.get_busy() || (refresh && state.polling.replace(true)) {
            return;
        }
        if !refresh {
            page.set_busy(true);
        }
        let model = state.clone();
        let ui = weak.clone();
        let endpoint = page.get_download_url();
        if let Err(error) = spawn_local(async move {
            let result = model.perform(action, endpoint).await;
            if refresh {
                model.polling.set(false);
            }
            if let Some(mut page) = ui.upgrade() {
                match result {
                    Ok(Some(Update::Status(status))) if !refresh || !page.get_busy() => {
                        apply_status(&mut page, status.as_ref());
                    }
                    Ok(Some(Update::Removed)) => {
                        apply_status(&mut page, None);
                        page.set_status("Download removed".into());
                    }
                    Ok(Some(Update::Preview(text))) => page.set_details(text),
                    Err(error) if !refresh || !page.get_busy() => page.set_status(error),
                    _ => {}
                }
                if !refresh {
                    page.set_busy(false);
                }
            }
        }) {
            if refresh {
                state.polling.set(false);
            } else {
                page.set_busy(false);
            }
            page.set_status(error.to_string());
        }
    };
    let start = submit.clone();
    page.on_start(move || start(Action::Start));
    let remove = submit.clone();
    page.on_remove(move || remove(Action::Remove));
    let preview = submit.clone();
    page.on_preview(move || preview(Action::Preview));
    let refresh = submit.clone();
    page.on_refresh_progress(move || refresh(Action::Refresh));
    let weak = page.as_weak();
    desktop.on_application_state_changed(move |state| {
        if let Some(mut page) = weak.upgrade() {
            page.set_observe_progress(state == ApplicationState::Active);
        }
    })?;
    desktop.open(page)?;
    submit(Action::Restore);
    Ok(())
}

enum Update {
    Status(Option<DownloadStatus>),
    Preview(String),
    Removed,
}

impl DownloadsPage {
    async fn perform(&self, action: Action, endpoint: String) -> Result<Option<Update>, String> {
        let previous = self.id.borrow().clone();
        let store = self.store.clone();
        match action {
            Action::Restore => {
                let id = worker(move || store.load(KEY)).await?;
                self.id.replace(
                    id.map(String::from_utf8)
                        .transpose()
                        .map_err(|error| error.to_string())?,
                );
            }
            Action::Start => {
                let id = self
                    .downloads
                    .enqueue(&endpoint, Some("XRack offline sample"))
                    .await?;
                let saved = id.clone();
                if let Err(error) = worker(move || store.save(KEY, saved.as_bytes())).await {
                    let _ = self.downloads.remove(&id).await;
                    return Err(error);
                }
                self.id.replace(Some(id));
                if let Some(previous) = previous {
                    self.downloads.remove(&previous).await?;
                }
            }
            Action::Remove => {
                if let Some(previous) = previous {
                    self.downloads.remove(&previous).await?;
                }
                self.id.replace(None);
                worker(move || store.remove(KEY)).await?;
                return Ok(Some(Update::Removed));
            }
            Action::Preview => {
                let id = previous.ok_or("Download a file before opening it.")?;
                let file = self
                    .downloads
                    .status(&id)
                    .await?
                    .and_then(|status| status.file)
                    .ok_or("The completed file is unavailable.")?;
                return worker(move || {
                    let mut bytes = Vec::new();
                    std::fs::File::open(file)?
                        .take(256)
                        .read_to_end(&mut bytes)?;
                    let first = bytes
                        .split(|byte| *byte == b'\n')
                        .next()
                        .unwrap_or_default();
                    Ok(Some(Update::Preview(
                        String::from_utf8_lossy(first).into_owned(),
                    )))
                })
                .await;
            }
            Action::Refresh => {}
        }
        let Some(id) = self.id.borrow().clone() else {
            return Ok(Some(Update::Status(None)));
        };
        let snapshot = self.downloads.status(&id).await?;
        Ok((self.id.borrow().as_deref() == Some(id.as_str())).then_some(Update::Status(snapshot)))
    }
}

fn apply_status(page: &mut DownloadPage, status: Option<&DownloadStatus>) {
    let Some(status) = status else {
        page.set_status("Ready to download".into());
        page.set_details(String::new());
        page.set_active(false);
        page.set_has_file(false);
        page.set_fraction(0.0);
        return;
    };
    let text = match status.state {
        DownloadState::Queued => "Queued".into(),
        DownloadState::Running => "Downloading".into(),
        DownloadState::Completed => "Downloaded".into(),
        DownloadState::Failed => format!(
            "Download failed ({})",
            status.error_code.unwrap_or_default()
        ),
    };
    page.set_status(text);
    page.set_details(format!("{} bytes received", status.received_bytes));
    page.set_active(matches!(
        status.state,
        DownloadState::Queued | DownloadState::Running
    ));
    page.set_has_file(status.file.is_some());
    let fraction = status
        .total_bytes
        .filter(|total| *total != 0)
        .map_or(0.0, |total| {
            (status.received_bytes as f64 / total as f64).clamp(0.0, 1.0)
        });
    page.set_fraction(fraction);
}

async fn worker<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-download-sample".into())
        .spawn(move || {
            let _ = send.send(work());
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|_| "The storage operation stopped.")?
        .map_err(|error| error.to_string())
}

fn endpoint() -> String {
    if let Some(url) = std::env::args()
        .skip_while(|arg| arg != "--download-url")
        .nth(1)
    {
        return url;
    }
    #[cfg(target_os = "android")]
    return "http://10.0.2.2:8844/file".into();
    #[cfg(target_os = "ios")]
    "http://localhost:8844/file".into()
}
