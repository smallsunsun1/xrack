mod barcode;
mod camera;
mod contact;
mod date_time;
mod documents;
mod intent;
mod message;
mod photos;
mod share;

use crate::{
    DeviceAuthentication, MobilePermission, PermissionStatus, device_authentication,
    mobile_navigation,
    native_dialog::{ExportSnapshot, until_canceled},
    permission::{Operation, Request},
    photo_library,
};
use android_activity::AndroidApp;
pub(crate) use barcode::scan_barcode;
pub(crate) use camera::{capture_photo, record_video};
pub(crate) use contact::select_contact;
pub(crate) use date_time::select_date_time;
pub(crate) use documents::ImportedFiles;
use documents::Picker;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
};
pub(crate) use photos::select_media;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use tokio::sync::oneshot;
use xrack_runtime::{
    FileDialogMode, MessageButtons, NativeDialogOptions, NativeDialogPresentation,
    NativeDialogResult, StandardButtonKind,
};

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static PENDING: LazyLock<Mutex<HashMap<i64, PendingReply>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static BUSY_ACTIVITIES: LazyLock<Mutex<HashSet<usize>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

struct Pending<'a>(i64, Option<&'a AndroidApp>);

struct PendingReply {
    send: oneshot::Sender<NativeDialogResult>,
    kind: DialogKind,
    share: Option<share::ShareRequest>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Document(Picker),
    Photos,
    Message(MessageButtons),
    Share,
    Permission,
    Authentication,
    Camera,
    SaveMedia,
    PrintPdf,
    PreviewFile,
    CalendarEvent,
    ExternalTarget,
}

