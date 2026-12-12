use super::{Dialog, document_worker, open, request_runtime_permission, runtime_permission_status};
use crate::{
    PermissionStatus,
    android::directory::application_cache_dir,
    photo_capture::{CapturedPhoto, Request},
    video_capture::{self, ANDROID_FILE_NAME, CapturedVideo, Limits},
};
use android_activity::AndroidApp;
use tempfile::TempDir;
use xrack_runtime::{NativeDialogResult, StandardButtonKind};

pub(crate) async fn capture_photo(request: Request, app: AndroidApp) {
    let result = match open_camera(&app, || request.reply.is_closed(), None).await {
        Ok(Some(directory)) => document_worker(move || CapturedPhoto::finish(directory))
            .await
            .map(Some),
        result => result.map(|_| None),
    };
    let _ = request.reply.send(result);
}

pub(crate) async fn record_video(request: video_capture::Request, app: AndroidApp) {
    let result = match open_camera(&app, || request.reply.is_closed(), Some(&request.limits)).await
    {
        Ok(Some(directory)) => {
            let max_bytes = request.limits.bytes as u64;
            document_worker(move || CapturedVideo::finish(directory, ANDROID_FILE_NAME, max_bytes))
                .await
                .map(Some)
        }
        result => result.map(|_| None),
    };
    let _ = request.reply.send(result);
}

async fn open_camera(
    app: &AndroidApp,
    is_closed: impl Fn() -> bool,
    limits: Option<&Limits>,
) -> Result<Option<TempDir>, String> {
    if is_closed() {
        return Ok(None);
    }
    let permission = "android.permission.CAMERA";
    // The delegated capture intent needs no CAMERA permission unless this app has declared it.
    if runtime_permission_status(app, permission)? == 0
        && request_runtime_permission(app, permission).await? != PermissionStatus::Granted
    {
        return Err("Camera access is unavailable. Check the application's permissions.".into());
    }
    if is_closed() {
        return Ok(None);
    }
    let worker_app = app.clone();
    let directory = document_worker(move || {
        tempfile::Builder::new()
            .prefix("xrack-camera-")
            .tempdir_in(application_cache_dir(&worker_app)?)
            .map_err(|error| format!("Cannot create a temporary camera directory: {error}"))
    })
    .await?;
    if is_closed() {
        return Ok(None);
    }
    let name = directory
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The camera output directory name is unavailable.")?;
    // Keep the directory until Android reports completion, even when the awaiting caller drops.
    let panel = open(app, Dialog::Camera(name, limits)).await?;
    match panel.result {
        NativeDialogResult::Canceled => Ok(None),
        NativeDialogResult::Button(StandardButtonKind::Ok) => Ok(Some(directory)),
        NativeDialogResult::Failed(error) => Err(error),
        _ => Err("The camera returned an unexpected result.".into()),
    }
}
