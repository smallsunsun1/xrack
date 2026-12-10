//! File drag sources attached to named mobile layout elements.

use crate::{UserEvent, Window, desktop::WindowEvents};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::watch;
use xrack_layout::{Interaction, LayoutNode};
use xrack_runtime::Node;

#[cfg(target_os = "android")]
use crate::android::file_drag::NativeFileDrag;
#[cfg(target_os = "ios")]
use crate::ios::file_drag::NativeFileDrag;

/// Files to offer from a dedicated drag handle in the current mobile layout.
pub struct FileDragOptions {
    pub anchor: String,
    pub files: Vec<PathBuf>,
    pub max_total_bytes: u64,
}

impl FileDragOptions {
    pub fn new(anchor: impl Into<String>, files: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            anchor: anchor.into(),
            files: files.into_iter().collect(),
            max_total_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDragStatus {
    Preparing,
    Ready,
    Failed(String),
    Closed,
}

/// Keep this handle alive while its named region should initiate system file drags.
pub struct FileDrag {
    events: WindowEvents,
    port: Arc<Port>,
}

impl FileDrag {
    pub fn status(&self) -> FileDragStatus {
        self.port
            .state
            .borrow()
            .clone()
            .unwrap_or(FileDragStatus::Closed)
    }

    /// Wait for the private batch and native gesture surface to be ready, even if the anchor is hidden.
    pub async fn ready(&self) -> Result<(), String> {
        let mut state = self.port.state.subscribe();
        loop {
            match state.borrow_and_update().clone() {
                Some(FileDragStatus::Ready) => return Ok(()),
                Some(FileDragStatus::Failed(error)) => return Err(error),
                Some(FileDragStatus::Closed) | None => {
                    return Err("The file drag source is closed.".into());
                }
                Some(FileDragStatus::Preparing) => {}
            }
            state
                .changed()
                .await
                .map_err(|_| "The file drag source is closed.")?;
        }
    }
}

impl Drop for FileDrag {
    fn drop(&mut self) {
        self.port.state.send_replace(None);
        self.events
            .post(UserEvent::FileDrag(Command::Remove(self.port.id)));
    }
}

pub(crate) struct Port {
    pub(crate) id: u64,
    state: watch::Sender<Option<FileDragStatus>>,
}

impl Port {
    pub(crate) fn update(&self, status: FileDragStatus) {
        self.state.send_if_modified(|state| {
            if state.is_none() {
                return false;
            }
            *state = Some(status);
            true
        });
    }
}

pub(crate) struct Source {
    pub(crate) anchor: String,
    #[cfg(target_os = "android")]
    pub(crate) paths: Vec<PathBuf>,
    #[cfg(target_os = "android")]
    pub(crate) max_total_bytes: u64,
    #[cfg(target_os = "ios")]
    pub(crate) documents: crate::OpenedDocuments,
    pub(crate) port: Arc<Port>,
}

pub(crate) enum Command {
    Attach(Source),
    Remove(u64),
}

pub(crate) async fn attach(
    events: WindowEvents,
    options: FileDragOptions,
) -> Result<FileDrag, String> {
    if options.anchor.trim().is_empty() {
        return Err("A file drag needs a named layout anchor.".into());
    }
    if !(1..=32).contains(&options.files.len()) || options.max_total_bytes == 0 {
        return Err("A file drag needs one to 32 files and a positive byte limit.".into());
    }
    if options
        .files
        .iter()
        .any(|path| !path.is_absolute() || path.to_str().is_none())
    {
        return Err("File drag sources must be absolute, UTF-8 file paths.".into());
    }
    #[cfg(target_os = "ios")]
    let documents = crate::ios::file_drag::prepare(options.files, options.max_total_bytes).await?;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let port = Arc::new(Port {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        state: watch::Sender::new(Some(FileDragStatus::Preparing)),
    });
    let source = Source {
        anchor: options.anchor,
        #[cfg(target_os = "android")]
        paths: options.files,
        #[cfg(target_os = "android")]
        max_total_bytes: options.max_total_bytes,
        #[cfg(target_os = "ios")]
        documents,
        port: port.clone(),
    };
    if !events.post(UserEvent::FileDrag(Command::Attach(source))) {
        return Err("The XRack window is closed.".into());
    }
    Ok(FileDrag { events, port })
}

#[derive(Default)]
pub(crate) struct FileDrags(BTreeMap<u64, (Source, Option<NativeFileDrag>)>);

impl FileDrags {
    pub(crate) fn command(&mut self, command: Command) {
        match command {
            Command::Attach(source) => {
                self.0.insert(source.port.id, (source, None));
            }
            Command::Remove(id) => {
                self.0.remove(&id);
            }
        }
    }

    pub(crate) fn sync(
        &mut self,
        window: &Window,
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
    ) {
        for (source, native) in self.0.values_mut() {
            if matches!(
                *source.port.state.borrow(),
                None | Some(FileDragStatus::Failed(_))
            ) {
                continue;
            }
            let bounds =
                crate::web_view::file_drag_anchor_bounds(scene, layout, input, &source.anchor);
            let result = (|| {
                if native.is_none() {
                    *native = Some(NativeFileDrag::new(window, source)?);
                }
                if let Some(native) = native {
                    native.place(bounds, window.scale_factor())?;
                }
                Ok::<_, String>(())
            })();
            if let Err(error) = result {
                source.port.update(FileDragStatus::Failed(error));
                *native = None;
            }
        }
    }

    pub(crate) fn suspend(&mut self) {
        for (_, native) in self.0.values_mut() {
            if let Some(native) = native {
                let _ = native.place(None, 1.0);
            }
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn source_at(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
        point: xrack_layout::Point,
    ) -> Option<u64> {
        self.0.iter().rev().find_map(|(&id, (source, native))| {
            if native.is_none()
                || !matches!(*source.port.state.borrow(), Some(FileDragStatus::Ready))
            {
                return None;
            }
            crate::web_view::file_drag_anchor_bounds(scene, layout, input, &source.anchor)
                .is_some_and(|bounds| bounds.contains(point))
                .then_some(id)
        })
    }

    #[cfg(target_os = "android")]
    pub(crate) fn begin(&self, id: u64) -> bool {
        self.0
            .get(&id)
            .and_then(|(_, native)| native.as_ref())
            .is_some_and(|native| native.begin().is_ok())
    }
}

impl Drop for FileDrags {
    fn drop(&mut self) {
        for (source, _) in self.0.values() {
            source.port.state.send_replace(None);
        }
    }
}