enum Dialog<'a> {
    Document(Picker, &'a str, &'a [String]),
    Media(i32, crate::media_selection::MediaKind),
    Message(MessageButtons, &'a str, &'a str),
    FolderBatch(i32),
    ShareText(&'a str),
    ShareFiles(&'a share::FileIntent),
    Permission(&'a str),
    Authentication(&'a str),
    Camera(&'a str, Option<&'a crate::video_capture::Limits>),
    SaveMedia(&'a str, crate::media_selection::MediaKind),
    PrintPdf(&'a str, &'a str),
    PreviewFile(&'a share::FileIntent),
    CalendarEvent(&'a crate::CalendarEvent),
    ExternalTarget(&'a mobile_navigation::Target),
}

impl Dialog<'_> {
    fn kind(&self) -> DialogKind {
        match self {
            Self::Document(picker, ..) => DialogKind::Document(*picker),
            Self::Media(..) => DialogKind::Photos,
            Self::Message(buttons, ..) => DialogKind::Message(*buttons),
            Self::FolderBatch(_) => DialogKind::Message(MessageButtons::YesNoCancel),
            Self::ShareText(_) | Self::ShareFiles(_) => DialogKind::Share,
            Self::Permission(_) => DialogKind::Permission,
            Self::Authentication(_) => DialogKind::Authentication,
            Self::Camera(..) => DialogKind::Camera,
            Self::SaveMedia(..) => DialogKind::SaveMedia,
            Self::PrintPdf(..) => DialogKind::PrintPdf,
            Self::PreviewFile(_) => DialogKind::PreviewFile,
            Self::CalendarEvent(_) => DialogKind::CalendarEvent,
            Self::ExternalTarget(_) => DialogKind::ExternalTarget,
        }
    }
}

pub(crate) async fn mobile_navigation(request: mobile_navigation::Request, app: AndroidApp) {
    if request.reply.is_closed() {
        return;
    }
    let result = open(&app, Dialog::ExternalTarget(&request.target))
        .await
        .and_then(|panel| match panel.result {
            NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(true),
            NativeDialogResult::Canceled => Ok(false),
            NativeDialogResult::Failed(error) => Err(error),
            _ => Err("The Android activity returned an unexpected launch result.".into()),
        });
    let _ = request.reply.send(result);
}

pub(crate) async fn print_pdf(request: crate::native_dialog::PrintPdfRequest, app: AndroidApp) {
    if request.reply.is_closed() {
        return;
    }
    let result = match request.path.to_str() {
        Some(path) => open(&app, Dialog::PrintPdf(path, &request.title))
            .await
            .and_then(|panel| match panel.result {
                NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(true),
                NativeDialogResult::Canceled => Ok(false),
                NativeDialogResult::Failed(error) => Err(error),
                _ => Err("Android returned an unexpected print result.".into()),
            }),
        None => Err("The PDF path is not valid UTF-8.".into()),
    };
    let _ = request.reply.send(result);
}

pub(crate) async fn preview_file(
    request: crate::native_dialog::PreviewFileRequest,
    app: AndroidApp,
) {
    let result = handoff_files(
        app,
        vec![request.path],
        &request.reply,
        FileHandoff::Preview,
    )
    .await;
    let _ = request.reply.send(result);
}

pub(crate) async fn edit_calendar_event(request: crate::calendar_event::Request, app: AndroidApp) {
    use crate::CalendarEventOutcome::{Opened, Unavailable};

    if request.reply.is_closed() {
        return;
    }
    let result = open(&app, Dialog::CalendarEvent(&request.draft))
        .await
        .and_then(|panel| match panel.result {
            NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(Opened),
            NativeDialogResult::Canceled => Ok(Unavailable),
            NativeDialogResult::Failed(error) => Err(error),
            _ => Err("Android returned an unexpected calendar editor result.".into()),
        });
    let _ = request.reply.send(result);
}

pub(crate) async fn permission(request: Request, app: AndroidApp) {
    if request.reply.is_closed() {
        return;
    }
    let name = match request.permission {
        MobilePermission::Camera => "android.permission.CAMERA",
        MobilePermission::Location => "android.permission.ACCESS_COARSE_LOCATION",
        MobilePermission::Microphone => "android.permission.RECORD_AUDIO",
        MobilePermission::Notifications => "android.permission.POST_NOTIFICATIONS",
    };
    let result = match runtime_permission_status(&app, name) {
        Ok(1) => Ok(PermissionStatus::Granted),
        Ok(2) => Ok(PermissionStatus::Denied),
        Ok(0) if request.operation == Operation::Query => Ok(PermissionStatus::Denied),
        Ok(0) => request_runtime_permission(&app, name).await,
        Ok(_) => Err(format!(
            "Declare {name} in the application's AndroidManifest.xml."
        )),
        Err(error) => Err(error),
    };
    let _ = request.reply.send(result);
}

pub(crate) async fn authenticate_device(
    mut request: device_authentication::Request,
    app: AndroidApp,
) {
    let result = until_canceled(
        request.reply.closed(),
        open(&app, Dialog::Authentication(&request.reason)),
    )
    .await;
    let Some(result) = result else { return };
    let result = result.and_then(|panel| match panel.result {
        NativeDialogResult::Button(StandardButtonKind::Ok) => {
            Ok(DeviceAuthentication::Authenticated)
        }
        NativeDialogResult::Button(StandardButtonKind::No) => Ok(DeviceAuthentication::Unavailable),
        NativeDialogResult::Canceled => Ok(DeviceAuthentication::Canceled),
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The Android activity returned an unexpected authentication result.".into()),
    });
    let _ = request.reply.send(result);
}

pub(super) fn runtime_permission_status(app: &AndroidApp, name: &str) -> Result<i32, String> {
    crate::android::directory::with_activity(app, |env, activity| {
        let name = env.new_string(name)?;
        env.call_method(
            activity,
            jni_str!("runtimePermissionStatus"),
            jni_sig!("(Ljava/lang/String;)I"),
            &[JValue::Object(name.as_ref())],
        )?
        .i()
    })
}

async fn request_runtime_permission(
    app: &AndroidApp,
    name: &str,
) -> Result<PermissionStatus, String> {
    match open(app, Dialog::Permission(name)).await?.result {
        NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(PermissionStatus::Granted),
        NativeDialogResult::Button(StandardButtonKind::No) => Ok(PermissionStatus::Denied),
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The Android permission request was interrupted.".into()),
    }
}

pub(crate) async fn save_to_photo_library(mut request: photo_library::Request, app: AndroidApp) {
    let save = async {
        let path = request
            .path
            .to_str()
            .ok_or("The media path is not valid UTF-8.")?;
        if AndroidApp::sdk_version() < 29 {
            let name = "android.permission.WRITE_EXTERNAL_STORAGE";
            let granted = match runtime_permission_status(&app, name)? {
                1 => PermissionStatus::Granted,
                0 => request_runtime_permission(&app, name).await?,
                _ => {
                    return Err(format!(
                        "Declare {name} in the application's AndroidManifest.xml."
                    ));
                }
            };
            if granted != PermissionStatus::Granted {
                return Err("Photo library access denied.".into());
            }
        }
        match open(&app, Dialog::SaveMedia(path, request.kind))
            .await?
            .result
        {
            NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(()),
            NativeDialogResult::Failed(error) => Err(error),
            _ => Err("Android did not finish saving the media file.".into()),
        }
    };
    if let Some(result) = until_canceled(request.reply.closed(), save).await {
        let _ = request.reply.send(result);
    }
}

struct ActivePanel(usize);

impl ActivePanel {
    fn begin(app: &AndroidApp) -> Result<Self, String> {
        let activity = app.activity_as_ptr() as usize;
        if !BUSY_ACTIVITIES
            .lock()
            .map_err(|error| error.to_string())?
            .insert(activity)
        {
            return Err("The Android activity cannot open another dialog.".into());
        }
        Ok(Self(activity))
    }
}

impl Drop for ActivePanel {
    fn drop(&mut self) {
        if let Ok(mut activities) = BUSY_ACTIVITIES.lock() {
            activities.remove(&self.0);
        }
    }
}

struct Panel {
    result: NativeDialogResult,
    active: ActivePanel,
}

pub(crate) enum AndroidDialogResult {
    Ready(NativeDialogResult),
    Imported(ImportedFiles),
}

pub(crate) enum SystemRequest {
    ShareText {
        text: String,
        reply: oneshot::Sender<Result<bool, String>>,
    },
    ShareFiles {
        paths: Vec<PathBuf>,
        reply: oneshot::Sender<Result<bool, String>>,
    },
    ExportFile {
        path: PathBuf,
        reply: oneshot::Sender<Result<bool, String>>,
    },
    ExportFiles {
        paths: Vec<PathBuf>,
        reply: oneshot::Sender<Result<bool, String>>,
    },
    SelectDirectory {
        reply: oneshot::Sender<Result<Option<crate::AndroidDirectory>, String>>,
        writable: bool,
    },
    OpenDocument {
        reply: oneshot::Sender<Result<Option<crate::MobileDocument>, String>>,
        extensions: Vec<String>,
        writable: bool,
    },
}

impl SystemRequest {
    pub(crate) async fn present(self, app: AndroidApp) {
        match self {
            Self::ShareText { text, reply } => {
                let result = open(&app, Dialog::ShareText(&text))
                    .await
                    .and_then(share_result);
                let _ = reply.send(result);
            }
            Self::ShareFiles { paths, reply } => {
                let result = handoff_files(app, paths, &reply, FileHandoff::Share).await;
                let _ = reply.send(result);
            }
            Self::ExportFile { path, reply } => {
                let _ = reply.send(export_file(app, &path).await);
            }
            Self::ExportFiles { paths, reply } => {
                let result = export_files(app, paths, &reply).await;
                let _ = reply.send(result);
            }
            Self::SelectDirectory { reply, writable } => {
                let result = select_directory(&app, writable).await.map(|entry| {
                    entry.map(|(uri, _active)| {
                        crate::AndroidDirectory::with_mode(app, uri, writable)
                    })
                });
                let _ = reply.send(result);
            }
            Self::OpenDocument {
                mut reply,
                extensions,
                writable,
            } => {
                let result = until_canceled(
                    reply.closed(),
                    open(
                        &app,
                        Dialog::Document(Picker::InPlace { writable }, "", &extensions),
                    ),
                )
                .await;
                let Some(result) = result else { return };
                let result = match result {
                    Ok(Panel {
                        result: NativeDialogResult::Files(uris),
                        active,
                        ..
                    }) => {
                        file_worker(active, move || {
                            let mut uris = uris.into_iter();
                            let uri = uris.next().ok_or("The picker returned no document.")?;
                            if uris.next().is_some() {
                                return Err("Choose a single document.".into());
                            }
                            crate::MobileDocument::selected(app, uri, writable).map(Some)
                        })
                        .await
                    }
                    Ok(Panel {
                        result: NativeDialogResult::Canceled,
                        ..
                    }) => Ok(None),
                    Ok(Panel {
                        result: NativeDialogResult::Failed(error),
                        ..
                    })
                    | Err(error) => Err(error),
                    _ => Err("The Android file picker returned an unexpected result.".into()),
                };
                let _ = reply.send(result);
            }
        }
    }
}

fn share_result(panel: Panel) -> Result<bool, String> {
    match panel.result {
        NativeDialogResult::Canceled => Ok(false),
        NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(true),
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The share sheet returned an unexpected result.".into()),
    }
}

enum FileHandoff {
    Share,
    Preview,
}

async fn handoff_files(
    app: AndroidApp,
    paths: Vec<PathBuf>,
    reply: &oneshot::Sender<Result<bool, String>>,
    handoff: FileHandoff,
) -> Result<bool, String> {
    if reply.is_closed() {
        return Ok(false);
    }
    let active = ActivePanel::begin(&app)?;
    let worker_app = app.clone();
    let (active, target) = document_worker(move || {
        let target = share::stage_files(&worker_app, &paths)?;
        Ok((active, target))
    })
    .await?;
    let result = if reply.is_closed() {
        Ok(false)
    } else {
        let dialog = match handoff {
            FileHandoff::Share => Dialog::ShareFiles(&target),
            FileHandoff::Preview => Dialog::PreviewFile(&target),
        };
        open_panel(&app, active, dialog)
            .await
            .and_then(share_result)
    };
    if !matches!(result, Ok(true)) {
        // A receiver can open the granted URIs after the chooser returns.
        // Keep successful shares in the provider cache until expiry.
        let _ = document_worker(move || share::discard_files(&app, &target)).await;
    }
    result
}

async fn select_directory(
    app: &AndroidApp,
    writable: bool,
) -> Result<Option<(String, ActivePanel)>, String> {
    let panel = open(
        app,
        Dialog::Document(Picker::Directory { writable }, "", &[]),
    )
    .await?;
    match panel.result {
        NativeDialogResult::Canceled => Ok(None),
        NativeDialogResult::Files(uris) => uris
            .into_iter()
            .next()
            .map(|uri| Some((uri, panel.active)))
            .ok_or_else(|| "The directory picker returned no directory.".into()),
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The directory picker returned an unexpected result.".into()),
    }
}

async fn export_files(
    app: AndroidApp,
    paths: Vec<PathBuf>,
    reply: &oneshot::Sender<Result<bool, String>>,
) -> Result<bool, String> {
    for path in &paths {
        export_source(path)?;
    }
    if reply.is_closed() {
        return Ok(false);
    }
    let Some((directory, active)) = select_directory(&app, true).await? else {
        return Ok(false);
    };
    if reply.is_closed() {
        return Ok(false);
    }
    file_worker(active, move || {
        documents::export_files(&app, paths, directory)
    })
    .await?;
    Ok(true)
}

fn export_source(path: &Path) -> Result<&str, String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("The export source must be an existing file with an absolute path.".into());
    }
    path.to_str()
        .ok_or_else(|| "The export source cannot be represented as UTF-8.".into())
}

async fn export_file(app: AndroidApp, path: &Path) -> Result<bool, String> {
    export_source(path)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The export source has no file name.")?;
    let cache = crate::android::directory::application_cache_dir(&app)?;
    let snapshot = ExportSnapshot::new(path, name, Some(cache)).await?;
    export_picked_file(app, snapshot, None).await
}

async fn export_picked_file(
    app: AndroidApp,
    snapshot: ExportSnapshot,
    request: Option<&NativeDialogPresentation>,
) -> Result<bool, String> {
    let name = snapshot
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The export source has no file name.")?;
    let panel = open(&app, Dialog::Document(Picker::Create, name, &[])).await?;
    match panel.result {
        NativeDialogResult::Canceled => Ok(false),
        NativeDialogResult::Files(uris) => {
            let destination = uris
                .into_iter()
                .next()
                .ok_or("The export returned no document.")?;
            let canceled = request.is_some_and(NativeDialogPresentation::is_abandoned);
            file_worker(panel.active, move || {
                if canceled {
                    documents::discard_export(&app, &destination);
                    return Ok(false);
                }
                documents::export_file(&app, export_source(snapshot.path())?, &destination)
                    .map(|()| true)
            })
            .await
        }
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The export returned an unexpected result.".into()),
    }
}

async fn file_worker<T: Send + 'static>(
    active: ActivePanel,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    document_worker(move || {
        let result = work();
        drop(active);
        result
    })
    .await
}

async fn document_worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-android-documents".into())
        .spawn(move || {
            let _ = send.send(work());
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|_| "The Android document worker stopped.")?
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let removed = PENDING
            .lock()
            .is_ok_and(|mut pending| pending.remove(&self.0).is_some());
        if removed && let Some(app) = self.1 {
            let _ = crate::android::directory::with_activity(app, |env, activity| {
                env.call_method(
                    activity,
                    jni_str!("cancelDeviceAuthentication"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(self.0)],
                )?;
                Ok(())
            });
        }
    }
}

pub(crate) async fn present(
    app: &AndroidApp,
    request: &NativeDialogPresentation,
) -> AndroidDialogResult {
    let result = match request.options.as_ref() {
        NativeDialogOptions::File(options) => match options.export_request() {
            Ok(Some((source, name))) => export_dialog_file(app, request, source, name)
                .await
                .map(AndroidDialogResult::Ready),
            Ok(None)
                if matches!(
                    options.mode,
                    FileDialogMode::SelectFolder | FileDialogMode::SelectFolders
                ) =>
            {
                import_folders(app, request, options.mode == FileDialogMode::SelectFolders).await
            }
            Ok(None) => show(app, request.options.as_ref()).await,
            Err(error) => Err(error.to_owned()),
        },
        options => show(app, options).await,
    };
    match result {
        Ok(result) => result,
        Err(error) => AndroidDialogResult::Ready(NativeDialogResult::Failed(error)),
    }
}

async fn export_dialog_file(
    app: &AndroidApp,
    request: &NativeDialogPresentation,
    source: &Path,
    name: &str,
) -> Result<NativeDialogResult, String> {
    let cache = crate::android::directory::application_cache_dir(app)?;
    let Some(snapshot) = until_canceled(
        request.wait_until_abandoned(),
        ExportSnapshot::new(source, name, Some(cache)),
    )
    .await
    else {
        return Ok(NativeDialogResult::Abandoned);
    };
    let snapshot = snapshot?;
    export_picked_file(app.clone(), snapshot, Some(request))
        .await
        .map(|saved| {
            if saved {
                NativeDialogResult::Exported
            } else {
                NativeDialogResult::Canceled
            }
        })
}

async fn import_folders(
    app: &AndroidApp,
    request: &NativeDialogPresentation,
    multiple: bool,
) -> Result<AndroidDialogResult, String> {
    let mut active = ActivePanel::begin(app)?;
    let mut chosen = Vec::new();
    loop {
        let panel = open_panel(
            app,
            active,
            Dialog::Document(Picker::Directory { writable: false }, "", &[]),
        )
        .await?;
        if request.is_abandoned() {
            return Ok(AndroidDialogResult::Ready(NativeDialogResult::Abandoned));
        }
        let NativeDialogResult::Files(uris) = panel.result else {
            return Ok(AndroidDialogResult::Ready(panel.result));
        };
        for uri in uris {
            if !chosen.contains(&uri) {
                chosen.push(uri);
            }
        }
        active = panel.active;
        if !multiple {
            break;
        }
        if chosen.len() > 32 {
            return Err("Choose at most 32 folders per import.".into());
        }
        let panel = open_panel(app, active, Dialog::FolderBatch(chosen.len() as i32)).await?;
        if request.is_abandoned() {
            return Ok(AndroidDialogResult::Ready(NativeDialogResult::Abandoned));
        }
        active = panel.active;
        match panel.result {
            NativeDialogResult::Button(StandardButtonKind::Yes) => break,
            NativeDialogResult::Button(StandardButtonKind::No) => {}
            NativeDialogResult::Button(StandardButtonKind::Cancel) => {
                return Ok(AndroidDialogResult::Ready(NativeDialogResult::Canceled));
            }
            result => return Ok(AndroidDialogResult::Ready(result)),
        }
    }
    let app = app.clone();
    let copy = file_worker(active, move || documents::import_folders(&app, &chosen));
    match until_canceled(request.wait_until_abandoned(), copy).await {
        Some(result) => result.map(AndroidDialogResult::Imported),
        None => Ok(AndroidDialogResult::Ready(NativeDialogResult::Abandoned)),
    }
}

async fn show(
    app: &AndroidApp,
    options: &NativeDialogOptions,
) -> Result<AndroidDialogResult, String> {
    let (panel, extensions) = match options {
        NativeDialogOptions::File(options) => {
            let multiple = match options.mode {
                FileDialogMode::OpenFile => false,
                FileDialogMode::OpenFiles => true,
                _ => return Err("Use the Android export API to save an existing file.".into()),
            };
            let mut extensions = options
                .filters()?
                .into_iter()
                .flat_map(|(_, extensions)| extensions)
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>();
            if extensions.iter().any(|extension| extension == "*") {
                extensions.clear();
            }
            (
                open(
                    app,
                    Dialog::Document(Picker::Open { multiple }, &options.title, &extensions),
                )
                .await?,
                extensions,
            )
        }
        NativeDialogOptions::Message(options) => {
            let text = [options.text.as_str(), options.informative_text.as_str()]
                .into_iter()
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            (
                open(app, Dialog::Message(options.buttons, &options.title, &text)).await?,
                Vec::new(),
            )
        }
    };
    match panel.result {
        NativeDialogResult::Files(uris) => {
            let app = app.clone();
            let files = file_worker(panel.active, move || {
                documents::import_files(&app, uris, &extensions)
            })
            .await?;
            Ok(AndroidDialogResult::Imported(files))
        }
        result => Ok(AndroidDialogResult::Ready(result)),
    }
}

async fn open(app: &AndroidApp, dialog: Dialog<'_>) -> Result<Panel, String> {
    let active = ActivePanel::begin(app)?;
    open_panel(app, active, dialog).await
}

async fn open_panel(
    app: &AndroidApp,
    active: ActivePanel,
    dialog: Dialog<'_>,
) -> Result<Panel, String> {
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = oneshot::channel();
    PENDING.lock().map_err(|error| error.to_string())?.insert(
        token,
        PendingReply {
            send,
            kind: dialog.kind(),
            share: None,
        },
    );
    let _pending = Pending(
        token,
        (dialog.kind() == DialogKind::Authentication).then_some(app),
    );
    crate::android::directory::with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: Both callbacks use the instance JNI ABI declared by XRackActivity.
        let methods = unsafe {
            [
                NativeMethod::from_raw_parts(
                    jni_str!("finishDialog"),
                    jni_str!("(JILjava/lang/String;)V"),
                    finish_dialog as *mut std::ffi::c_void,
                ),
                NativeMethod::from_raw_parts(
                    jni_str!("finishDocumentPicker"),
                    jni_str!("(JILandroid/content/Intent;)V"),
                    finish_document_picker as *mut std::ffi::c_void,
                ),
            ]
        };
        // SAFETY: XRackActivity declares both native methods with these descriptors.
        unsafe { env.register_native_methods(&class, &methods)? };
        match dialog {
            Dialog::Document(picker, title, extensions) => {
                let intent = picker.intent(env, title, extensions)?;
                env.call_method(
                    activity,
                    jni_str!("showDocumentPicker"),
                    jni_sig!("(JLandroid/content/Intent;)V"),
                    &[JValue::Long(token), JValue::Object(&intent)],
                )?;
            }
            Dialog::Media(limit, kind) => {
                let videos = matches!(kind, crate::media_selection::MediaKind::Videos);
                env.call_method(
                    activity,
                    jni_str!("showPhotoPicker"),
                    jni_sig!("(JIZ)V"),
                    &[
                        JValue::Long(token),
                        JValue::Int(limit),
                        JValue::Bool(videos),
                    ],
                )?;
            }
            Dialog::Message(_, title, text) => {
                // SAFETY: These callback ABIs match the methods declared by XRackActivity.
                unsafe { env.register_native_methods(&class, &message::native_methods())? };
                let title = env.new_string(title)?;
                let text = env.new_string(text)?;
                env.call_method(
                    activity,
                    jni_str!("showMessageDialog"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(title.as_ref()),
                        JValue::Object(text.as_ref()),
                    ],
                )?;
            }
            Dialog::FolderBatch(count) => {
                // SAFETY: These callback ABIs match the methods declared by XRackActivity.
                unsafe { env.register_native_methods(&class, &message::native_methods())? };
                env.call_method(
                    activity,
                    jni_str!("showFolderBatchDialog"),
                    jni_sig!("(JI)V"),
                    &[JValue::Long(token), JValue::Int(count)],
                )?;
            }
            Dialog::PrintPdf(path, title) => {
                let path = env.new_string(path)?;
                let title = env.new_string(title)?;
                env.call_method(
                    activity,
                    jni_str!("printXrackPdf"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(path.as_ref()),
                        JValue::Object(title.as_ref()),
                    ],
                )?;
            }
            Dialog::PreviewFile(target) => {
                env.call_method(
                    activity,
                    jni_str!("previewXrackFile"),
                    jni_sig!("(JLandroid/content/Intent;)V"),
                    &[JValue::Long(token), JValue::Object(target.as_ref())],
                )?;
            }
            Dialog::CalendarEvent(draft) => {
                let title = env.new_string(&draft.title)?;
                let location = env.new_string(&draft.location)?;
                let notes = env.new_string(&draft.notes)?;
                let (start, end, all_day) = draft.native_timing();
                env.call_method(
                    activity,
                    jni_str!("editXrackCalendarEvent"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;JJZ)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(title.as_ref()),
                        JValue::Object(location.as_ref()),
                        JValue::Object(notes.as_ref()),
                        JValue::Long(start),
                        JValue::Long(end),
                        JValue::Bool(all_day),
                    ],
                )?;
            }
            Dialog::ShareText(text) => {
                let target = share::text_intent(env, text)?;
                share::show(env, activity, &class, token, target.as_ref())?;
            }
            Dialog::ShareFiles(target) => {
                share::show(env, activity, &class, token, target.as_ref())?;
            }
            Dialog::Permission(name) => {
                let name = env.new_string(name)?;
                env.call_method(
                    activity,
                    jni_str!("showPermissionDialog"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(token), JValue::Object(name.as_ref())],
                )?;
            }
            Dialog::Authentication(reason) => {
                let reason = env.new_string(reason)?;
                env.call_method(
                    activity,
                    jni_str!("showDeviceAuthentication"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(token), JValue::Object(reason.as_ref())],
                )?;
            }
            Dialog::Camera(directory, limits) => {
                let directory = env.new_string(directory)?;
                let (seconds, bytes) =
                    limits.map_or((0, 0), |limits| (limits.seconds, limits.bytes));
                env.call_method(
                    activity,
                    jni_str!("showCamera"),
                    jni_sig!("(JLjava/lang/String;IJ)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(directory.as_ref()),
                        JValue::Int(seconds),
                        JValue::Long(bytes),
                    ],
                )?;
            }
            Dialog::SaveMedia(path, kind) => {
                let path = env.new_string(path)?;
                let video = matches!(kind, crate::media_selection::MediaKind::Videos);
                env.call_method(
                    activity,
                    jni_str!("saveMediaToLibrary"),
                    jni_sig!("(JLjava/lang/String;Z)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(path.as_ref()),
                        JValue::Bool(video),
                    ],
                )?;
            }
            Dialog::ExternalTarget(target) => {
                let notification_settings =
                    matches!(target, mobile_navigation::Target::NotificationSettings);
                let url = match target {
                    mobile_navigation::Target::Url(url) => Some(env.new_string(url)?),
                    mobile_navigation::Target::AppSettings
                    | mobile_navigation::Target::NotificationSettings => None,
                };
                let null = JObject::null();
                let url: &JObject<'_> = url.as_ref().map_or(&null, AsRef::as_ref);
                env.call_method(
                    activity,
                    jni_str!("launchExternalTarget"),
                    jni_sig!("(JLjava/lang/String;Z)V"),
                    &[
                        JValue::Long(token),
                        JValue::Object(url),
                        JValue::Bool(notification_settings),
                    ],
                )?;
            }
        }
        Ok(())
    })
    .map_err(|error| format!("The Android dialog bridge could not open the dialog: {error}"))?;
    let result = receive
        .await
        .map_err(|_| "The Android dialog was closed.")?;
    Ok(Panel { result, active })
}

