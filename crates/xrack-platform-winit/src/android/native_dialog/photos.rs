use super::{Dialog, document_worker, documents, open};
use crate::{
    media_selection::{MediaSelection, Request},
    native_dialog::until_canceled,
};
use android_activity::AndroidApp;
use std::collections::HashSet;
use xrack_runtime::NativeDialogResult;

pub(crate) async fn select_media(mut request: Request, app: AndroidApp) {
    let result = pick(&app, &mut request).await;
    let _ = request.reply.send(result);
}

async fn pick(app: &AndroidApp, request: &mut Request) -> Result<Option<MediaSelection>, String> {
    let limit = i32::try_from(request.limit)
        .map_err(|_| "The media selection limit exceeds the Android integer range.")?;
    let dialog = open(app, Dialog::Media(limit, request.kind));
    let Some(panel) = until_canceled(request.reply.closed(), dialog).await else {
        return Ok(None);
    };
    match panel?.result {
        NativeDialogResult::Canceled => Ok(None),
        NativeDialogResult::Failed(error) => Err(error),
        NativeDialogResult::Files(uris) => {
            if uris.iter().any(|uri| !uri.starts_with("content://")) {
                return Err("The media picker returned an invalid content URI.".into());
            }
            // A document-picker fallback can return more than the requested maximum.
            if uris.iter().collect::<HashSet<_>>().len() > request.limit {
                return Err(format!("Choose no more than {} files.", request.limit));
            }
            let app = app.clone();
            let byte_limit = request.max_total_bytes;
            until_canceled(
                request.reply.closed(),
                document_worker(move || {
                    documents::import_files_with_budget(&app, uris, &[], byte_limit)
                        .map(|files| Some(files.into_media_selection()))
                }),
            )
            .await
            .unwrap_or(Ok(None))
        }
        _ => Err("The Android media picker returned an unexpected result.".into()),
    }
}
