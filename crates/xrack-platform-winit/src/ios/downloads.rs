use crate::downloads::{DownloadStatus, status_from_native};
use block2::{Block, RcBlock};
use objc2_foundation::{MainThreadMarker, NSError, NSString, NSURL};
use std::{cell::Cell, path::PathBuf, ptr};
use tokio::sync::oneshot;

type StatusReply = dyn Fn(i32, i64, i64, i64, *const NSString, *const NSError);
type RemoveReply = dyn Fn(i32, *const NSError);

unsafe extern "C" {
    fn xrack_ios_prepare_download_application();
    fn xrack_ios_download_enqueue(url: &NSURL, error: *mut *mut NSError) -> *const NSString;
    fn xrack_ios_download_status(id: &NSString, reply: &Block<StatusReply>);
    fn xrack_ios_download_remove(id: &NSString, reply: &Block<RemoveReply>);
}

pub(super) fn prepare_application() {
    // SAFETY: Called by the iOS host on the main thread before UIApplicationMain.
    unsafe { xrack_ios_prepare_download_application() }
}

pub(crate) fn enqueue(url: &str) -> Result<String, String> {
    check_ui_thread()?;
    // SAFETY: The URL is parsed by Foundation on the main thread.
    let url = unsafe { NSURL::URLWithString(&NSString::from_str(url)) }
        .ok_or("iOS could not parse the download URL.")?;
    let mut error = ptr::null_mut();
    // SAFETY: The synchronous call returns an autoreleased identifier or an
    // NSError. Copy the text before the enclosing autorelease pool can drain.
    unsafe {
        let identifier = xrack_ios_download_enqueue(&url, &mut error);
        if let Some(id) = identifier.as_ref() {
            return Ok(id.to_string());
        }
        Err(error
            .as_ref()
            .map(error_message)
            .unwrap_or_else(|| "iOS could not enqueue the download.".to_owned()))
    }
}

pub(crate) async fn status(id: &str) -> Result<Option<DownloadStatus>, String> {
    check_ui_thread()?;
    let (reply, result) = oneshot::channel();
    let reply = Cell::new(Some(reply));
    let completion = RcBlock::new(
        move |state, received, total, code, path: *const NSString, error: *const NSError| {
            if let Some(reply) = reply.take() {
                // SAFETY: The native block retains the borrowed objects for this call.
                let snapshot = unsafe {
                    match error.as_ref() {
                        Some(error) => Err(error_message(error)),
                        None => Ok(status_from_native(
                            state,
                            received,
                            total,
                            code,
                            path.as_ref().map(|path| PathBuf::from(path.to_string())),
                        )),
                    }
                };
                let _ = reply.send(snapshot);
            }
        },
    );
    // SAFETY: The native operation copies the block and calls it on the main thread.
    unsafe { xrack_ios_download_status(&NSString::from_str(id), &completion) };
    result
        .await
        .map_err(|_| "iOS did not return download status.")?
}

pub(crate) async fn remove(id: &str) -> Result<bool, String> {
    check_ui_thread()?;
    let (reply, result) = oneshot::channel();
    let reply = Cell::new(Some(reply));
    let completion = RcBlock::new(move |removed, error: *const NSError| {
        if let Some(reply) = reply.take() {
            // SAFETY: The native block retains the error for this call.
            let error = unsafe { error.as_ref() };
            let _ = reply.send(error.map_or(Ok(removed == 1), |error| Err(error_message(error))));
        }
    });
    // SAFETY: The native operation copies the block and calls it on the main thread.
    unsafe { xrack_ios_download_remove(&NSString::from_str(id), &completion) };
    result
        .await
        .map_err(|_| "iOS did not return a download removal result.")?
}

fn check_ui_thread() -> Result<(), String> {
    MainThreadMarker::new()
        .map(|_| ())
        .ok_or_else(|| "iOS downloads require the main thread.".into())
}

fn error_message(error: &NSError) -> String {
    error.localizedDescription().to_string()
}
