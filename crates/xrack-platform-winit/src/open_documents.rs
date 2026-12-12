//! Application-level imports from the platform's document opening events.

use crate::desktop::DesktopEvent;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
};
use tempfile::TempDir;

#[cfg(target_os = "android")]
use crate::android::host::EventLoopProxy;
#[cfg(target_os = "ios")]
use winit::event_loop::EventLoopProxy;

#[cfg(target_os = "android")]
pub(crate) type Documents = jni::refs::Global<jni::objects::JObject<'static>>;
#[cfg(target_os = "ios")]
pub(crate) type Documents = Vec<objc2::rc::Retained<objc2_foundation::NSURL>>;

/// App-owned copies of a single document-open event. Keep this object alive
/// while accessing its files. Dropping it releases the temporary copies.
#[derive(Clone)]
pub struct OpenedDocuments {
    _directory: Arc<TempDir>,
    paths: Vec<PathBuf>,
    shared_text: Option<String>,
}

impl OpenedDocuments {
    pub(crate) fn new(
        directory: TempDir,
        paths: Vec<PathBuf>,
        shared_text: Option<String>,
    ) -> Self {
        Self {
            _directory: Arc::new(directory),
            paths,
            shared_text,
        }
    }

    /// Plain text carried by the share, including links supplied as text.
    pub fn shared_text(&self) -> Option<&str> {
        self.shared_text.as_deref()
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DeliveryMode {
    Temporary,
    #[cfg(target_os = "android")]
    ShareInbox,
}

pub(crate) enum Delivery {
    Temporary(Result<OpenedDocuments, String>),
    #[cfg(target_os = "android")]
    Saved(Result<crate::ReceivedShare, String>),
}

pub(crate) type Inbox = SyncSender<(Documents, u64, DeliveryMode)>;

pub(crate) fn start(
    proxy: EventLoopProxy<DesktopEvent>,
    #[cfg(target_os = "android")] app: android_activity::AndroidApp,
) -> Result<Inbox, String> {
    let (send, receive) = mpsc::sync_channel::<(Documents, u64, DeliveryMode)>(8);
    std::thread::Builder::new()
        .name("xrack-document-open".into())
        .spawn(move || {
            while let Ok((sources, limit, mode)) = receive.recv() {
                let delivery = match mode {
                    DeliveryMode::Temporary => {
                        #[cfg(target_os = "android")]
                        let result = crate::android::document_open::copy(&app, &sources, limit);
                        #[cfg(target_os = "ios")]
                        let result = crate::ios::document_open::copy(sources, limit);
                        Delivery::Temporary(result)
                    }
                    #[cfg(target_os = "android")]
                    DeliveryMode::ShareInbox => {
                        Delivery::Saved(crate::android::document_open::save(&app, &sources, limit))
                    }
                };
                if proxy
                    .send_event(DesktopEvent::DocumentsReady(delivery))
                    .is_err()
                {
                    break;
                }
            }
        })
        .map_err(|error| format!("Cannot start the document import worker: {error}"))?;
    Ok(send)
}

pub(crate) fn staging(cache: &Path) -> Result<TempDir, String> {
    tempfile::Builder::new()
        .prefix("xrack-open-")
        .tempdir_in(cache)
        .map_err(|error| error.to_string())
}
