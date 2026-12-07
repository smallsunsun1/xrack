mod camera;
mod documents;
mod intent;
mod message;
mod photos;
mod share;

use crate::{
    DeviceAuthentication, MobilePermission, PermissionStatus, device_authentication,
    mobile_navigation,
    native_dialog::until_canceled,
    permission::{Operation, Request},
};
use android_activity::AndroidApp;
pub(crate) use camera::capture_photo;
pub(crate) use documents::ImportedFiles;
use documents::Picker;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
};
pub(crate) use photos::select_photos;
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
    FileDialogMode, MessageButtons, NativeDialogOptions, NativeDialogResult, StandardButtonKind,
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
    ExternalTarget,
}

enum Dialog<'a> {
    Document(Picker, &'a str, &'a [String]),
    Photos(i32),
    Message(MessageButtons, &'a str, &'a str),
    ShareText(&'a str),
    ShareFiles(&'a share::FileIntent),
    Permission(&'a str),
    Authentication(&'a str),
    Camera(&'a str),
    ExternalTarget(&'a mobile_navigation::Target),
}

impl Dialog<'_> {
    fn kind(&self) -> DialogKind {
        match self {
            Self::Document(picker, ..) => DialogKind::Document(*picker),
            Self::Photos(_) => DialogKind::Photos,
            Self::Message(buttons, ..) => DialogKind::Message(*buttons),
            Self::ShareText(_) | Self::ShareFiles(_) => DialogKind::Share,
            Self::Permission(_) => DialogKind::Permission,
            Self::Authentication(_) => DialogKind::Authentication,
            Self::Camera(_) => DialogKind::Camera,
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

fn runtime_permission_status(app: &AndroidApp, name: &str) -> Result<i32, String> {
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
                let result = share_files(app, paths, &reply).await;
                let _ = reply.send(result);
            }
            Self::ExportFile { path, reply } => {
                let _ = reply.send(export_file(app, &path).await);
            }
            Self::ExportFiles { paths, reply } => {
                let result = export_files(app, paths, &reply).await;
                let _ = reply.send(result);
            }
            Self::SelectDirectory { reply } => {
                let result = select_directory(&app, false).await.map(|entry| {
                    entry.map(|(uri, _active)| crate::AndroidDirectory::new(app, uri))
                });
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

async fn share_files(
    app: AndroidApp,
    paths: Vec<PathBuf>,
    reply: &oneshot::Sender<Result<bool, String>>,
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
        open_panel(&app, active, Dialog::ShareFiles(&target))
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
    let source = export_source(path)?;
    let name = path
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
            let source = source.to_owned();
            file_worker(panel.active, move || {
                documents::export_file(&app, &source, &destination)
            })
            .await?;
            Ok(true)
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
    options: &NativeDialogOptions,
) -> AndroidDialogResult {
    match show(app, options).await {
        Ok(result) => result,
        Err(error) => AndroidDialogResult::Ready(NativeDialogResult::Failed(error)),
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
                _ => return Err("The Android file picker currently supports opening files.".into()),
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
            Dialog::Photos(limit) => {
                env.call_method(
                    activity,
                    jni_str!("showPhotoPicker"),
                    jni_sig!("(JI)V"),
                    &[JValue::Long(token), JValue::Int(limit)],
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
            Dialog::Camera(directory) => {
                let directory = env.new_string(directory)?;
                env.call_method(
                    activity,
                    jni_str!("showCamera"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(token), JValue::Object(directory.as_ref())],
                )?;
            }
            Dialog::ExternalTarget(target) => {
                let url = match target {
                    mobile_navigation::Target::Url(url) => Some(env.new_string(url)?),
                    mobile_navigation::Target::AppSettings => None,
                };
                let null = JObject::null();
                let url: &JObject<'_> = url.as_ref().map_or(&null, AsRef::as_ref);
                env.call_method(
                    activity,
                    jni_str!("launchExternalTarget"),
                    jni_sig!("(JLjava/lang/String;)V"),
                    &[JValue::Long(token), JValue::Object(url)],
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
            let accepts_clip_data = match pending.get(&token)?.kind {
                DialogKind::Photos | DialogKind::Document(Picker::Open { .. }) => true,
                DialogKind::Document(_) => false,
                _ => return None,
            };
            pending
                .remove(&token)
                .map(|reply| (accepts_clip_data, reply.send))
        });
        if let Some((accepts_clip_data, send)) = pending {
            let value = if result != RESULT_OK || data.is_null() {
                NativeDialogResult::Canceled
            } else {
                match documents::selected_uris(env, &data, accepts_clip_data) {
                    Ok(uris) if uris.is_empty() => NativeDialogResult::Canceled,
                    Ok(uris) => NativeDialogResult::Files(uris),
                    Err(error) => NativeDialogResult::Failed(error.to_string()),
                }
            };
            let _ = send.send(value);
        }
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
