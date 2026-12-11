use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::media_selection::{MediaKind, MediaSelection, PhotoSelection, Request};
use block2::RcBlock;
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_class, extern_protocol,
    msg_send, msg_send_id,
    mutability::{IsMainThreadOnly, MainThreadOnly},
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{MainThreadMarker, NSArray, NSError, NSItemProvider, NSProgress, NSURL};
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};
use objc2_uniform_type_identifiers::{UTType, UTTypeImage, UTTypeMovie};
use std::{
    cell::Cell,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::TempDir;
use tokio::sync::oneshot;
use winit::window::Window;

mod thumbnail;
pub use thumbnail::IosPhotoThumbnail;
pub(in crate::ios) use thumbnail::bounded_photo;

// PhotosUI's iOS picker is outside the generated bindings for objc2 0.5.
#[link(name = "PhotosUI", kind = "framework")]
unsafe extern "C" {}

extern_class!(
    struct PHPickerViewController;
    unsafe impl ClassType for PHPickerViewController {
        type Super = UIViewController;
        type Mutability = MainThreadOnly;
    }
);

extern_protocol!(
    unsafe trait PHPickerViewControllerDelegate: NSObjectProtocol + IsMainThreadOnly {
        #[method(picker:didFinishPicking:)]
        unsafe fn picker_did_finish_picking(
            &self,
            picker: &PHPickerViewController,
            results: &NSArray<NSObject>,
        );
    }

    unsafe impl ProtocolType for dyn PHPickerViewControllerDelegate {}
);

impl PhotoSelection {
    /// Decode a bounded, orientation-correct preview using iOS ImageIO.
    /// This operation performs file I/O and can run on a background thread.
    pub fn thumbnail(&self, index: usize, maximum_edge: u32) -> Result<IosPhotoThumbnail, String> {
        let path = self
            .paths()
            .get(index)
            .ok_or("The photo index is out of range.")?;
        thumbnail::load(path, maximum_edge)
    }
}

pub(crate) async fn select_media(mut request: Request, window: Arc<Window>, queue: ModalQueue) {
    let Ok(limit) = isize::try_from(request.limit) else {
        let _ = request.reply.send(Err(
            "The media selection limit exceeds the iOS integer range.".into(),
        ));
        return;
    };
    let Some(permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return;
    };
    let selection = select_providers(&window, limit, request.kind, &mut request.reply).await;
    drop(permit);
    let result = match selection {
        Ok(providers) if providers.len() > request.limit => {
            Some(Err(format!("Choose no more than {} files.", request.limit)))
        }
        Ok(providers) => {
            until_canceled(
                request.reply.closed(),
                import_media(providers, request.kind, request.max_total_bytes),
            )
            .await
        }
        Err(error) => Some(Err(error)),
    };
    if let Some(result) = result {
        let _ = request.reply.send(result);
    }
}

async fn select_providers(
    window: &Window,
    limit: isize,
    kind: MediaKind,
    reply: &mut oneshot::Sender<Result<Option<MediaSelection>, String>>,
) -> Result<Vec<Retained<NSItemProvider>>, String> {
    let (mtm, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let delegate = PhotoDelegate::new(mtm, send);
    // SAFETY: These are public PhotosUI selectors. Limit, representation and
    // selection mode are NSInteger values as declared in PHPicker.h.
    let picker: Retained<PHPickerViewController> = unsafe {
        let config: Retained<NSObject> = msg_send_id![class!(PHPickerConfiguration), new];
        let filter: Retained<NSObject> = match kind {
            MediaKind::Photos => msg_send_id![class!(PHPickerFilter), imagesFilter],
            MediaKind::Videos => msg_send_id![class!(PHPickerFilter), videosFilter],
        };
        let _: () = msg_send![&config, setFilter: &*filter];
        let _: () = msg_send![&config, setSelectionLimit: limit];
        // PHPickerConfigurationAssetRepresentationModeCurrent preserves the source format.
        let _: () = msg_send![&config, setPreferredAssetRepresentationMode: 1_isize];
        // PHPickerConfigurationSelectionOrdered preserves the user's pick order.
        if limit > 1 {
            let _: () = msg_send![&config, setSelection: 1_isize];
        }
        let picker: Retained<PHPickerViewController> =
            msg_send_id![mtm.alloc::<PHPickerViewController>(), initWithConfiguration: &*config];
        let protocol: &ProtocolObject<dyn PHPickerViewControllerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let _: () = msg_send![&picker, setDelegate: protocol];
        picker.setModalPresentationStyle(UIModalPresentationStyle::UIModalPresentationFullScreen);
        picker
    };
    let providers = present_panel(&host, &picker, until_canceled(reply.closed(), receive)).await;
    drop(delegate);
    match providers {
        Some(result) => result.map_err(|_| "The system did not return a media selection.".into()),
        None => Ok(Vec::new()),
    }
}

async fn import_media(
    providers: Vec<Retained<NSItemProvider>>,
    kind: MediaKind,
    max_total_bytes: Option<u64>,
) -> Result<Option<MediaSelection>, String> {
    if providers.is_empty() {
        return Ok(None);
    }
    let directory = Arc::new(
        tempfile::Builder::new()
            .prefix("xrack-media-")
            .tempdir()
            .map_err(|error| format!("Cannot create the media import directory: {error}"))?,
    );
    let mut paths = Vec::with_capacity(providers.len());
    let mut remaining = max_total_bytes.unwrap_or(u64::MAX);
    for (index, provider) in providers.iter().enumerate() {
        let (path, bytes) =
            load_media(provider, directory.clone(), kind, index + 1, remaining).await?;
        paths.push(path);
        remaining -= bytes;
    }
    Ok(Some(MediaSelection::new(directory, paths)))
}

declare_class!(
    struct PhotoDelegate;

    unsafe impl ClassType for PhotoDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackPhotoPickerDelegate";
    }

    impl DeclaredClass for PhotoDelegate {
        type Ivars = Cell<Option<oneshot::Sender<Vec<Retained<NSItemProvider>>>>>;
    }

    unsafe impl NSObjectProtocol for PhotoDelegate {}

    unsafe impl PHPickerViewControllerDelegate for PhotoDelegate {
        #[method(picker:didFinishPicking:)]
        unsafe fn picker_did_finish_picking(
            &self,
            _: &PHPickerViewController,
            results: &NSArray<NSObject>,
        ) {
            if let Some(send) = self.ivars().take() {
                let providers = results.iter_retained().map(|result| {
                    // SAFETY: PHPicker supplies PHPickerResult objects in this array.
                    unsafe { msg_send_id![&*result, itemProvider] }
                }).collect();
                let _ = send.send(providers);
            }
        }
    }
);

impl PhotoDelegate {
    fn new(
        mtm: MainThreadMarker,
        send: oneshot::Sender<Vec<Retained<NSItemProvider>>>,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(Cell::new(Some(send)));
        // SAFETY: NSObject initializes the delegate after its ivars have been set.
        unsafe { msg_send_id![super(delegate), init] }
    }
}

async fn load_media(
    provider: &NSItemProvider,
    directory: Arc<TempDir>,
    kind: MediaKind,
    number: usize,
    budget: u64,
) -> Result<(PathBuf, u64), String> {
    // SAFETY: The provider and declared representations are owned by the picker result.
    let (identifier, extension) = unsafe {
        let media_type = match kind {
            MediaKind::Photos => UTTypeImage,
            MediaKind::Videos => UTTypeMovie,
        };
        provider
            .registeredTypeIdentifiers()
            .iter_retained()
            .find_map(|identifier| {
                let ty = UTType::typeWithIdentifier(&identifier)?;
                ty.conformsToType(media_type)
                    .then(|| (identifier, ty.preferredFilenameExtension()))
            })
    }
    .ok_or("The selected asset has no requested media representation.")?;
    let extension = extension
        .as_deref()
        .map(ToString::to_string)
        .filter(|value| {
            !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });
    let name = match kind {
        MediaKind::Photos => "photo",
        MediaKind::Videos => "video",
    };
    let destination = directory.path().join(extension.map_or_else(
        || format!("{name}-{number}"),
        |ext| format!("{name}-{number}.{ext}"),
    ));
    let (send, receive) = oneshot::channel();
    let send = Mutex::new(Some(send));
    let callback = RcBlock::new(move |url: *mut NSURL, error: *mut NSError| {
        let _directory = &directory;
        if let Ok(mut send) = send.lock()
            && let Some(send) = send.take()
        {
            if send.is_closed() {
                return;
            }
            // SAFETY: The provider retains the URL and error until this callback returns.
            let result = unsafe {
                if let Some(error) = error.as_ref() {
                    Err(error.localizedDescription().to_string())
                } else {
                    url.as_ref()
                        .ok_or_else(|| "The media provider did not return a file.".into())
                        .and_then(|url| copy_media(url, &destination, budget))
                }
            };
            let _ = send.send(result.map(|bytes| (destination.clone(), bytes)));
        }
    });
    // SAFETY: The callback retains only thread-safe Rust values. The file is
    // copied before its provider-owned file URL expires.
    let progress = Progress(unsafe {
        provider.loadFileRepresentationForTypeIdentifier_completionHandler(&identifier, &callback)
    });
    let result = receive
        .await
        .map_err(|_| "The media provider closed without returning a file.")?;
    drop(progress);
    result
}

fn copy_media(url: &NSURL, target: &Path, budget: u64) -> Result<u64, String> {
    // SAFETY: The immutable URL is live for the provider callback.
    let source = unsafe {
        if !url.isFileURL()
            || url
                .host()
                .is_some_and(|host| !host.is_empty() && host.to_string() != "localhost")
        {
            return Err("The media provider did not return a local file.".into());
        }
        PathBuf::from(
            url.path()
                .ok_or("The selected media file has no path.")?
                .to_string(),
        )
    };
    if !source.is_absolute()
        || !fs::symlink_metadata(&source).is_ok_and(|metadata| metadata.is_file())
    {
        return Err("The selected media file is not readable.".into());
    }
    let input = fs::File::open(source).map_err(|error| error.to_string())?;
    let mut output = fs::File::create_new(target).map_err(|error| error.to_string())?;
    let bytes = io::copy(&mut input.take(budget.saturating_add(1)), &mut output)
        .map_err(|error| format!("Cannot copy the selected media: {error}"))?;
    if bytes > budget {
        return Err("The media selection exceeds the requested byte limit.".into());
    }
    Ok(bytes)
}

struct Progress(Retained<NSProgress>);

impl Drop for Progress {
    fn drop(&mut self) {
        // SAFETY: NSProgress supports cancellation from the caller's thread.
        unsafe {
            if !self.0.isFinished() {
                self.0.cancel();
            }
        }
    }
}