extern "system" fn finish_dialog<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    result: i32,
    payload: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let pending = PENDING
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(&token));
        if let Some(pending) = pending {
            let value = match result {
                0 => NativeDialogResult::Canceled,
                2 => NativeDialogResult::Button(StandardButtonKind::Ok),
                3 if matches!(
                    pending.kind,
                    DialogKind::Permission | DialogKind::Authentication
                ) =>
                {
                    NativeDialogResult::Button(StandardButtonKind::No)
                }
                _ => NativeDialogResult::Failed(
                    payload
                        .try_to_string(env)
                        .unwrap_or_else(|error| error.to_string()),
                ),
            };
            let _ = pending.send.send(value);
        }
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

extern "system" fn finish_document_picker<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    result: i32,
    data: JObject<'local>,
) {
    const RESULT_OK: i32 = -1;
    env.with_env(|env| -> jni::errors::Result<()> {
        let pending = PENDING.lock().ok().and_then(|mut pending| {
            matches!(
                pending.get(&token)?.kind,
                DialogKind::Photos | DialogKind::Document(_)
            )
            .then(|| pending.remove(&token))
            .flatten()
        });
        if let Some(PendingReply { kind, send, .. }) = pending {
            let value = if result != RESULT_OK || data.is_null() {
                NativeDialogResult::Canceled
            } else {
                let accepts_clip_data = matches!(
                    kind,
                    DialogKind::Photos | DialogKind::Document(Picker::Open { .. })
                );
                let selection = (|| {
                    let required = match kind {
                        DialogKind::Document(
                            Picker::Directory { writable: true }
                            | Picker::InPlace { writable: true },
                        ) => 3,
                        DialogKind::Document(Picker::InPlace { writable: false }) => 1,
                        _ => 0,
                    };
                    if required != 0 {
                        let flags = env
                            .call_method(&data, jni_str!("getFlags"), jni_sig!("()I"), &[])?
                            .i()?;
                        if flags & required != required {
                            return Ok(NativeDialogResult::Failed(
                                if matches!(kind, DialogKind::Document(Picker::Directory { .. })) {
                                    "The picker did not grant write access to the selected folder."
                                } else {
                                    "The picker did not grant the requested document access."
                                }
                                .into(),
                            ));
                        }
                    }
                    let items = documents::selected_uris(env, &data, accepts_clip_data)?;
                    Ok::<_, jni::errors::Error>(if items.is_empty() {
                        NativeDialogResult::Canceled
                    } else {
                        NativeDialogResult::Files(items)
                    })
                })();
                match selection {
                    Ok(result) => result,
                    Err(error) => NativeDialogResult::Failed(error.to_string()),
                }
            };
            let _ = send.send(value);
        }
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
