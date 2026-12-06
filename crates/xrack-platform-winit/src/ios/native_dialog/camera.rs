use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::{
    PermissionStatus,
    ios::permissions,
    photo_capture::{CapturedPhoto, FILE_NAME, Request},
};
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_class, extern_protocol,
    msg_send, msg_send_id,
    mutability::{IsMainThreadOnly, MainThreadOnly},
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSData, NSDictionary, NSString};
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};
use std::{cell::Cell, fs, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

const CAMERA_SOURCE: isize = 1;

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    static UIImagePickerControllerOriginalImage: &'static NSString;
    fn UIImageJPEGRepresentation(image: *const AnyObject, quality: f64) -> *mut NSData;
}

extern_class!(
    struct UINavigationController;
    unsafe impl ClassType for UINavigationController {
        type Super = UIViewController;
        type Mutability = MainThreadOnly;
    }
);

extern_class!(
    struct UIImagePickerController;
    unsafe impl ClassType for UIImagePickerController {
        type Super = UINavigationController;
        type Mutability = MainThreadOnly;
    }
);

extern_protocol!(
    unsafe trait UIImagePickerControllerDelegate: NSObjectProtocol + IsMainThreadOnly {
        #[method(imagePickerControllerDidCancel:)]
        unsafe fn did_cancel(&self, picker: &UIImagePickerController);

        #[method(imagePickerController:didFinishPickingMediaWithInfo:)]
        unsafe fn did_take_photo(
            &self,
            picker: &UIImagePickerController,
            info: &NSDictionary<NSString, AnyObject>,
        );
    }

    unsafe impl ProtocolType for dyn UIImagePickerControllerDelegate {}
);

extern_protocol!(
    unsafe trait UINavigationControllerDelegate: NSObjectProtocol + IsMainThreadOnly {}
    unsafe impl ProtocolType for dyn UINavigationControllerDelegate {}
);

type Selection = Result<Option<Retained<AnyObject>>, String>;

declare_class!(
    struct CameraDelegate;

    unsafe impl ClassType for CameraDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackCameraDelegate";
    }

    impl DeclaredClass for CameraDelegate {
        type Ivars = Cell<Option<oneshot::Sender<Selection>>>;
    }

    unsafe impl NSObjectProtocol for CameraDelegate {}
    unsafe impl UINavigationControllerDelegate for CameraDelegate {}

    unsafe impl UIImagePickerControllerDelegate for CameraDelegate {
        #[method(imagePickerControllerDidCancel:)]
        fn did_cancel(&self, _: &UIImagePickerController) {
            self.send(Ok(None));
        }

        #[method(imagePickerController:didFinishPickingMediaWithInfo:)]
        fn did_take_photo(&self, _: &UIImagePickerController, info: &NSDictionary<NSString, AnyObject>) {
            // SAFETY: UIKit supplies the image-picker info dictionary and its original-image key.
            let image = unsafe { info.objectForKey(UIImagePickerControllerOriginalImage) };
            self.send(image.map(Some).ok_or_else(|| "The camera returned no image.".into()));
        }
    }
);

impl CameraDelegate {
    fn send(&self, selected: Selection) {
        if let Some(result) = self.ivars().take() {
            let _ = result.send(selected);
        }
    }
}

pub(crate) async fn capture_photo(mut request: Request, window: Arc<Window>, queue: ModalQueue) {
    let result = take_photo(&window, queue, &mut request).await;
    let _ = request.reply.send(result);
}

async fn take_photo(
    window: &Window,
    queue: ModalQueue,
    request: &mut Request,
) -> Result<Option<CapturedPhoto>, String> {
    if request.reply.is_closed() {
        return Ok(None);
    }
    check_camera_source()?;
    if permissions::request_camera(request.reply.closed(), queue.clone()).await?
        != PermissionStatus::Granted
    {
        return Err("Camera access is unavailable. Check the application's permissions.".into());
    }
    let Some(permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(None);
    };
    check_camera_source()?;
    let (mtm, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let delegate = mtm
        .alloc::<CameraDelegate>()
        .set_ivars(Cell::new(Some(send)));
    // SAFETY: The picker and delegate are created on the main thread, and the camera source is available.
    let (picker, delegate) = unsafe {
        let delegate: Retained<CameraDelegate> = msg_send_id![super(delegate), init];
        let picker: Retained<UIImagePickerController> =
            msg_send_id![mtm.alloc::<UIImagePickerController>(), init];
        let protocol: &ProtocolObject<dyn UIImagePickerControllerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let _: () = msg_send![&*picker, setDelegate: protocol];
        let _: () = msg_send![&*picker, setSourceType: CAMERA_SOURCE];
        picker.setModalPresentationStyle(UIModalPresentationStyle::UIModalPresentationFullScreen);
        (picker, delegate)
    };
    let selected = present_panel(
        &host,
        &picker,
        until_canceled(request.reply.closed(), receive),
    )
    .await;
    drop(delegate);
    drop(permit);
    let Some(selected) = selected else {
        return Ok(None);
    };
    let Some(image) = selected.map_err(|_| "The system camera closed without a result.")?? else {
        return Ok(None);
    };
    if request.reply.is_closed() {
        return Ok(None);
    }
    // SAFETY: UIKit owns the image type. Encoding returns autoreleased NSData, which we retain.
    let data = unsafe {
        let is_image: Bool = msg_send![&*image, isKindOfClass: class!(UIImage)];
        if !is_image.as_bool() {
            return Err("The camera returned an unexpected image type.".into());
        }
        Retained::retain(UIImageJPEGRepresentation(&*image, 0.95))
    }
    .ok_or("Cannot encode the captured photo as JPEG.")?;
    let bytes = data.bytes().to_vec();
    let (send, receive) = oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-ios-camera".into())
        .spawn(move || {
            let stored = tempfile::Builder::new()
                .prefix("xrack-camera-")
                .tempdir()
                .and_then(|directory| {
                    fs::write(directory.path().join(FILE_NAME), bytes)?;
                    Ok(directory)
                })
                .map_err(|error| format!("Cannot store the captured photo: {error}"))
                .and_then(CapturedPhoto::finish);
            let _ = send.send(stored);
        })
        .map_err(|error| format!("Cannot start the camera file worker: {error}"))?;
    receive
        .await
        .map_err(|_| "The camera file worker stopped before reporting a result.")?
        .map(Some)
}

fn check_camera_source() -> Result<(), String> {
    // SAFETY: UIImagePickerController exposes this BOOL-returning class selector.
    let available: Bool = unsafe {
        msg_send![UIImagePickerController::class(), isSourceTypeAvailable: CAMERA_SOURCE]
    };
    if !available.as_bool() {
        return Err("The system camera is unavailable on this iOS device.".into());
    }
    Ok(())
}
