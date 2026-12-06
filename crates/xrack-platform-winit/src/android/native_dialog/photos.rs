use super::{Dialog, document_worker, documents, open};
use crate::photo_selection::{PhotoSelection, Request};
use android_activity::AndroidApp;
use std::collections::HashSet;
use tokio::sync::oneshot;
use xrack_runtime::NativeDialogResult;

pub(crate) async fn select_photos(request: Request, app: AndroidApp) {
    let result = pick(&app, request.limit, &request.reply).await;
    let _ = request.reply.send(result);
}

async fn pick(
    app: &AndroidApp,
    limit: usize,
    reply: &oneshot::Sender<Result<Option<PhotoSelection>, String>>,
) -> Result<Option<PhotoSelection>, String> {
    let picker_limit = i32::try_from(limit)
        .map_err(|_| "The photo selection limit exceeds the Android integer range.")?;
    if reply.is_closed() {
        return Ok(None);
    }
    let panel = open(app, Dialog::Photos(picker_limit)).await?;
    if reply.is_closed() {
        return Ok(None);
    }
    match panel.result {
        NativeDialogResult::Canceled => Ok(None),
        NativeDialogResult::Failed(error) => Err(error),
        NativeDialogResult::Files(uris) => {
            if uris.iter().any(|uri| !uri.starts_with("content://")) {
                return Err("The photo picker returned an invalid content URI.".into());
            }
            // The fallback document picker can return more items than the system Photo Picker allows.
            if uris.iter().collect::<HashSet<_>>().len() > limit {
                return Err(format!("Choose no more than {limit} photos."));
            }
            let app = app.clone();
            document_worker(move || {
                documents::import_files(&app, uris, &[])
                    .map(|files| Some(files.into_photo_selection()))
            })
            .await
        }
        _ => Err("The Android photo picker returned an unexpected result.".into()),
    }
}
