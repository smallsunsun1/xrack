#[cfg(not(any(target_os = "ios", target_os = "android")))]
use crate::Window;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use xrack_runtime::{NativeDialogOptions, NativeDialogPresentation, NativeDialogResult};

#[cfg(target_os = "android")]
pub(crate) use crate::android::native_dialog::{
    AndroidDialogResult, ImportedFiles, SystemRequest as AndroidSystemRequest, present,
};

#[cfg(target_os = "ios")]
pub use crate::ios::native_dialog::IosPhotoThumbnail;
#[cfg(target_os = "ios")]
pub(crate) use crate::ios::native_dialog::{
    ColorRequest, DirectoryRequest, ImportedFolders, IosDialogResult, ModalQueue,
    OpenDocumentRequest, Transfer, TransferRequest, present,
};

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct PrintPdfRequest {
    pub path: PathBuf,
    pub title: String,
    pub reply: tokio::sync::oneshot::Sender<Result<bool, String>>,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct PreviewFileRequest {
    pub path: PathBuf,
    pub reply: tokio::sync::oneshot::Sender<Result<bool, String>>,
}

pub(super) struct ExportSnapshot {
    path: PathBuf,
    _directory: tempfile::TempDir,
}

impl ExportSnapshot {
    pub(super) async fn new(
        source: &Path,
        name: &str,
        cache: Option<PathBuf>,
    ) -> Result<Self, String> {
        let source = source.to_owned();
        let name = name.to_owned();
        file_worker(move || {
            if !source.metadata()?.is_file() {
                return Err(io::Error::other("The export source must be a file."));
            }
            let mut input = File::open(source)?;
            if !input.metadata()?.is_file() {
                return Err(io::Error::other("The export source must be a file."));
            }
            let mut builder = tempfile::Builder::new();
            builder.prefix("xrack-export-");
            let directory = match cache {
                Some(root) => builder.tempdir_in(root),
                None => builder.tempdir(),
            }?;
            let path = directory.path().join(name);
            let mut output = File::create_new(&path)?;
            io::copy(&mut input, &mut output)?;
            output.sync_all()?;
            Ok(Self {
                path,
                _directory: directory,
            })
        })
        .await
        .map_err(|error| format!("Cannot prepare the export: {error}"))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    async fn save(self, destination: PathBuf) -> Result<(), String> {
        file_worker(move || {
            let directory = destination
                .parent()
                .ok_or_else(|| io::Error::other("The selected path has no parent directory."))?;
            let mut input = File::open(self.path())?;
            let mut output = tempfile::Builder::new()
                .prefix(".xrack-export-")
                .tempfile_in(directory)?;
            io::copy(&mut input, &mut output)?;
            output.as_file().sync_all()?;
            output.persist(&destination)?;
            Ok(())
        })
        .await
        .map_err(|error| format!("Cannot write the exported file: {error}"))
    }
}

pub(super) async fn file_worker<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (reply, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-files".into())
        .spawn(move || {
            let _ = reply.send(work());
        })?;
    result
        .await
        .map_err(|_| io::Error::other("The file worker stopped."))?
}

pub(super) async fn until_canceled<T>(
    canceled: impl std::future::Future<Output = ()>,
    operation: impl std::future::Future<Output = T>,
) -> Option<T> {
    use std::{future::poll_fn, pin::pin, task::Poll};

    let mut canceled = pin!(canceled);
    let mut operation = pin!(operation);
    poll_fn(|context| {
        if canceled.as_mut().poll(context).is_ready() {
            Poll::Ready(None)
        } else {
            operation.as_mut().poll(context).map(Some)
        }
    })
    .await
}

#[cfg(any(target_os = "ios", test))]
pub(super) async fn receive_color_with_preview(
    mut result: tokio::sync::oneshot::Receiver<Result<xrack_runtime::Color, String>>,
    mut previews: tokio::sync::watch::Receiver<xrack_runtime::Color>,
    mut on_preview: impl FnMut(xrack_runtime::Color),
) -> Result<xrack_runtime::Color, String> {
    use std::{
        future::poll_fn,
        pin::{Pin, pin},
        task::Poll,
    };

    enum Update {
        Preview(Option<xrack_runtime::Color>),
        Finished(Result<xrack_runtime::Color, String>),
    }

    let closed = || "the window closed before the color picker finished".to_owned();
    loop {
        let mut next = pin!(async {
            previews.changed().await.ok()?;
            Some(*previews.borrow_and_update())
        });
        let update = poll_fn(|context| {
            if let Poll::Ready(value) = Pin::new(&mut result).poll(context) {
                return Poll::Ready(Update::Finished(value.unwrap_or_else(|_| Err(closed()))));
            }
            next.as_mut().poll(context).map(Update::Preview)
        })
        .await;
        match update {
            Update::Finished(value) => return value,
            Update::Preview(Some(color)) => on_preview(color),
            Update::Preview(None) => return result.await.map_err(|_| closed())?,
        }
    }
}

#[cfg(test)]
#[test]
fn color_preview_coalesces_updates_and_yields_to_the_final_result() {
    use std::{
        cell::RefCell,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use tokio::sync::{oneshot, watch};
    use xrack_runtime::Color;

    let previews = RefCell::new(Vec::new());
    let (send, result) = oneshot::channel();
    let (update, updates) = watch::channel(Color(0x10203080));
    let mut selection = pin!(receive_color_with_preview(result, updates, |color| {
        previews.borrow_mut().push(color);
    }));
    let mut context = Context::from_waker(Waker::noop());
    assert!(selection.as_mut().poll(&mut context).is_pending());
    assert!(previews.borrow().is_empty());

    let latest = Color(0x30405080);
    update.send(Color(0x20304080)).unwrap();
    update.send(latest).unwrap();
    assert!(selection.as_mut().poll(&mut context).is_pending());
    assert_eq!(*previews.borrow(), [latest]);

    update.send(Color(0x40506080)).unwrap();
    let final_color = Color(0x50607080);
    send.send(Ok(final_color)).unwrap();
    assert_eq!(
        selection.as_mut().poll(&mut context),
        Poll::Ready(Ok(final_color))
    );
    assert_eq!(*previews.borrow(), [latest]);
}

#[cfg(test)]
#[test]
fn canceling_a_waiting_receiver_leaves_the_next_panel_queued() {
    use std::{
        future::Future,
        pin::pin,
        sync::Arc,
        task::{Context, Poll, Waker},
    };
    use tokio::sync::{Mutex, oneshot};

    let queue = Arc::new(Mutex::new(()));
    let current = queue.clone().try_lock_owned().unwrap();
    let (mut reply, receiver) = oneshot::channel::<()>();
    let mut canceled = pin!(until_canceled(reply.closed(), queue.clone().lock_owned()));
    let mut next = pin!(queue.lock_owned());
    let mut context = Context::from_waker(Waker::noop());
    assert!(canceled.as_mut().poll(&mut context).is_pending());
    assert!(next.as_mut().poll(&mut context).is_pending());

    drop(receiver);
    assert!(matches!(
        canceled.as_mut().poll(&mut context),
        Poll::Ready(None)
    ));
    assert!(next.as_mut().poll(&mut context).is_pending());
    drop(current);
    assert!(next.as_mut().poll(&mut context).is_ready());
}

#[cfg(test)]
#[test]
fn cancellation_takes_priority_over_a_ready_panel_result() {
    use std::{
        cell::Cell,
        future::ready,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    let polled = Cell::new(false);
    let mut response = pin!(until_canceled(ready(()), async { polled.set(true) }));
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(
        response.as_mut().poll(&mut context),
        Poll::Ready(None)
    ));
    assert!(!polled.get());
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub(crate) async fn present(
    window: &Window,
    request: &NativeDialogPresentation,
) -> NativeDialogResult {
    catch_backend(async {
        match request.options.as_ref() {
            NativeDialogOptions::File(options) => present_file(window, options, request).await,
            NativeDialogOptions::Message(options) => present_message(window, options).await,
        }
    })
    .await
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
async fn catch_backend(
    dialog: impl std::future::Future<Output = NativeDialogResult>,
) -> NativeDialogResult {
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        task::Poll,
    };

    let mut dialog = std::pin::pin!(dialog);
    // Some native bindings panic if the OS fails to allocate the dialog.
    std::future::poll_fn(|context| {
        catch_unwind(AssertUnwindSafe(|| dialog.as_mut().poll(context))).unwrap_or_else(|_| {
            Poll::Ready(NativeDialogResult::Failed(
                "The system dialog backend failed.".into(),
            ))
        })
    })
    .await
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
async fn present_file(
    window: &Window,
    options: &xrack_runtime::FileDialogOptions,
    request: &NativeDialogPresentation,
) -> NativeDialogResult {
    use xrack_runtime::FileDialogMode;

    let mut dialog = rfd::AsyncFileDialog::new().set_parent(window);
    if !options.title.is_empty() {
        dialog = dialog.set_title(&options.title);
    }
    if !options.directory.is_empty() {
        dialog = dialog.set_directory(&options.directory);
    }
    let filters = match options.filters() {
        Ok(filters) => filters,
        Err(message) => return NativeDialogResult::Failed(message.into()),
    };
    let snapshot = match options.export_request() {
        Ok(Some((source, name))) => {
            dialog = dialog.set_file_name(name);
            match until_canceled(
                request.wait_until_abandoned(),
                ExportSnapshot::new(source, name, None),
            )
            .await
            {
                Some(Ok(snapshot)) => Some(snapshot),
                Some(Err(error)) => return NativeDialogResult::Failed(error),
                None => return NativeDialogResult::Abandoned,
            }
        }
        Ok(None) => {
            if !options.file_name.is_empty() {
                dialog = dialog.set_file_name(&options.file_name);
            }
            None
        }
        Err(error) => return NativeDialogResult::Failed(error.into()),
    };
    // AppKit flattens filter groups into one list of allowed extensions.
    // An all-files group makes that list unrestricted.
    if !cfg!(target_os = "macos")
        || !filters
            .iter()
            .any(|(_, extensions)| extensions.contains(&"*"))
    {
        for (name, extensions) in filters {
            dialog = dialog.add_filter(name, &extensions);
        }
    }
    let selected = match options.mode {
        FileDialogMode::OpenFile => dialog.pick_file().await.map(|file| vec![file]),
        FileDialogMode::OpenFiles => dialog.pick_files().await,
        FileDialogMode::SaveFile => dialog.save_file().await.map(|file| vec![file]),
        FileDialogMode::SelectFolder => dialog.pick_folder().await.map(|file| vec![file]),
        FileDialogMode::SelectFolders => dialog.pick_folders().await,
    };
    let Some(files) = selected.filter(|files| !files.is_empty()) else {
        return NativeDialogResult::Canceled;
    };
    if let Some(snapshot) = snapshot {
        if request.is_abandoned() {
            return NativeDialogResult::Abandoned;
        }
        return match snapshot.save(files[0].path().to_owned()).await {
            Ok(()) => NativeDialogResult::Exported,
            Err(error) => NativeDialogResult::Failed(error),
        };
    }
    let paths = files
        .iter()
        .map(|file| file.path().to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>();
    paths.map_or_else(
        || NativeDialogResult::Failed("The selected path cannot be represented as UTF-8.".into()),
        NativeDialogResult::Files,
    )
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
async fn present_message(
    window: &Window,
    options: &xrack_runtime::MessageDialogOptions,
) -> NativeDialogResult {
    use xrack_runtime::{MessageButtons, MessageLevel, StandardButtonKind};

    let level = match options.level {
        MessageLevel::Info => rfd::MessageLevel::Info,
        MessageLevel::Warning => rfd::MessageLevel::Warning,
        MessageLevel::Error => rfd::MessageLevel::Error,
    };
    let buttons = match options.buttons {
        MessageButtons::Ok => rfd::MessageButtons::Ok,
        MessageButtons::OkCancel => rfd::MessageButtons::OkCancel,
        MessageButtons::YesNo => rfd::MessageButtons::YesNo,
        MessageButtons::YesNoCancel => rfd::MessageButtons::YesNoCancel,
    };
    let (title, description) = if options.title.is_empty() {
        (&options.text, options.informative_text.clone())
    } else {
        let description = [options.text.as_str(), options.informative_text.as_str()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        (&options.title, description)
    };
    let result = rfd::AsyncMessageDialog::new()
        .set_parent(window)
        .set_title(title)
        .set_description(description)
        .set_level(level)
        .set_buttons(buttons)
        .show()
        .await;
    NativeDialogResult::Button(match result {
        rfd::MessageDialogResult::Ok => StandardButtonKind::Ok,
        rfd::MessageDialogResult::Yes => StandardButtonKind::Yes,
        rfd::MessageDialogResult::No => StandardButtonKind::No,
        rfd::MessageDialogResult::Cancel => StandardButtonKind::Cancel,
        rfd::MessageDialogResult::Custom(_) => {
            return NativeDialogResult::Failed(
                "The system message dialog returned an unknown button.".into(),
            );
        }
    })
}

#[cfg(not(any(
    target_os = "ios",
    target_os = "android",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
)))]
pub(crate) async fn present(_: &Window, _: &NativeDialogPresentation) -> NativeDialogResult {
    NativeDialogResult::Failed("Native dialogs are unavailable on this platform.".into())
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
mod tests {
    use super::{ExportSnapshot, NativeDialogResult, catch_backend};

    #[test]
    fn native_backend_panics_report_failure() {
        let result = pollster::block_on(catch_backend(async { panic!("backend is unavailable") }));
        assert!(matches!(result, NativeDialogResult::Failed(_)));
    }

    #[test]
    fn export_writes_the_snapshot_taken_before_the_picker() -> Result<(), Box<dyn std::error::Error>>
    {
        let root = tempfile::tempdir()?;
        let source = root.path().join("draft.txt");
        std::fs::write(&source, "Snapshot 巡检")?;
        let snapshot = pollster::block_on(ExportSnapshot::new(&source, "report.txt", None))?;
        assert_eq!(
            snapshot.path().file_name().and_then(|name| name.to_str()),
            Some("report.txt")
        );
        std::fs::write(&source, "New draft")?;
        let destination = root.path().join("finished.txt");
        std::fs::write(&destination, "Old result")?;
        pollster::block_on(snapshot.save(destination.clone()))?;
        assert_eq!(std::fs::read_to_string(destination)?, "Snapshot 巡检");
        assert_eq!(std::fs::read_to_string(source)?, "New draft");
        Ok(())
    }
}
