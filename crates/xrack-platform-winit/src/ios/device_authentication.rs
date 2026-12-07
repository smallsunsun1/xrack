use crate::{
    DeviceAuthentication,
    device_authentication::Request,
    ios::{native_dialog::ModalQueue, permissions::has_usage_description},
    native_dialog::until_canceled,
};
use block2::RcBlock;
use objc2::{
    class, msg_send, msg_send_id,
    rc::Retained,
    runtime::{Bool, NSObject},
};
use objc2_foundation::{NSError, NSString};
use std::{future::Future, sync::Mutex};
use tokio::sync::oneshot;

#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

// LAPolicyDeviceOwnerAuthentication in LocalAuthentication/LAPublicDefines.h.
const DEVICE_OWNER: isize = 2;

pub(crate) async fn present(mut request: Request, queue: ModalQueue) {
    let result = authenticate(&request.reason, request.reply.closed(), queue).await;
    let _ = request.reply.send(result);
}

async fn authenticate(
    reason: &str,
    canceled: impl Future<Output = ()>,
    queue: ModalQueue,
) -> Result<DeviceAuthentication, String> {
    use DeviceAuthentication::{Authenticated, Canceled};

    let mut canceled = std::pin::pin!(canceled);
    let Some(_permit) = until_canceled(canceled.as_mut(), queue.lock_owned()).await else {
        return Ok(Canceled);
    };
    // SAFETY: LAContext supports NSObject initialization and returns a retained object.
    let context: Retained<NSObject> = unsafe { msg_send_id![class!(LAContext), new] };
    let mut error: Option<Retained<NSError>> = None;
    // SAFETY: This is LAContext's synchronous policy check with an NSError out parameter.
    let available: Bool =
        unsafe { msg_send![&*context, canEvaluatePolicy: DEVICE_OWNER, error: &mut error] };
    if !available.as_bool() {
        return failure(error.as_deref());
    }
    // SAFETY: LABiometryType is an NSInteger. LABiometryTypeFaceID has value 2.
    let biometry: isize = unsafe { msg_send![&*context, biometryType] };
    if biometry == 2 && !has_usage_description("NSFaceIDUsageDescription") {
        return Err(
            "Add a nonempty NSFaceIDUsageDescription to the application's Info.plist.".into(),
        );
    }

    let reason = NSString::from_str(reason);
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |success: Bool, error: *mut NSError| {
        let result = if success.as_bool() {
            Ok(Authenticated)
        } else {
            // SAFETY: LocalAuthentication supplies a nullable NSError valid during the callback.
            failure(unsafe { error.as_ref() })
        };
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(result);
        }
    });
    let context = AuthenticationContext(context);
    // SAFETY: LocalAuthentication copies the block. It sends only owned values to the UI thread.
    unsafe {
        let _: () = msg_send![&*context.0, evaluatePolicy: DEVICE_OWNER, localizedReason: &*reason, reply: &*completion];
    }
    match until_canceled(canceled, result).await {
        Some(result) => {
            result.map_err(|_| "The iOS authentication request did not return a result.")?
        }
        None => Ok(Canceled),
    }
}

struct AuthenticationContext(Retained<NSObject>);

impl Drop for AuthenticationContext {
    fn drop(&mut self) {
        // SAFETY: The live LAContext may be invalidated after completion or cancellation.
        unsafe {
            let _: () = msg_send![&*self.0, invalidate];
        }
    }
}

fn failure(error: Option<&NSError>) -> Result<DeviceAuthentication, String> {
    let error = error.ok_or("iOS could not verify the device owner.")?;
    if error.domain().to_string() == "com.apple.LocalAuthentication" {
        // Values are defined by LAError in LocalAuthentication/LAPublicDefines.h.
        match error.code() {
            -9 | -4..=-2 => return Ok(DeviceAuthentication::Canceled),
            -7..=-5 => return Ok(DeviceAuthentication::Unavailable),
            _ => {}
        }
    }
    Err(error.localizedDescription().to_string())
}
