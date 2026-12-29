use document_ui::OpenDocumentDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{
    ApplicationStateStore, Desktop, DesktopWindow, MobileDocument, spawn_local,
};

xrack_platform_winit::mobile_main!(setup);

const KEY: &str = "open-document";
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
enum Action {
    Open(bool),
    Restore,
    Save,
    Forget,
}

enum Update {
    Opened(MobileDocument, String, String),
    Saved(String),
    Canceled,
    Forgotten,
}

struct Editor {
    desktop: Desktop,
    window: DesktopWindow,
    store: ApplicationStateStore,
    document: RefCell<Option<MobileDocument>>,
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let store = desktop.application_state_store()?;
    let ui = OpenDocumentDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The document window was released")?;
    let editor = Rc::new(Editor {
        desktop: desktop.clone(),
        window,
        store,
        document: RefCell::new(None),
    });
    let run = move |action| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        let weak = weak.clone();
        let editor = editor.clone();
        let draft = ui.get_draft();
        if let Err(error) = spawn_local(async move {
            let result = editor.perform(action, draft).await;
            let Some(mut ui) = weak.upgrade() else { return };
            match result {
                Ok(Update::Opened(document, text, message)) => {
                    ui.set_document_name(document.name().into());
                    ui.set_writable(document.is_writable());
                    ui.invoke_replace_draft(text);
                    ui.set_opened(true);
                    ui.set_status(message);
                    editor.document.replace(Some(document));
                }
                Ok(Update::Saved(message)) => ui.set_status(message),
                Ok(Update::Canceled) => ui.set_status("Selection canceled".into()),
                Ok(Update::Forgotten) => {
                    ui.set_opened(false);
                    ui.set_writable(false);
                    ui.invoke_replace_draft(String::new());
                    ui.set_document_name("No document open".into());
                    ui.set_status("Document forgotten".into());
                    editor.document.replace(None);
                }
                Err(error) => ui.set_status(error),
            }
            ui.set_busy(false);
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    };
    let open = run.clone();
    ui.on_open_document(move || open(Action::Open(true)));
    let read = run.clone();
    ui.on_open_read_only(move || read(Action::Open(false)));
    let restore = run.clone();
    ui.on_restore_document(move || restore(Action::Restore));
    let save = run.clone();
    ui.on_save_document(move || save(Action::Save));
    ui.on_forget_document(move || run(Action::Forget));
    Ok(())
}

impl Editor {
    async fn perform(&self, action: Action, draft: String) -> Result<Update, String> {
        let store = self.store.clone();
        match action {
            Action::Open(writable) => {
                let Some(document) = self.window.open_document(["txt"], writable).await? else {
                    return Ok(Update::Canceled);
                };
                let (document, text, previous) = on_worker(move || {
                    let text = read_text(&document)?;
                    let previous = store.load(KEY).map_err(display)?;
                    let saved = remember(&store, &document)?;
                    let previous = previous.filter(|old| old.get(1..) != saved.get(1..));
                    Ok((document, text, previous))
                })
                .await?;
                let mut message = if writable {
                    "Opened original"
                } else {
                    "Opened read-only"
                }
                .to_owned();
                if let Some(previous) = previous
                    && let Err(error) = self.release(previous).await
                {
                    message.push_str(&format!(". Could not release the previous grant. {error}"));
                }
                Ok(Update::Opened(document, text, message))
            }
            Action::Restore => {
                let bookmark = on_worker(move || store.load(KEY).map_err(display))
                    .await?
                    .ok_or("No saved document")?;
                let (mode, bytes) = bookmark.split_first().ok_or("Invalid document bookmark")?;
                let document = self
                    .desktop
                    .restore_document(bytes.to_vec(), *mode == 1)
                    .await?;
                let (document, text) = on_worker(move || {
                    let text = read_text(&document)?;
                    Ok((document, text))
                })
                .await?;
                Ok(Update::Opened(document, text, "Document restored".into()))
            }
            Action::Save => {
                let document = self.document.borrow().clone().ok_or("No document open")?;
                on_worker(move || {
                    if draft.len() > MAX_BYTES {
                        return Err("The editor accepts at most 1 MiB.".into());
                    }
                    document.replace(draft.as_bytes())?;
                    let message = match remember(&store, &document) {
                        Ok(_) => "Document saved".into(),
                        Err(error) => {
                            format!("Document saved. Could not refresh its bookmark. {error}")
                        }
                    };
                    Ok(Update::Saved(message))
                })
                .await
            }
            Action::Forget => {
                let store = self.store.clone();
                if let Some(bookmark) = on_worker(move || store.load(KEY).map_err(display)).await? {
                    self.release(bookmark).await?;
                }
                let store = self.store.clone();
                on_worker(move || store.remove(KEY).map_err(display)).await?;
                Ok(Update::Forgotten)
            }
        }
    }

    async fn release(&self, bookmark: Vec<u8>) -> Result<(), String> {
        #[cfg(target_os = "android")]
        if let Some((_, data)) = bookmark.split_first() {
            return self.desktop.release_document_access(data.to_vec()).await;
        }
        #[cfg(target_os = "ios")]
        drop(bookmark);
        Ok(())
    }
}

fn read_text(document: &MobileDocument) -> Result<String, String> {
    String::from_utf8(document.read(MAX_BYTES)?).map_err(|_| "Choose a UTF-8 text document.".into())
}

fn remember(store: &ApplicationStateStore, document: &MobileDocument) -> Result<Vec<u8>, String> {
    let mut bookmark = vec![u8::from(document.is_writable())];
    bookmark.extend(document.bookmark_data()?);
    store.save(KEY, &bookmark).map_err(display)?;
    Ok(bookmark)
}

fn display(error: std::io::Error) -> String {
    error.to_string()
}

async fn on_worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-document-editor".into())
        .spawn(move || {
            let _ = send.send(work());
        })
        .map_err(display)?;
    receive.await.map_err(|_| "The document worker stopped.")?
}
