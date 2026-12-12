use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::{
    PermissionStatus,
    ios::permissions,
    photo_capture::{CapturedPhoto, FILE_NAME, Request},
    video_capture::{self, CapturedVideo, Limits},
};
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_class, extern_protocol,
    msg_send, msg_send_id,
    mutability::{IsMainThreadOnly, MainThreadOnly},
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};
use std::{
    cell::Cell,
    fs,
    future::Future,
    io::{self, Read},
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::oneshot;
use winit::window::Window;

const CAMERA_SOURCE: isize = 1;
const CAPTURE_VIDEO: isize = 1;
const VIDEO_QUALITY_MEDIUM: isize = 1;
const MOVIE_TYPE: &str = "public.movie";

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    static UIImagePickerControllerOriginalImage: &'static NSString;
    static UIImagePickerControllerMediaURL: &'static NSString;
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
        unsafe fn did_capture(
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

enum Media {
    Photo(Retained<AnyObject>),
    Video(PathBuf),
}

type Selection = Result<Option<Media>, String>;

struct CaptureState {
    reply: Cell<Option<oneshot::Sender<Selection>>>,
    video: bool,
}

declare_class!(
    struct CameraDelegate;

    unsafe impl ClassType for CameraDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackCameraDelegate";
    }

    impl DeclaredClass for CameraDelegate {
        type Ivars = CaptureState;
    }

    unsafe impl NSObjectProtocol for CameraDelegate {}
    unsafe impl UINavigationControllerDelegate for CameraDelegate {}

    unsafe impl UIImagePickerControllerDelegate for CameraDelegate {
        #[method(imagePickerControllerDidCancel:)]
        fn did_cancel(&self, _: &UIImagePickerController) {
            self.send(Ok(None));
        }

        #[method(imagePickerController:didFinishPickingMediaWithInfo:)]
        fn did_capture(&self, _: &UIImagePickerController, info: &NSDictionary<NSString, AnyObject>) {
            if self.ivars().video {
                self.send(video_path(info).map(|path| Some(Media::Video(path))));
                return;
            }
            // SAFETY: UIKit supplies the image-picker info dictionary and its original-image key.
            let image = unsafe { info.objectForKey(UIImagePickerControllerOriginalImage) };
            self.send(image.map(|image| Some(Media::Photo(image))).ok_or_else(|| "The camera returned no image.".into()));
        }
    }
);

impl CameraDelegate {
    fn send(&self, selected: Selection) {
        if let Some(result) = self.ivars().reply.take() {
            let _ = result.send(selected);
        }
    }
}

pub(crate) async fn capture_photo(mut request: Request, window: Arc<Window>, queue: ModalQueue) {
    let result = capture(&window, queue, &mut request.reply, None, store_photo).await;
    let _ = request.reply.send(result);
}

pub(crate) async fn record_video(
    mut request: video_capture::Request,
    window: Arc<Window>,
    queue: ModalQueue,
) {
    let max_bytes = request.limits.bytes as u64;
    let result = capture(
        &window,
        queue,
        &mut request.reply,
        Some(&request.limits),
        |media| store_video(media, max_bytes),
    )
    .await;
    let _ = request.reply.send(result);
}

async fn capture<T, Storage: Future<Output = Result<T, String>>>(
    window: &Window,
    queue: ModalQueue,
    reply: &mut oneshot::Sender<Result<Option<T>, String>>,
    limits: Option<&Limits>,
    store: impl FnOnce(Media) -> Storage,
) -> Result<Option<T>, String> {
    if reply.is_closed() {
        return Ok(None);
    }
    let video = limits.is_some();
    check_camera_source(video)?;
    if video && !permissions::has_usage_description("NSMicrophoneUsageDescription") {
        return Err(
            "Add a nonempty NSMicrophoneUsageDescription to the application's Info.plist.".into(),
        );
    }
    if permissions::request_camera(reply.closed(), queue.clone()).await?
        != PermissionStatus::Granted
    {
        return Err("Camera access is unavailable. Check the application's permissions.".into());
    }
    if video
        && permissions::request_microphone(reply.closed(), queue.clone()).await?
            != PermissionStatus::Granted
    {
        return Err(
            "Microphone access is unavailable. Check the application's permissions.".into(),
        );
    }
    let Some(_permit) = until_canceled(reply.closed(), queue.lock_owned()).await else {
        return Ok(None);
    };
    check_camera_source(video)?;
    let (mtm, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let delegate = mtm.alloc::<CameraDelegate>().set_ivars(CaptureState {
        reply: Cell::new(Some(send)),
        video,
    });
    // SAFETY: The picker and delegate are created on the main thread, and the camera source is available.
    let (picker, delegate) = unsafe {
        let delegate: Retained<CameraDelegate> = msg_send_id![super(delegate), init];
        let picker: Retained<UIImagePickerController> =
            msg_send_id![mtm.alloc::<UIImagePickerController>(), init];
        let protocol: &ProtocolObject<dyn UIImagePickerControllerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let _: () = msg_send![&*picker, setDelegate: protocol];
        let _: () = msg_send![&*picker, setSourceType: CAMERA_SOURCE];
        if let Some(limits) = limits {
            let media_types = NSArray::from_vec(vec![NSString::from_str(MOVIE_TYPE)]);
            let _: () = msg_send![&*picker, setMediaTypes: &*media_types];
            let _: () = msg_send![&*picker, setCameraCaptureMode: CAPTURE_VIDEO];
            let _: () = msg_send![&*picker, setVideoMaximumDuration: f64::from(limits.seconds)];
            let _: () = msg_send![&*picker, setVideoQuality: VIDEO_QUALITY_MEDIUM];
        }
        picker.setModalPresentationStyle(UIModalPresentationStyle::UIModalPresentationFullScreen);
        (picker, delegate)
    };
    let result = present_panel(&host, &picker, async {
        let Some(selected) = until_canceled(reply.closed(), receive).await else {
            return Ok(None);
        };
        let Some(media) = selected.map_err(|_| "The system camera closed without a result.")??
        else {
            return Ok(None);
        };
        if reply.is_closed() {
            return Ok(None);
        }
        // The movie URL belongs to the picker. Transfer it before dismissal.
        store(media).await.map(Some)
    })
    .await;
    drop(delegate);
    result
}

fn video_path(info: &NSDictionary<NSString, AnyObject>) -> Result<PathBuf, String> {
    // SAFETY: UIKit declares the value for this key as an NSURL.
    let url = unsafe { info.objectForKey(UIImagePickerControllerMediaURL) }
        .ok_or("The camera returned no movie.")?;
    let is_url: Bool = unsafe { msg_send![&*url, isKindOfClass: NSURL::class()] };
    if !is_url.as_bool() {
        return Err("The camera returned an invalid movie URL.".into());
    }
    let is_file: Bool = unsafe { msg_send![&*url, isFileURL] };
    if !is_file.as_bool() {
        return Err("The camera returned a nonlocal movie.".into());
    }
    let path: Option<Retained<NSString>> = unsafe { msg_send_id![&*url, path] };
    path.map(|path| PathBuf::from(path.to_string()))
        .ok_or_else(|| "The camera returned no movie path.".into())
}

async fn store_photo(media: Media) -> Result<CapturedPhoto, String> {
    let Media::Photo(image) = media else {
        return Err("The camera returned a movie instead of a photo.".into());
    };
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
}

async fn store_video(media: Media, max_bytes: u64) -> Result<CapturedVideo, String> {
    let Media::Video(source) = media else {
        return Err("The camera returned a photo instead of a movie.".into());
    };
    let (send, receive) = oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-ios-camera".into())
        .spawn(move || {
            let stored = copy_video(source, max_bytes);
            let _ = send.send(stored);
        })
        .map_err(|error| format!("Cannot start the camera file worker: {error}"))?;
    receive
        .await
        .map_err(|_| "The camera file worker stopped before reporting a result.")?
}

fn copy_video(source: PathBuf, max_bytes: u64) -> Result<CapturedVideo, String> {
    let file_name = match source.extension().and_then(|suffix| suffix.to_str()) {
        Some("mp4") => "video.mp4",
        Some("m4v") => "video.m4v",
        _ => "video.mov",
    };
    let directory = tempfile::Builder::new()
        .prefix("xrack-camera-")
        .tempdir()
        .map_err(|error| format!("Cannot create a temporary camera directory: {error}"))?;
    let copied = fs::File::open(source)
        .and_then(|source| {
            if source.metadata()?.len() > max_bytes {
                return Ok(max_bytes + 1);
            }
            let mut target = fs::File::create(directory.path().join(file_name))?;
            io::copy(&mut source.take(max_bytes + 1), &mut target)
        })
        .map_err(|error| format!("Cannot store the recorded video: {error}"))?;
    if copied > max_bytes {
        return Err("The recorded video exceeds the requested byte limit.".into());
    }
    CapturedVideo::finish(directory, file_name, max_bytes)
}

fn check_camera_source(video: bool) -> Result<(), String> {
    // SAFETY: UIImagePickerController exposes this BOOL-returning class selector.
    let available: Bool = unsafe {
        msg_send![UIImagePickerController::class(), isSourceTypeAvailable: CAMERA_SOURCE]
    };
    if !available.as_bool() {
        return Err("The system camera is unavailable on this iOS device.".into());
    }
    if video {
        // SAFETY: UIKit returns the supported UTI strings for this camera source.
        let types: Option<Retained<NSArray<NSString>>> = unsafe {
            msg_send_id![UIImagePickerController::class(), availableMediaTypesForSourceType: CAMERA_SOURCE]
        };
        let movie = NSString::from_str(MOVIE_TYPE);
        if !types.is_some_and(|types| unsafe {
            let contains: Bool = msg_send![&*types, containsObject: &*movie];
            contains.as_bool()
        }) {
            return Err("The system camera does not support video recording.".into());
        }
    }
    Ok(())
}
