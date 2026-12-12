use crate::native_dialog::until_canceled;
use crate::permission::{Operation, Request};
use crate::{MobilePermission, PermissionStatus, ios::native_dialog::ModalQueue};
use block2::RcBlock;
use objc2::{class, msg_send, runtime::Bool};
use objc2_foundation::{NSBundle, NSString};
use std::{future::Future, sync::Mutex};
use tokio::sync::oneshot;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeVideo: &'static NSString;
    static AVMediaTypeAudio: &'static NSString;
}

pub(crate) async fn present(mut request: Request, queue: ModalQueue) {
    let result = perform(&mut request, queue).await;
    let _ = request.reply.send(result);
}

async fn perform(request: &mut Request, queue: ModalQueue) -> Result<PermissionStatus, String> {
    // SAFETY: These immutable media type strings are supplied by AVFoundation.
    let (media, key) = unsafe {
        match request.permission {
            MobilePermission::Camera => (AVMediaTypeVideo, "NSCameraUsageDescription"),
            MobilePermission::Location => return super::location::permission(request, queue).await,
            MobilePermission::Microphone => (AVMediaTypeAudio, "NSMicrophoneUsageDescription"),
            MobilePermission::Notifications => {
                return super::notifications::permission(request, queue).await;
            }
        }
    };
    media_permission(media, key, request.operation, request.reply.closed(), queue).await
}

pub(crate) async fn request_camera(
    canceled: impl Future<Output = ()>,
    queue: ModalQueue,
) -> Result<PermissionStatus, String> {
    // SAFETY: AVFoundation supplies this immutable media type string.
    let media = unsafe { AVMediaTypeVideo };
    media_permission(
        media,
        "NSCameraUsageDescription",
        Operation::Request,
        canceled,
        queue,
    )
    .await
}

pub(crate) async fn request_microphone(
    canceled: impl Future<Output = ()>,
    queue: ModalQueue,
) -> Result<PermissionStatus, String> {
    // SAFETY: AVFoundation supplies this immutable media type string.
    let media = unsafe { AVMediaTypeAudio };
    media_permission(
        media,
        "NSMicrophoneUsageDescription",
        Operation::Request,
        canceled,
        queue,
    )
    .await
}

async fn media_permission(
    media: &NSString,
    key: &str,
    operation: Operation,
    canceled: impl Future<Output = ()>,
    queue: ModalQueue,
) -> Result<PermissionStatus, String> {
    if !has_usage_description(key) {
        return Err(format!(
            "Add a nonempty {key} to the application's Info.plist."
        ));
    }
    let status = authorization_status(media)?;
    if operation == Operation::Query || status != PermissionStatus::Undetermined {
        return Ok(status);
    }

    let Some(_permit) = until_canceled(canceled, queue.lock_owned()).await else {
        return Err("The permission request was canceled.".into());
    };
    let status = authorization_status(media)?;
    if status != PermissionStatus::Undetermined {
        return Ok(status);
    }
    let (reply, result) = oneshot::channel();
    // AVFoundation can finish on a background dispatch queue.
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |_: Bool| {
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(());
        }
    });
    // SAFETY: AVFoundation retains the block for the request. The block only sends a thread-safe signal.
    unsafe {
        let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: media, completionHandler: &*completion];
    }
    // An in-flight system prompt owns the modal permit even if the caller stops waiting.
    result
        .await
        .map_err(|_| "The iOS permission request did not return a result.")?;
    authorization_status(media)
}

pub(super) fn has_usage_description(key: &str) -> bool {
    let key = NSString::from_str(key);
    // SAFETY: The key is an immutable NSString, and only NSString values receive `length`.
    unsafe {
        let Some(value) = NSBundle::mainBundle().objectForInfoDictionaryKey(&key) else {
            return false;
        };
        let is_string: Bool = msg_send![&*value, isKindOfClass: class!(NSString)];
        if !is_string.as_bool() {
            return false;
        }
        let length: usize = msg_send![&*value, length];
        length != 0
    }
}

fn authorization_status(media: &NSString) -> Result<PermissionStatus, String> {
    // SAFETY: AVCaptureDevice declares this class method with an NSInteger return value.
    let status: isize =
        unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: media] };
    match status {
        0 => Ok(PermissionStatus::Undetermined),
        1 => Ok(PermissionStatus::Restricted),
        2 => Ok(PermissionStatus::Denied),
        3 => Ok(PermissionStatus::Granted),
        _ => Err(format!(
            "Unexpected iOS media authorization status {status}."
        )),
    }
}
