use crate::{
    OpenedDocuments, Window,
    file_drag::{FileDragStatus, Source},
};
use block2::RcBlock;
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id,
    mutability::MainThreadOnly,
    rc::{Retained, autoreleasepool},
    runtime::{Bool, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{
    CGPoint, CGRect, CGSize, MainThreadMarker, NSArray, NSError, NSItemProvider,
    NSItemProviderFileOptions, NSItemProviderRepresentationVisibility, NSObject, NSString, NSURL,
};
use objc2_ui_kit::{
    NSItemProviderUIKitAdditions, NSObjectUIAccessibility, UIDragInteraction,
    UIDragInteractionDelegate, UIDragItem, UIDragSession, UIInteraction,
    UIPreferredPresentationStyle, UIView,
};
use objc2_uniform_type_identifiers::{UTType, UTTypeData};
use std::{
    ffi::c_void,
    path::PathBuf,
    ptr::{self, NonNull},
};
use xrack_layout::Rect;

pub(crate) async fn prepare(paths: Vec<PathBuf>, limit: u64) -> Result<OpenedDocuments, String> {
    let (reply, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-file-drag".into())
        .spawn(move || {
            let copied = autoreleasepool(|_| {
                let urls = paths
                    .iter()
                    .map(|path| {
                        let path = path.to_str().ok_or("A drag path is not UTF-8.")?;
                        // SAFETY: Foundation creates an immutable file URL on this worker.
                        Ok::<_, String>(unsafe {
                            NSURL::fileURLWithPath(&NSString::from_str(path))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                super::document_open::copy(urls, limit)
            });
            let _ = reply.send(copied);
        })
        .map_err(|error| format!("Cannot start the file drag worker: {error}"))?;
    result
        .await
        .map_err(|_| "The file drag worker stopped.".to_owned())?
}

type DragSession = ProtocolObject<dyn UIDragSession>;

declare_class!(
    struct FileDragDelegate;

    unsafe impl ClassType for FileDragDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackIOSFileDragDelegate";
    }

    impl DeclaredClass for FileDragDelegate {
        type Ivars = OpenedDocuments;
    }

    unsafe impl NSObjectProtocol for FileDragDelegate {}

    unsafe impl UIDragInteractionDelegate for FileDragDelegate {
        #[method_id(dragInteraction:itemsForBeginningSession:)]
        fn drag_items(&self, _: &UIDragInteraction, _: &DragSession) -> Retained<NSArray<UIDragItem>> {
            NSArray::from_vec(self.ivars().paths().iter().enumerate()
                .filter_map(|(index, path)| {
                    let name = path.file_name()?.to_str()?;
                    Some(file_item(self.ivars().clone(), index, name))
                })
                .collect())
        }

        #[method(dragInteraction:sessionAllowsMoveOperation:)]
        fn permits_move(&self, _: &UIDragInteraction, _: &DragSession) -> bool { false }
    }
);

fn file_item(documents: OpenedDocuments, index: usize, name: &str) -> Retained<UIDragItem> {
    let path = &documents.paths()[index];
    let extension = path.extension().and_then(|value| value.to_str());
    // SAFETY: UIKit calls the drag delegate on the main thread. The provider
    // copies its handler and keeps the snapshot alive while loading the file.
    unsafe {
        let mtm = MainThreadMarker::new_unchecked();
        let provider = NSItemProvider::new();
        provider.setSuggestedName(Some(&NSString::from_str(name)));
        provider.setPreferredPresentationStyle(UIPreferredPresentationStyle::Attachment);
        let kind =
            extension.and_then(|ext| UTType::typeWithFilenameExtension(&NSString::from_str(ext)));
        let identifier = kind.as_deref().unwrap_or(UTTypeData).identifier();
        let load = RcBlock::new(
            move |completion: NonNull<block2::Block<dyn Fn(*mut NSURL, Bool, *mut NSError)>>| {
                autoreleasepool(|_| {
                    let path = documents.paths()[index].to_string_lossy();
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
                    completion.as_ref().call((
                        Retained::as_ptr(&url).cast_mut(),
                        Bool::NO,
                        ptr::null_mut(),
                    ));
                });
                ptr::null_mut()
            },
        );
        provider.registerFileRepresentationForTypeIdentifier_fileOptions_visibility_loadHandler(
            &identifier,
            NSItemProviderFileOptions::empty(),
            NSItemProviderRepresentationVisibility::All,
            &load,
        );
        let item = UIDragItem::initWithItemProvider(mtm.alloc(), &provider);
        let title = name.to_owned();
        let preview = RcBlock::new(move || super::file_drop::text_preview(&title));
        item.setPreviewProvider(Some(&preview));
        item
    }
}

/// A transparent native gesture surface backed by a private file batch.
pub struct NativeFileDrag {
    view: Retained<UIView>,
    interaction: Retained<UIDragInteraction>,
    _delegate: Retained<FileDragDelegate>,
    bounds: Option<Rect>,
}

impl NativeFileDrag {
    pub(crate) fn new(window: &Window, source: &Source) -> Result<Self, String> {
        let view = super::view(window).ok_or("The window has no UIKit view.")?;
        let native = Self::attach(view, source.documents.clone())?;
        source.port.update(FileDragStatus::Ready);
        Ok(native)
    }

    /// # Safety
    /// `host` must be a live UIView on the main thread.
    #[doc(hidden)]
    pub unsafe fn embedded(
        host: NonNull<c_void>,
        documents: OpenedDocuments,
    ) -> Result<Self, String> {
        // SAFETY: The SDK supplies its live UIView for the duration of this call.
        Self::attach(unsafe { host.cast::<UIView>().as_ref() }, documents)
    }

    fn attach(host: &UIView, documents: OpenedDocuments) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("File drags require the UIKit main thread.")?;
        let delegate = mtm.alloc::<FileDragDelegate>().set_ivars(documents);
        // SAFETY: The view and interaction belong to the UIKit main thread.
        unsafe {
            let delegate: Retained<FileDragDelegate> = msg_send_id![super(delegate), init];
            let view = UIView::initWithFrame(mtm.alloc(), CGRect::ZERO);
            view.setHidden(true);
            // The XRack scene supplies the accessible label for this region.
            view.setIsAccessibilityElement(false);
            let interaction = UIDragInteraction::initWithDelegate(
                mtm.alloc(),
                ProtocolObject::from_ref(&*delegate),
            );
            interaction.setEnabled(true);
            view.addInteraction(ProtocolObject::<dyn UIInteraction>::from_ref(&*interaction));
            host.addSubview(&view);
            Ok(Self {
                view,
                interaction,
                _delegate: delegate,
                bounds: None,
            })
        }
    }

    #[doc(hidden)]
    pub fn place(&mut self, bounds: Option<Rect>, _scale: f64) -> Result<(), String> {
        if bounds == self.bounds {
            return Ok(());
        }
        self.bounds = bounds;
        if let Some(rect) = bounds {
            self.view.setFrame(CGRect::new(
                CGPoint::new(f64::from(rect.x), f64::from(rect.y)),
                CGSize::new(f64::from(rect.width), f64::from(rect.height)),
            ));
        }
        self.view.setHidden(bounds.is_none());
        Ok(())
    }
}

impl Drop for NativeFileDrag {
    fn drop(&mut self) {
        // SAFETY: The UIKit host releases its drag overlay on the main thread.
        unsafe {
            self.view
                .removeInteraction(ProtocolObject::<dyn UIInteraction>::from_ref(
                    &*self.interaction,
                ));
            self.view.removeFromSuperview();
        }
    }
}
