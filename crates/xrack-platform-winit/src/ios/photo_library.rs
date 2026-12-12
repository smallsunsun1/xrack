use super::{
    native_dialog::{ModalQueue, file_url},
    permissions::has_usage_description,
};
use crate::{media_selection::MediaKind, native_dialog::until_canceled, photo_library::Request};
use block2::RcBlock;
use objc2::{
    class, msg_send, msg_send_id,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{MainThreadMarker, NSError, NSURL};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::oneshot;

#[link(name = "Photos", kind = "framework")]
unsafe extern "C" {}

const ADD_ONLY: isize = 1;
const NOT_DETERMINED: isize = 0;
const AUTHORIZED: isize = 3;
const LIMITED: isize = 4;

pub(crate) async fn save(mut request: Request, queue: ModalQueue) {
    let save = add_media(&request.path, request.kind, queue);
    if let Some(result) = until_canceled(request.reply.closed(), save).await {
        let _ = request.reply.send(result);
    }
}

async fn add_media(path: &Path, kind: MediaKind, queue: ModalQueue) -> Result<(), String> {
    if MainThreadMarker::new().is_none() {
        return Err("Saving to Photos must run from the iOS UI thread.".into());
    }
    if !has_usage_description("NSPhotoLibraryAddUsageDescription") {
        return Err(
            "Add a nonempty NSPhotoLibraryAddUsageDescription to the application's Info.plist."
                .into(),
        );
    }
    let url = file_url(path)?;
    let _permit = queue.lock_owned().await;
    if !matches!(authorization().await?, AUTHORIZED | LIMITED) {
        return Err("Photo library access denied.".into());
    }
    publish_media(url, kind).await
}

async fn authorization() -> Result<isize, String> {
    // SAFETY: PHPhotoLibrary accepts PHAccessLevel as NSInteger.
    let status: isize =
        unsafe { msg_send![class!(PHPhotoLibrary), authorizationStatusForAccessLevel: ADD_ONLY] };
    if status != NOT_DETERMINED {
        return Ok(status);
    }
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |status: isize| {
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(status);
        }
    });
    // SAFETY: PhotoKit retains the block and passes PHAuthorizationStatus
    // as NSInteger. The callback can run off the UI thread.
    unsafe {
        let _: () = msg_send![
            class!(PHPhotoLibrary), requestAuthorizationForAccessLevel: ADD_ONLY,
            handler: &*completion
        ];
    }
    result
        .await
        .map_err(|_| "iOS did not return photo authorization.".into())
}

async fn publish_media(url: Retained<NSURL>, kind: MediaKind) -> Result<(), String> {
    // SAFETY: sharedPhotoLibrary returns a retained-for-use PhotoKit singleton.
    let library: Retained<AnyObject> =
        unsafe { msg_send_id![class!(PHPhotoLibrary), sharedPhotoLibrary] };
    let created = Arc::new(AtomicBool::new(false));
    let changed = created.clone();
    let change = RcBlock::new(move || {
        // SAFETY: PhotoKit runs this block in the library change transaction.
        // The block owns an immutable file URL throughout the transaction.
        let request: Option<Retained<AnyObject>> = unsafe {
            match kind {
                MediaKind::Photos => {
                    msg_send_id![class!(PHAssetChangeRequest), creationRequestForAssetFromImageAtFileURL: &*url]
                }
                MediaKind::Videos => {
                    msg_send_id![class!(PHAssetChangeRequest), creationRequestForAssetFromVideoAtFileURL: &*url]
                }
            }
        };
        changed.store(request.is_some(), Ordering::Release);
    });
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |success: Bool, error: *mut NSError| {
        let outcome = if success.as_bool() && created.load(Ordering::Acquire) {
            Ok(())
        } else if !error.is_null() {
            // SAFETY: PhotoKit owns the NSError until its completion block returns.
            Err(unsafe { &*error }.localizedDescription().to_string())
        } else {
            Err("Photos did not create the media asset.".into())
        };
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(outcome);
        }
    });
    // SAFETY: PhotoKit copies both blocks and runs them on its worker queues.
    // Both blocks capture only immutable or synchronized state.
    unsafe {
        let _: () = msg_send![&*library, performChanges: &*change, completionHandler: &*completion];
    }
    result
        .await
        .map_err(|_| "iOS did not finish saving the media file.")?
}
