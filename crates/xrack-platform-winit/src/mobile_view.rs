use crate::mobile_accessibility::MobileAccessibility;
use accesskit::ActionRequest;
use std::{ffi::c_void, ptr::NonNull};
#[cfg(target_os = "android")]
use xrack_layout::{FileDragInput, Point, Target};
use xrack_renderer_wgpu::{EmbeddedPresent, EmbeddedView, Renderer};
use xrack_runtime::{Component, Node};

#[cfg(target_os = "ios")]
pub(crate) const MAX_DROP_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const MAX_DROP_FILES: usize = 32;

pub(crate) fn has_file_drop_target(node: &Node) -> bool {
    crate::host::capabilities().accepts_files(node)
}

/// The layer or window used to create a mobile graphics surface.
pub struct MobileSurfaceTarget(NonNull<c_void>);

impl MobileSurfaceTarget {
    /// # Safety
    /// On iOS this is a `CAMetalLayer` kept alive by the host for the lifetime
    /// of the attachment. On Android this transfers a reference acquired from
    /// `ANativeWindow_fromSurface`, which XRack releases after dropping the surface.
    pub unsafe fn from_native(handle: NonNull<c_void>) -> Self {
        Self(handle)
    }

    fn wgpu(&self) -> wgpu::SurfaceTargetUnsafe {
        #[cfg(target_os = "ios")]
        return wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(self.0.as_ptr());
        #[cfg(target_os = "android")]
        {
            use winit::raw_window_handle::{
                AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
            };
            wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(self.0)),
            }
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for MobileSurfaceTarget {
    fn drop(&mut self) {
        #[link(name = "android")]
        unsafe extern "C" {
            fn ANativeWindow_release(window: *mut c_void);
        }
        // SAFETY: from_native transferred one window reference to this object.
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}

struct Attachment {
    // The surface must be released before the reference to the native window.
    surface: wgpu::Surface<'static>,
    target: MobileSurfaceTarget,
}

#[cfg(target_os = "android")]
struct AndroidDrop {
    sequence: u64,
    point: Point,
    target: Target,
}

/// An XRack component embedded in a UIKit or Android view's native surface.
/// The component, renderer, and attachment are operated on the host UI thread.
pub struct MobileEmbeddedView {
    #[cfg(target_os = "ios")]
    ios_accessibility: Option<crate::ios::embedded_accessibility::EmbeddedAdapter>,
    #[cfg(target_os = "ios")]
    ios_file_drop: Option<crate::ios::embedded_file_drop::EmbeddedFileDrop>,
    #[cfg(target_os = "ios")]
    ios_dialogs: Option<crate::ios::embedded_dialog::EmbeddedDialogs>,
    #[cfg(target_os = "ios")]
    imported_folders: Vec<tempfile::TempDir>,
    #[cfg(target_os = "ios")]
    dropped_files: Vec<std::sync::Arc<tempfile::TempDir>>,
    #[cfg(target_os = "android")]
    android_drop: Option<AndroidDrop>,
    attachment: Option<Attachment>,
    view: EmbeddedView,
    accessibility: MobileAccessibility,
}

impl MobileEmbeddedView {
    pub fn new(
        component: impl Component + 'static,
        target: MobileSurfaceTarget,
        pixels: [u32; 2],
        scale: f32,
        #[cfg(target_os = "android")] vm: jni::JavaVM,
    ) -> Result<Self, String> {
        crate::install_media_backend();
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        // SAFETY: The target remains valid and is moved into the attachment.
        let surface = unsafe { instance.create_surface_unsafe(target.wgpu()) }
            .map_err(|error| error.to_string())?;
        let renderer = pollster::block_on(Renderer::new(instance, Some(&surface)))?;
        #[cfg(target_os = "android")]
        let renderer = {
            let mut renderer = renderer;
            crate::android::emoji::install_with_vm(vm, &mut renderer.text);
            renderer
        };
        let mut view = EmbeddedView::new(component, renderer, pixels, scale)?;
        view.set_display_synchronized_scroll(true);
        view.configure_surface(&surface)?;
        Ok(Self {
            #[cfg(target_os = "ios")]
            ios_accessibility: None,
            #[cfg(target_os = "ios")]
            ios_file_drop: None,
            #[cfg(target_os = "ios")]
            ios_dialogs: None,
            #[cfg(target_os = "ios")]
            imported_folders: Vec::new(),
            #[cfg(target_os = "ios")]
            dropped_files: Vec::new(),
            #[cfg(target_os = "android")]
            android_drop: None,
            attachment: Some(Attachment { surface, target }),
            view,
            accessibility: MobileAccessibility::default(),
        })
    }

    pub fn attach(&mut self, target: MobileSurfaceTarget) -> Result<(), String> {
        // SAFETY: The target remains valid and is moved into the attachment.
        let surface = unsafe { self.view.create_surface(target.wgpu()) }?;
        self.view.configure_surface(&surface)?;
        self.view.invalidate_presentation();
        self.attachment = Some(Attachment { surface, target });
        Ok(())
    }

    pub fn detach(&mut self) {
        #[cfg(target_os = "ios")]
        {
            self.ios_accessibility = None;
            self.ios_file_drop = None;
            if let Some(dialogs) = self.ios_dialogs.take() {
                dialogs.cancel(&mut self.view);
            }
        }
        #[cfg(target_os = "android")]
        {
            self.android_drop = None;
        }
        self.view.clear_native_file_drag();
        self.reset_accessibility();
        self.attachment = None;
        self.view.set_focused(false);
        self.view.pause_frame_animations();
        self.view.trim_render_caches();
    }

    pub fn resize(&mut self, pixels: [u32; 2], scale: f32) -> Result<(), String> {
        if self.view.pixel_size() == pixels && self.view.scale() == scale {
            return Ok(());
        }
        self.view.resize(pixels, scale)?;
        if let Some(attachment) = &self.attachment {
            self.view.configure_surface(&attachment.surface)?;
        }
        Ok(())
    }

    pub fn present(&mut self) -> Result<EmbeddedPresent, String> {
        self.present_display_frame(true)
            .map(|result| result.unwrap_or(EmbeddedPresent::Presented))
    }

    pub fn present_display_frame(
        &mut self,
        force: bool,
    ) -> Result<Option<EmbeddedPresent>, String> {
        #[cfg(target_os = "ios")]
        if let Some(dialogs) = &mut self.ios_dialogs {
            dialogs.dispatch(&mut self.view, &mut self.imported_folders);
        }
        #[cfg(target_os = "ios")]
        if let Some(bridge) = &self.ios_file_drop {
            bridge.dispatch(&mut self.view, &mut self.dropped_files);
        }
        #[cfg(target_os = "ios")]
        if let Some(adapter) = &self.ios_accessibility {
            for request in adapter.take_actions() {
                self.accessibility_action(request);
            }
        }
        let Some(attachment) = &self.attachment else {
            return Ok(Some(EmbeddedPresent::Occluded));
        };
        let status = self
            .view
            .present_display_frame(&attachment.surface, force)?;
        #[cfg(target_os = "ios")]
        if let Some(dialogs) = &mut self.ios_dialogs {
            dialogs.schedule(&mut self.view);
        }
        #[cfg(target_os = "ios")]
        if let Some(bridge) = &mut self.ios_file_drop {
            bridge.sync(&self.view);
        }
        #[cfg(target_os = "ios")]
        if let Some(adapter) = &mut self.ios_accessibility
            && self.accessibility.update(&self.view)
            && let Some(tree) = self.accessibility.latest()
        {
            adapter.publish(tree);
        }
        if matches!(status, Some(EmbeddedPresent::Lost))
            && let Some(Attachment { surface, target }) = self.attachment.take()
        {
            drop(surface);
            self.attach(target)?;
            return Ok(Some(EmbeddedPresent::Retry));
        }
        Ok(status)
    }

    pub fn web_view_bounds(&self, anchor: &str) -> Option<crate::EmbeddedRect> {
        self.attachment.as_ref()?;
        let (frame, input, _) = self.view.frame_context()?;
        crate::web_view::embedded_anchor_bounds(frame.scene(), frame.layout(), input, anchor)
    }

    #[doc(hidden)]
    pub fn file_drag_bounds(&self, anchor: &str) -> Option<crate::EmbeddedRect> {
        self.native_view_bounds(anchor)
    }

    /// Fully visible and enabled interactive rectangle in host-local logical pixels.
    pub fn native_view_bounds(&self, anchor: &str) -> Option<crate::EmbeddedRect> {
        self.attachment.as_ref()?;
        let (frame, input, _) = self.view.frame_context()?;
        crate::web_view::file_drag_anchor_bounds(frame.scene(), frame.layout(), input, anchor)
    }

    /// Full content and its visible rectangular portion, both in host coordinates.
    pub fn native_view_region(&self, anchor: &str) -> Option<[crate::EmbeddedRect; 2]> {
        self.attachment.as_ref()?;
        let (frame, input, _) = self.view.frame_context()?;
        crate::web_view::native_region(frame.scene(), frame.layout(), input, anchor)
    }

    #[cfg(target_os = "android")]
    pub fn native_region_pixels(&self, anchor: &str) -> Option<[i32; 8]> {
        let scale = f64::from(self.view.scale());
        let [full, clip] = self.native_view_region(anchor)?;
        let [x, y, w, h] = crate::web_view::pixel_bounds(full, scale);
        let [left, top, width, height] = crate::web_view::pixel_bounds(clip, scale);
        Some([x, y, w, h, left, top, width, height])
    }

    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn file_drag_placement(&self, anchor: &str) -> Option<[i32; 4]> {
        self.native_view_bounds(anchor)
            .map(|bounds| crate::web_view::pixel_bounds(bounds, f64::from(self.view.scale())))
    }

    #[cfg(target_os = "android")]
    pub fn web_view_placement(&self, anchor: &str) -> Option<[i32; 4]> {
        self.web_view_bounds(anchor)
            .map(|bounds| crate::web_view::pixel_bounds(bounds, f64::from(self.view.scale())))
    }

    pub fn can_handle_back(&self) -> bool {
        self.view.can_handle_back()
    }

    pub fn input(&mut self) -> &mut EmbeddedView {
        &mut self.view
    }

    #[cfg(target_os = "android")]
    pub fn has_android_file_drop_targets(&self) -> bool {
        self.attachment.is_some()
            && self
                .view
                .frame_context()
                .is_some_and(|(frame, ..)| has_file_drop_target(frame.scene()))
    }

    #[cfg(target_os = "android")]
    pub fn offer_android_file_drop(&mut self, sequence: u64, point: Point, drop: bool) -> bool {
        if self.attachment.is_none()
            || self.android_drop.is_some()
            || !point.x.is_finite()
            || !point.y.is_finite()
        {
            return false;
        }
        // Android only grants access to item URIs after the drop. Missing extensions are provisional.
        let extensions = [None];
        let target = self.view.frame_context().and_then(|(frame, input, _)| {
            input.file_drop_scope(frame.layout()).target_for_extensions(
                frame.scene(),
                frame.layout(),
                point,
                &extensions,
            )
        });
        let accepted = target.is_some();
        if drop {
            self.leave_android_file_drop(sequence);
            self.android_drop = target.map(|target| AndroidDrop {
                sequence,
                point,
                target,
            });
        } else {
            self.view.native_file_drag(FileDragInput::Offered {
                sequence,
                point,
                extensions: extensions.into(),
            });
        }
        accepted
    }

    #[cfg(target_os = "android")]
    pub fn leave_android_file_drop(&mut self, sequence: u64) {
        self.view.native_file_drag(FileDragInput::Left { sequence });
    }

    #[cfg(target_os = "android")]
    pub fn finish_android_file_drop(
        &mut self,
        sequence: u64,
        result: Result<Vec<String>, String>,
    ) -> bool {
        let Some(AndroidDrop {
            sequence,
            point,
            target,
        }) = self.android_drop.take_if(|drop| drop.sequence == sequence)
        else {
            return false;
        };
        let event = match result {
            Ok(paths) if (1..=MAX_DROP_FILES).contains(&paths.len()) => FileDragInput::Copied {
                sequence,
                point,
                paths: paths.into(),
                target,
            },
            result => FileDragInput::Failed {
                sequence,
                point,
                extensions: [None].into(),
                target,
                message: result
                    .err()
                    .unwrap_or_else(|| "Invalid dropped file batch.".into()),
            },
        };
        self.view.native_file_drag(event)
    }

    pub fn reset_accessibility(&mut self) {
        self.accessibility.reset();
    }

    pub fn accessibility_action(&mut self, request: ActionRequest) -> bool {
        self.accessibility.perform(&mut self.view, request)
    }

    #[cfg(target_os = "android")]
    pub fn publish_android_accessibility(
        &mut self,
        env: &mut jni::Env<'_>,
        receiver: &jni::objects::JObject<'_>,
        token: i64,
    ) -> jni::errors::Result<()> {
        if self.accessibility.update(&self.view)
            && let Some(tree) = self.accessibility.latest()
        {
            crate::android::accessibility::publish_snapshot(
                env,
                receiver,
                token,
                self.accessibility.projection(),
                tree,
            )?;
        }
        Ok(())
    }

    /// # Safety
    /// The host must be a UIKit view without another accessibility adapter.
    #[cfg(target_os = "ios")]
    pub unsafe fn attach_ios_accessibility(
        &mut self,
        host: NonNull<c_void>,
        wake: impl Fn() + 'static,
    ) {
        self.ios_accessibility = None;
        self.reset_accessibility();
        // SAFETY: The caller supplies a valid UIKit view on the main thread.
        let mut adapter =
            unsafe { crate::ios::embedded_accessibility::EmbeddedAdapter::new(host, wake) };
        self.accessibility.update(&self.view);
        if let Some(tree) = self.accessibility.latest() {
            adapter.publish(tree);
        }
        self.ios_accessibility = Some(adapter);
    }

    /// Attach UIKit file drops to the view receiving pointer input.
    ///
    /// # Safety
    /// `host` must point to the live UIView on its owning main thread.
    #[cfg(target_os = "ios")]
    pub unsafe fn attach_ios_file_drop(
        &mut self,
        host: NonNull<c_void>,
        wake: impl Fn() + 'static,
    ) -> Result<(), String> {
        self.ios_file_drop = None;
        // SAFETY: The caller supplies a live view and the bridge retains it.
        let host =
            unsafe { objc2::rc::Retained::retain(host.as_ptr().cast::<objc2_ui_kit::UIView>()) }
                .ok_or("could not retain the UIKit drop view")?;
        let mut bridge = crate::ios::embedded_file_drop::EmbeddedFileDrop::new(host, wake)?;
        bridge.sync(&self.view);
        self.ios_file_drop = Some(bridge);
        Ok(())
    }

    /// Present native dialogs from the UIKit view's own controller.
    ///
    /// # Safety
    /// `host` must point to a live UIView on its owning main thread.
    #[cfg(target_os = "ios")]
    pub unsafe fn attach_ios_dialog_host(
        &mut self,
        host: NonNull<c_void>,
        wake: impl Fn() + 'static,
    ) {
        if let Some(dialogs) = self.ios_dialogs.take() {
            dialogs.cancel(&mut self.view);
        }
        // SAFETY: The caller supplies a live UIKit view for the duration of setup.
        let view = unsafe { host.cast::<objc2_ui_kit::UIView>().as_ref() };
        self.ios_dialogs = Some(crate::ios::embedded_dialog::EmbeddedDialogs::new(
            view, wake,
        ));
    }
}
