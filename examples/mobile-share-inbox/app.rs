use xrack_platform_winit::Desktop;
#[cfg(target_os = "android")]
use {
    inbox_ui::ShareInboxPage,
    std::{fs, io, rc::Rc, sync::Arc},
    tokio::{runtime::Runtime, sync::Mutex},
    xrack_platform_winit::{ShareInbox, spawn_local},
    xrack_runtime::WeakComponent,
};

xrack_platform_winit::mobile_main!(setup);

#[cfg(target_os = "android")]
#[derive(Clone)]
struct Page {
    inbox: ShareInbox,
    serial: Rc<Mutex<()>>,
    io: Arc<Runtime>,
    view: WeakComponent<ShareInboxPage>,
}

#[cfg(target_os = "android")]
impl Page {
    fn update(&self, acknowledge: Option<String>, message: Option<String>) {
        let page = self.clone();
        let _task = spawn_local(async move {
            let _guard = page.serial.lock().await;
            let inbox = page.inbox.clone();
            let loaded = page
                .io
                .spawn_blocking(move || -> io::Result<_> {
                    if let Some(id) = acknowledge {
                        inbox.acknowledge(&id)?;
                    }
                    let pending = inbox.pending()?;
                    let mut parts = Vec::new();
                    let mut id = String::new();
                    if let Some(share) = pending.first() {
                        id = share.id.clone();
                        parts.extend(share.text.iter().cloned());
                        for path in &share.files {
                            parts.push(fs::read_to_string(path)?.trim().into());
                        }
                    }
                    Ok((pending.len() as i64, id, parts.join(" | ")))
                })
                .await;
            let Some(mut view) = page.view.upgrade() else {
                return;
            };
            match loaded {
                Ok(Ok((count, id, contents))) => {
                    view.set_pending(count);
                    view.set_delivery_id(id);
                    view.set_contents(contents);
                    if let Some(message) = message {
                        view.set_status(message);
                    }
                }
                Ok(Err(error)) => view.set_status(error.to_string()),
                Err(error) => view.set_status(error.to_string()),
            }
        });
    }
}

#[cfg(target_os = "android")]
fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut view = ShareInboxPage::new();
    let page = Page {
        inbox: desktop.share_inbox()?,
        serial: Rc::new(Mutex::new(())),
        io: Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .build()
                .map_err(|error| error.to_string())?,
        ),
        view: view.as_weak(),
    };
    let refresh = page.clone();
    view.on_refresh(move || refresh.update(None, None));
    let acknowledge = page.clone();
    view.on_acknowledge(move |id| acknowledge.update(Some(id), Some("Share imported".into())));
    let received = page.clone();
    desktop.on_open_documents_inbox(4096, move |result| {
        let message = match result {
            Ok(_) => "Share saved".into(),
            Err(error) => format!("Could not save share: {error}"),
        };
        received.update(None, Some(message));
    })?;
    desktop.open(view)?;
    page.update(None, None);
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn setup(_: &Desktop) -> Result<(), String> {
    Err("Run the share inbox example on Android.".into())
}
