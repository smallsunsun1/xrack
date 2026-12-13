use super::{Bytes, Handle, ffi, handle, text, write};
#[cfg(target_os = "ios")]
use super::{Context, DropFn, JobFn};
use std::{
    cell::RefCell,
    ptr,
    time::{Duration, Instant},
};
use xrack_interpreter::Instance;
use xrack_platform_winit::{
    EmbeddedAppearance, EmbeddedEditorAction, EmbeddedFontScale, EmbeddedPoint, EmbeddedPointer,
    EmbeddedRect, EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTextMenu, EmbeddedTouchPhase,
    EmbeddedView, measure_embedded_component, offscreen_view,
};
#[cfg(target_os = "ios")]
use xrack_platform_winit::{EmbeddedPresent, MobileEmbeddedView, MobileSurfaceTarget};
use xrack_runtime::{
    ColorScheme, KeyEvent, KeyModifiers, LayoutDirection, Length, Value, WheelEvent,
};

type View = RefCell<ViewOutput>;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_measure_content(
    component: *const Handle<Instance>,
    width: f32,
    height: f32,
    exact: u32,
    text_scale: f32,
    bold_text: u8,
    out_width: *mut f32,
    out_height: *mut f32,
) -> i32 {
    ffi(-1, || {
        if out_width.is_null() || out_height.is_null() {
            return Err("missing XRack content size output".into());
        }
        let component = unsafe { handle(component)? };
        let [width, height] = measure_embedded_component(
            component,
            [width, height].map(|value| (value >= 0.0).then_some(value)),
            [exact & 1 != 0, exact & 2 != 0],
            EmbeddedFontScale::linear(text_scale).unwrap_or_default(),
            bold_text != 0,
        )?;
        unsafe {
            write(out_width, width)?;
            write(out_height, height)
        }
    })
}

pub(crate) enum ViewOutput {
    Offscreen(EmbeddedView),
    #[cfg(target_os = "ios")]
    Metal(MobileEmbeddedView),
}

pub struct Bitmap {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[repr(C)]
pub struct ViewGeometry {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    keyboard_x: f32,
    keyboard_y: f32,
    keyboard_width: f32,
    keyboard_height: f32,
}

#[repr(C)]
pub struct ViewAppearance {
    text_scale: f32,
    color_scheme: u8,
    right_to_left: u8,
    increased_contrast: u8,
    bold_text: u8,
    reduce_motion: u8,
    switch_labels: u8,
    button_shapes: u8,
    differentiate_without_color: u8,
}

#[repr(C)]
pub struct TextMenu {
    session: u64,
    commands: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl From<EmbeddedTextMenu> for TextMenu {
    fn from(menu: EmbeddedTextMenu) -> Self {
        Self {
            session: menu.session,
            commands: menu.commands,
            x: menu.anchor.x,
            y: menu.anchor.y,
            width: menu.anchor.width,
            height: menu.anchor.height,
        }
    }
}

#[repr(C)]
pub struct ClipboardRequest {
    id: u64,
    text: *mut Handle<Value>,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_content_geometry(
    view: *const Handle<View>,
    geometry: ViewGeometry,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let keyboard = (geometry.keyboard_width != 0.0 && geometry.keyboard_height != 0.0)
                .then(|| {
                    EmbeddedRect::new(
                        geometry.keyboard_x,
                        geometry.keyboard_y,
                        geometry.keyboard_width,
                        geometry.keyboard_height,
                    )
                });
            view.set_content_geometry(
                [geometry.left, geometry.top, geometry.right, geometry.bottom],
                keyboard,
            )?;
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_appearance(
    view: *const Handle<View>,
    appearance: ViewAppearance,
) -> i32 {
    ffi(-1, || {
        let color_scheme = match appearance.color_scheme {
            0 => ColorScheme::System,
            1 => ColorScheme::Light,
            2 => ColorScheme::Dark,
            _ => return Err("invalid embedded color scheme".into()),
        };
        let layout_direction = if appearance.right_to_left != 0 {
            LayoutDirection::RightToLeft
        } else {
            LayoutDirection::LeftToRight
        };
        with_view(view, |view| {
            view.set_appearance(EmbeddedAppearance {
                color_scheme,
                layout_direction,
                text_scale: appearance.text_scale,
                increased_contrast: appearance.increased_contrast != 0,
                bold_text: appearance.bold_text != 0,
                reduce_motion: appearance.reduce_motion != 0,
                switch_labels: appearance.switch_labels != 0,
                button_shapes: appearance.button_shapes != 0,
                differentiate_without_color: appearance.differentiate_without_color != 0,
            })?;
            Ok(0)
        })
    })
}

#[repr(C)]
pub struct Editor {
    session: u64,
    text: *mut Handle<Value>,
    anchor: usize,
    caret: usize,
    keyboard: u8,
    multiline: u8,
    return_key: u8,
    field_navigation: u8,
    purpose: u8,
    keyboard_assistance: u8,
}

drop_handle!(xrack_view_drop, View);
drop_handle!(xrack_bitmap_drop, Bitmap);

#[cfg(target_os = "ios")]
drop_handle!(
    xrack_ios_privacy_drop,
    xrack_platform_winit::IosScreenPrivacy
);

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_privacy_create(
    host: *mut std::ffi::c_void,
) -> *mut Handle<xrack_platform_winit::IosScreenPrivacy> {
    ffi(ptr::null_mut(), || {
        let host = ptr::NonNull::new(host).ok_or("missing UIKit privacy view")?;
        let privacy = unsafe { xrack_platform_winit::IosScreenPrivacy::from_native_view(host) }?;
        Ok(Handle::new(privacy))
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_privacy_refresh(
    privacy: *const Handle<xrack_platform_winit::IosScreenPrivacy>,
) {
    ffi((), || {
        unsafe { handle(privacy) }?.refresh();
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_new(
    component: *const Handle<Instance>,
    width: u32,
    height: u32,
    scale: f32,
) -> *mut Handle<View> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component) }?.clone();
        Ok(Handle::new(RefCell::new(ViewOutput::Offscreen(
            offscreen_view(component, [width, height], scale)?,
        ))))
    })
}

fn with_output<T>(
    view: *const Handle<View>,
    action: impl FnOnce(&mut ViewOutput) -> super::Result<T>,
) -> super::Result<T> {
    let view = unsafe { handle(view) }?;
    let mut view = view
        .try_borrow_mut()
        .map_err(|_| "XRack view is already handling an event")?;
    action(&mut view)
}

fn with_view<T>(
    view: *const Handle<View>,
    action: impl FnOnce(&mut EmbeddedView) -> super::Result<T>,
) -> super::Result<T> {
    with_output(view, |output| match output {
        ViewOutput::Offscreen(view) => action(view),
        #[cfg(target_os = "ios")]
        ViewOutput::Metal(view) => action(view.input()),
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_new_metal(
    component: *const Handle<Instance>,
    layer: *mut std::ffi::c_void,
    width: u32,
    height: u32,
    scale: f32,
) -> *mut Handle<View> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component) }?.clone();
        let layer = ptr::NonNull::new(layer).ok_or("missing CAMetalLayer for XRack")?;
        // SAFETY: The UIKit host owns the layer while the view is attached.
        let target = unsafe { MobileSurfaceTarget::from_native(layer) };
        let view = MobileEmbeddedView::new(component, target, [width, height], scale)?;
        Ok(Handle::new(RefCell::new(ViewOutput::Metal(view))))
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_metal_layer(
    view: *const Handle<View>,
    layer: *mut std::ffi::c_void,
) -> i32 {
    ffi(-1, || {
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no Metal surface".into());
            };
            if let Some(layer) = ptr::NonNull::new(layer) {
                // SAFETY: The UIKit host owns the layer while the view is attached.
                view.attach(unsafe { MobileSurfaceTarget::from_native(layer) })?;
            } else {
                view.detach();
            }
            Ok(0)
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_present(view: *const Handle<View>) -> i32 {
    unsafe { xrack_view_display_frame(view, 1, std::ptr::null_mut()) }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_display_frame(
    view: *const Handle<View>,
    force: i32,
    submitted: *mut u64,
) -> i32 {
    ffi(-1, || {
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no Metal surface".into());
            };
            let result = view.present_display_frame(force != 0)?;
            if !submitted.is_null() {
                unsafe { write(submitted, view.input().submitted_frame_count())? };
            }
            Ok(match result {
                Some(EmbeddedPresent::Presented) => 0,
                None => 3,
                Some(EmbeddedPresent::Retry | EmbeddedPresent::Lost) => 1,
                Some(EmbeddedPresent::Occluded) => 2,
            })
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_profile_display_frame(
    view: *const Handle<View>,
    force: i32,
    submitted: *mut u64,
    stages: *mut u64,
    count: usize,
) -> i32 {
    ffi(-1, || {
        if stages.is_null() || count < 8 {
            return Err("Expected eight display frame intervals".into());
        }
        let (status, elapsed) = xrack_platform_winit::measure_embedded_frame(|| {
            // SAFETY: Same pointer contract as the unprofiled display call.
            unsafe { xrack_view_display_frame(view, force, submitted) }
        });
        // SAFETY: The host supplies count writable elements, separate from submitted.
        unsafe { ptr::copy_nonoverlapping(elapsed.as_ptr(), stages, elapsed.len()) };
        Ok(status)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_native_view_region(
    view: *const Handle<View>,
    anchor: Bytes,
    coordinates: *mut f32,
    count: usize,
) -> i32 {
    ffi(-1, || {
        if coordinates.is_null() || count < 8 {
            return Err("Expected eight native view coordinates".into());
        }
        let id = unsafe { text(anchor) }?;
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no UIKit surface".into());
            };
            let Some([full, clip]) = view.native_view_region(id) else {
                return Ok(0);
            };
            let values = [
                full.x,
                full.y,
                full.width,
                full.height,
                clip.x,
                clip.y,
                clip.width,
                clip.height,
            ];
            // SAFETY: Caller supplies at least eight writable floats.
            unsafe { ptr::copy_nonoverlapping(values.as_ptr(), coordinates, values.len()) };
            Ok(1)
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_native_view_bounds(
    view: *const Handle<View>,
    anchor: Bytes,
    x: *mut f32,
    y: *mut f32,
    width: *mut f32,
    height: *mut f32,
) -> i32 {
    ffi(-1, || {
        let id = unsafe { text(anchor) }?;
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no UIKit surface".into());
            };
            let Some(rect) = view.native_view_bounds(id) else {
                return Ok(0);
            };
            if x.is_null() || y.is_null() || width.is_null() || height.is_null() {
                return Err("Missing native view bounds output".into());
            }
            // SAFETY: The caller supplied non-null writable float pointers for this call.
            unsafe {
                write(x, rect.x)?;
                write(y, rect.y)?;
                write(width, rect.width)?;
                write(height, rect.height)?;
            }
            Ok(1)
        })
    })
}

#[cfg(target_os = "ios")]
mod web_view {
    use super::*;
    use xrack_platform_winit::{EmbeddedAppleWebView, WebViewOptions};

    type Web = RefCell<EmbeddedAppleWebView>;
    drop_handle!(xrack_ios_web_view_drop, Web);

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_new(
        anchor: Bytes,
        url: Bytes,
        enable_messages: u8,
    ) -> *mut Handle<Web> {
        ffi(ptr::null_mut(), || {
            let web = EmbeddedAppleWebView::new(WebViewOptions {
                anchor: unsafe { text(anchor) }?.into(),
                url: unsafe { text(url) }?.into(),
                enable_messages: enable_messages != 0,
            })?;
            Ok(Handle::new(RefCell::new(web)))
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_sync(
        web: *const Handle<Web>,
        view: *const Handle<View>,
        parent: *mut std::ffi::c_void,
    ) -> i32 {
        ffi(-1, || {
            let parent = ptr::NonNull::new(parent).ok_or("missing UIKit WebView host")?;
            let mut web = unsafe { handle(web) }?
                .try_borrow_mut()
                .map_err(|error| error.to_string())?;
            let bounds = with_output(view, |output| {
                let ViewOutput::Metal(view) = output else {
                    return Err("XRack view has no UIKit surface".into());
                };
                Ok(view.web_view_bounds(web.anchor()))
            })?;
            // SAFETY: The host retains the UIView on its UIKit thread.
            let visible = unsafe { web.synchronize(parent, bounds) }?;
            Ok(i32::from(visible))
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_navigate(
        web: *const Handle<Web>,
        url: Bytes,
    ) -> i32 {
        ffi(-1, || {
            let mut web = unsafe { handle(web) }?
                .try_borrow_mut()
                .map_err(|error| error.to_string())?;
            web.navigate(unsafe { text(url) }?)?;
            Ok(0)
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_post_message(
        web: *const Handle<Web>,
        message: Bytes,
    ) -> i32 {
        ffi(-1, || {
            let web = unsafe { handle(web) }?
                .try_borrow()
                .map_err(|error| error.to_string())?;
            web.post_message(unsafe { text(message) }?)?;
            Ok(0)
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_take_message(
        web: *const Handle<Web>,
    ) -> *mut Handle<Value> {
        ffi(ptr::null_mut(), || {
            let web = unsafe { handle(web) }?
                .try_borrow()
                .map_err(|error| error.to_string())?;
            Ok(web
                .take_message()
                .map(|message| Handle::new(Value::from(message)))
                .unwrap_or(ptr::null_mut()))
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_web_view_suspend(web: *const Handle<Web>) -> i32 {
        ffi(-1, || {
            let mut web = unsafe { handle(web) }?
                .try_borrow_mut()
                .map_err(|error| error.to_string())?;
            web.suspend();
            Ok(0)
        })
    }
}

#[cfg(target_os = "ios")]
mod file_drag {
    use super::*;
    use xrack_platform_winit::{EmbeddedIosFileDrag, OpenedDocuments};

    type Drag = RefCell<EmbeddedIosFileDrag>;
    drop_handle!(xrack_ios_file_drag_drop, Drag);

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_file_drag_new(
        host: *mut std::ffi::c_void,
        documents: *const OpenedDocuments,
    ) -> *mut Handle<Drag> {
        ffi(ptr::null_mut(), || {
            let host = ptr::NonNull::new(host).ok_or("missing UIKit file drag host")?;
            // SAFETY: The SDK owns the copied batch and the live main-thread view during attachment.
            let documents = unsafe { documents.as_ref() }
                .ok_or("missing copied drag files")?
                .clone();
            let drag = unsafe { EmbeddedIosFileDrag::embedded(host, documents) }?;
            Ok(Handle::new(RefCell::new(drag)))
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_file_drag_sync(
        drag: *const Handle<Drag>,
        view: *const Handle<View>,
        anchor: Bytes,
    ) -> i32 {
        ffi(-1, || {
            let anchor = unsafe { text(anchor) }?;
            let bounds = with_output(view, |output| {
                let ViewOutput::Metal(view) = output else {
                    return Err("XRack view has no UIKit surface".into());
                };
                Ok(view.file_drag_bounds(anchor))
            })?;
            unsafe { handle(drag) }?
                .try_borrow_mut()
                .map_err(|error| error.to_string())?
                .place(bounds, 1.0)?;
            Ok(i32::from(bounds.is_some()))
        })
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn xrack_ios_file_drag_suspend(drag: *const Handle<Drag>) -> i32 {
        ffi(-1, || {
            unsafe { handle(drag) }?
                .try_borrow_mut()
                .map_err(|error| error.to_string())?
                .place(None, 1.0)?;
            Ok(0)
        })
    }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_ios_accessibility(
    view: *const Handle<View>,
    host: *mut std::ffi::c_void,
    wake: JobFn,
    user: *mut std::ffi::c_void,
    release: DropFn,
) -> i32 {
    let context = Context { user, release };
    ffi(-1, || {
        let host = ptr::NonNull::new(host).ok_or("missing XRack UIKit accessibility host")?;
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no UIKit accessibility host".into());
            };
            // SAFETY: The supplied UIView is installed on the owning UIKit thread.
            unsafe {
                view.attach_ios_accessibility(host, move || {
                    let _ = &context;
                    wake(context.user);
                });
            }
            Ok(0)
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_ios_file_drop(
    view: *const Handle<View>,
    host: *mut std::ffi::c_void,
    wake: JobFn,
    user: *mut std::ffi::c_void,
    release: DropFn,
) -> i32 {
    let context = Context { user, release };
    ffi(-1, || {
        let host = ptr::NonNull::new(host).ok_or("missing XRack UIKit drop host")?;
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no UIKit drop host".into());
            };
            // SAFETY: The supplied UIView receives points in the Metal surface's logical coordinates.
            unsafe {
                view.attach_ios_file_drop(host, move || {
                    let _ = &context;
                    wake(context.user);
                })?;
            }
            Ok(0)
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_ios_dialog_host(
    view: *const Handle<View>,
    host: *mut std::ffi::c_void,
    wake: JobFn,
    user: *mut std::ffi::c_void,
    release: DropFn,
) -> i32 {
    let context = Context { user, release };
    ffi(-1, || {
        let host = ptr::NonNull::new(host).ok_or("missing XRack UIKit dialog host")?;
        with_output(view, |output| {
            let ViewOutput::Metal(view) = output else {
                return Err("XRack view has no UIKit dialog host".into());
            };
            // SAFETY: The supplied UIView belongs to the main thread.
            unsafe {
                view.attach_ios_dialog_host(host, move || {
                    let _ = &context;
                    wake(context.user);
                });
            }
            Ok(0)
        })
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_haptic_feedback(
    host: *mut std::ffi::c_void,
    feedback: u32,
) -> i32 {
    ffi(-1, || {
        let host = ptr::NonNull::new(host).ok_or("missing XRack UIKit feedback host")?;
        let feedback = xrack_platform_winit::HapticFeedback::from_code(feedback)
            .ok_or("invalid XRack haptic feedback")?;
        // SAFETY: The caller supplies a live UIView on its owning UIKit thread.
        Ok(i32::from(unsafe {
            xrack_platform_winit::embedded_ios_haptic_feedback(host, feedback)
        }))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_trim_render_caches(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.trim_render_caches();
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_resize(
    view: *const Handle<View>,
    width: u32,
    height: u32,
    scale: f32,
) -> i32 {
    ffi(-1, || {
        with_output(view, |output| {
            match output {
                ViewOutput::Offscreen(view) => view.resize([width, height], scale),
                #[cfg(target_os = "ios")]
                ViewOutput::Metal(view) => view.resize([width, height], scale),
            }
            .map(|()| 0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_render(view: *const Handle<View>) -> *mut Handle<Bitmap> {
    ffi(ptr::null_mut(), || {
        with_view(view, |view| {
            let snapshot = view.snapshot()?;
            Ok(Handle::new(Bitmap {
                width: snapshot.width,
                height: snapshot.height,
                rgba: snapshot.rgba,
            }))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_bitmap_read(
    bitmap: *const Handle<Bitmap>,
    width: *mut u32,
    height: *mut u32,
    bytes: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let bitmap = unsafe { handle(bitmap) }?;
        if width.is_null() || height.is_null() || bytes.is_null() {
            return Err("null XRack bitmap output pointer".into());
        }
        unsafe {
            write(width, bitmap.width)?;
            write(height, bitmap.height)?;
            write(
                bytes,
                Bytes {
                    data: bitmap.rgba.as_ptr(),
                    size: bitmap.rgba.len(),
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_pointer(
    view: *const Handle<View>,
    phase: u32,
    x: f32,
    y: f32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if !x.is_finite() || !y.is_finite() {
                return Err("invalid XRack pointer position".into());
            }
            let point = xrack_platform_winit::EmbeddedPoint { x, y };
            let event = match phase {
                0 => EmbeddedPointer::Move(point),
                1 => EmbeddedPointer::Down(point),
                2 => EmbeddedPointer::Up(point),
                3 => EmbeddedPointer::Cancel,
                4 => EmbeddedPointer::Leave,
                _ => return Err("unknown XRack pointer phase".into()),
            };
            Ok(i32::from(view.pointer(event)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_touch(
    view: *const Handle<View>,
    phase: u32,
    id: u64,
    x: f32,
    y: f32,
) -> i32 {
    unsafe { xrack_view_touch_sample(view, phase, id, x, y, 0.0, ptr::null_mut(), ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_touch_sample(
    view: *const Handle<View>,
    phase: u32,
    id: u64,
    x: f32,
    y: f32,
    age_seconds: f64,
    velocity_x: *mut f32,
    velocity_y: *mut f32,
) -> i32 {
    ffi(-1, || {
        let age = Duration::try_from_secs_f64(age_seconds)
            .map_err(|_| "invalid XRack touch sample age")?;
        let sampled_at = Instant::now()
            .checked_sub(age)
            .ok_or("invalid XRack touch sample age")?;
        let phase = match phase {
            0 => EmbeddedTouchPhase::Begin,
            1 => EmbeddedTouchPhase::Move,
            2 => EmbeddedTouchPhase::End,
            3 => EmbeddedTouchPhase::Cancel,
            _ => return Err("unknown XRack touch phase".into()),
        };
        if !x.is_finite() || !y.is_finite() {
            return Err("invalid XRack touch position".into());
        }
        with_view(view, |view| {
            let [vx, vy] = if phase == EmbeddedTouchPhase::End {
                view.host_scroll_fling_at(id, sampled_at)
            } else {
                [0.0; 2]
            };
            let changed = view.touch_at(id, phase, EmbeddedPoint { x, y }, sampled_at);
            if !velocity_x.is_null() {
                unsafe { write(velocity_x, vx)? };
            }
            if !velocity_y.is_null() {
                unsafe { write(velocity_y, vy)? };
            }
            Ok(i32::from(changed))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_touch_scroll_policy(view: *const Handle<View>, id: u64) -> i32 {
    ffi(0, || {
        with_view(view, |view| {
            Ok(view.touch_scroll_axes(id).map_or(0, |[x, y]| match (x, y) {
                (false, false) => -1,
                (true, false) => 1,
                (false, true) => 2,
                (true, true) => 3,
            }))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_set_touch_scroll_axes(
    view: *const Handle<View>,
    id: u64,
    axes: u32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.set_host_scroll_axes(id, [axes & 1 != 0, axes & 2 != 0]);
            Ok(0)
        })
    })
}

#[repr(C)]
pub struct TouchScrollSample {
    consumed_x: f32,
    consumed_y: f32,
    unconsumed_x: f32,
    unconsumed_y: f32,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_take_touch_scroll(
    view: *const Handle<View>,
    id: u64,
    out: *mut TouchScrollSample,
) -> i32 {
    ffi(-1, || {
        if out.is_null() {
            return Err("missing XRack touch scroll output".into());
        }
        with_view(view, |view| {
            let [consumed_x, consumed_y, unconsumed_x, unconsumed_y] = view.take_host_scroll(id);
            unsafe {
                write(
                    out,
                    TouchScrollSample {
                        consumed_x,
                        consumed_y,
                        unconsumed_x,
                        unconsumed_y,
                    },
                )
            }
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_touch_scroll_velocity(
    view: *const Handle<View>,
    id: u64,
    x: *mut f32,
    y: *mut f32,
) -> i32 {
    ffi(-1, || {
        if x.is_null() || y.is_null() {
            return Err("missing XRack touch scroll velocity output".into());
        }
        with_view(view, |view| {
            let [vx, vy] = view.host_scroll_fling(id);
            unsafe {
                write(x, vx)?;
                write(y, vy)
            }
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_take_scroll_fling(
    view: *const Handle<View>,
    id: u64,
    out: *mut ScrollFlingHandoff,
) -> i32 {
    ffi(-1, || {
        if out.is_null() {
            return Err("missing XRack scroll fling output".into());
        }
        with_view(view, |view| {
            let (pending, sample) = view.take_host_fling_handoff(id);
            if let Some([unconsumed_x, unconsumed_y, velocity_x, velocity_y]) = sample {
                unsafe {
                    write(
                        out,
                        ScrollFlingHandoff {
                            unconsumed_x,
                            unconsumed_y,
                            velocity_x,
                            velocity_y,
                        },
                    )?;
                }
                Ok(i32::from(pending) | 2)
            } else {
                Ok(i32::from(pending))
            }
        })
    })
}

#[repr(C)]
pub struct ScrollFlingHandoff {
    unconsumed_x: f32,
    unconsumed_y: f32,
    velocity_x: f32,
    velocity_y: f32,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_cancel_scroll_fling(view: *const Handle<View>, id: u64) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.cancel_host_fling(id);
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_cancel_touches(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| Ok(i32::from(view.cancel_touches())))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_take_touch_keyboard_request(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            Ok(view
                .take_touch_keyboard_request()
                .map_or(0, |request| request as i32))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_begin_text_menu(
    view: *const Handle<View>,
    x: f32,
    y: f32,
    out: *mut TextMenu,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if out.is_null() {
                return Err("missing XRack text menu output".into());
            }
            let Some(menu) = view.begin_text_menu(EmbeddedPoint { x, y }) else {
                return Ok(0);
            };
            unsafe {
                write(out, TextMenu::from(menu))?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_take_text_menu(
    view: *const Handle<View>,
    out: *mut TextMenu,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if out.is_null() {
                return Err("missing XRack text menu output".into());
            }
            let Some(menu) = view.take_text_menu() else {
                return Ok(0);
            };
            unsafe {
                write(out, TextMenu::from(menu))?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_text_menu_is_current(
    view: *const Handle<View>,
    session: u64,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            Ok(i32::from(view.text_menu_is_current(session)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_text_menu_action(
    view: *const Handle<View>,
    session: u64,
    command: u32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let command =
                EmbeddedTextCommand::from_code(command).ok_or("unknown XRack text command")?;
            Ok(i32::from(view.text_menu_command(session, command)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_dismiss_text_menu(
    view: *const Handle<View>,
    session: u64,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.dismiss_text_menu(session);
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_take_clipboard(
    view: *const Handle<View>,
    out: *mut ClipboardRequest,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if out.is_null() {
                return Err("missing XRack clipboard output".into());
            }
            let Some(request) = view.take_clipboard_request() else {
                return Ok(0);
            };
            let text = request
                .text
                .map_or(ptr::null_mut(), |text| Handle::new(Value::String(text)));
            unsafe {
                write(
                    out,
                    ClipboardRequest {
                        id: request.id,
                        text,
                    },
                )?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_finish_clipboard(
    view: *const Handle<View>,
    id: u64,
    success: u8,
    value: Bytes,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            Ok(i32::from(view.finish_clipboard(id, success != 0, unsafe {
                text(value)
            }?)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_wheel(
    view: *const Handle<View>,
    x: f32,
    y: f32,
    delta_x: f64,
    delta_y: f64,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if !x.is_finite() || !y.is_finite() || !delta_x.is_finite() || !delta_y.is_finite() {
                return Err("invalid XRack wheel coordinates".into());
            }
            view.wheel(
                xrack_platform_winit::EmbeddedPoint { x, y },
                WheelEvent {
                    delta_x: Length(delta_x),
                    delta_y: Length(delta_y),
                    ..Default::default()
                },
            );
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_key(
    view: *const Handle<View>,
    key: Bytes,
    inserted: Bytes,
    modifiers: u32,
    pressed: u8,
    repeat: u8,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let event = KeyEvent {
                key: unsafe { text(key) }?.to_owned(),
                text: unsafe { text(inserted) }?.to_owned(),
                modifiers: KeyModifiers {
                    shift: modifiers & 1 != 0,
                    control: modifiers & 2 != 0,
                    alt: modifiers & 4 != 0,
                    meta: modifiers & 8 != 0,
                    primary: modifiers
                        & if cfg!(any(target_os = "macos", target_os = "ios")) {
                            8
                        } else {
                            2
                        }
                        != 0,
                },
                repeat: repeat != 0,
            };
            Ok(i32::from(view.keyboard(&event, pressed != 0)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_cancel_keys(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.cancel_keyboard();
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_can_handle_back(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| Ok(i32::from(view.can_handle_back())))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_handle_back(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| Ok(i32::from(view.handle_back())))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_edge_back_direction(view: *const Handle<View>) -> i32 {
    ffi(0, || {
        with_view(view, |view| {
            Ok(match view.edge_back_direction() {
                Some(LayoutDirection::LeftToRight) => 1,
                Some(LayoutDirection::RightToLeft) => 2,
                None => 0,
            })
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_begin_edge_back(view: *const Handle<View>) -> i32 {
    ffi(0, || {
        with_view(view, |view| {
            if view.edge_back_direction().is_none() {
                return Ok(0);
            }
            view.begin_back_gesture();
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_update_edge_back(
    view: *const Handle<View>,
    displacement: f32,
) -> i32 {
    ffi(0, || {
        with_view(view, |view| {
            Ok(i32::from(view.update_back_gesture(displacement)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_end_edge_back(view: *const Handle<View>, commit: u8) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if commit != 0 {
                view.commit_back_gesture();
            } else {
                view.cancel_back_gesture();
            }
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_focus(view: *const Handle<View>, focused: u8) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.set_focused(focused != 0);
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_ime_area(
    view: *const Handle<View>,
    x: *mut f32,
    y: *mut f32,
    width: *mut f32,
    height: *mut f32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let Some(rect) = view.ime_area() else {
                return Ok(0);
            };
            if x.is_null() || y.is_null() || width.is_null() || height.is_null() {
                return Err("null XRack IME rectangle output pointer".into());
            }
            unsafe {
                write(x, rect.x)?;
                write(y, rect.y)?;
                write(width, rect.width)?;
                write(height, rect.height)?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_pause_frame_animations(view: *const Handle<View>) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.pause_frame_animations();
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_next_frame(
    view: *const Handle<View>,
    seconds: *mut f64,
) -> i32 {
    unsafe { xrack_view_next_frame_at_animation_rate(view, 0, seconds) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_next_frame_at_animation_rate(
    view: *const Handle<View>,
    frames_per_second: u16,
    seconds: *mut f64,
) -> i32 {
    #[cfg(not(target_os = "ios"))]
    let _ = frames_per_second;
    ffi(-1, || {
        with_output(view, |output| {
            let delay = match output {
                ViewOutput::Offscreen(view) => view.next_frame_delay(),
                #[cfg(target_os = "ios")]
                ViewOutput::Metal(view) => view
                    .input()
                    .next_display_frame_delay_at_rate(frames_per_second),
            };
            let Some(delay) = delay else { return Ok(0) };
            unsafe { write(seconds, delay.as_secs_f64())? };
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_composition(
    view: *const Handle<View>,
    phase: u32,
    id: u64,
    value: Bytes,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let handled = match phase {
                0 => view.begin_composition(id),
                1 => view.update_composition(id, unsafe { text(value) }?.to_owned()),
                2 => view.commit_composition(id, unsafe { text(value) }?),
                3 => view.cancel_composition(id),
                _ => return Err("unknown XRack composition phase".into()),
            };
            Ok(i32::from(handled))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_read_editor(
    view: *const Handle<View>,
    out: *mut Editor,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let Some(editor) = view.editor() else {
                return Ok(0);
            };
            if out.is_null() {
                return Err("missing XRack editor output".into());
            }
            let [anchor, caret] = editor.selection;
            unsafe {
                write(
                    out,
                    Editor {
                        session: editor.session,
                        return_key: editor.return_key_code(),
                        field_navigation: editor.navigation_flags(),
                        purpose: editor.purpose_code(),
                        keyboard_assistance: editor.assistance.native_code(),
                        text: Handle::new(Value::String(editor.text)),
                        anchor,
                        caret,
                        keyboard: editor.keyboard as u8,
                        multiline: u8::from(editor.multiline),
                    },
                )?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_editor_action(
    view: *const Handle<View>,
    session: u64,
    action: u32,
) -> i32 {
    ffi(-1, || {
        let action =
            EmbeddedEditorAction::from_code(action).ok_or("unknown XRack editor action")?;
        with_view(view, |view| {
            Ok(i32::from(view.native_editor_action(session, action)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_edit_text(
    view: *const Handle<View>,
    session: u64,
    expected: Bytes,
    value: Bytes,
    anchor: usize,
    caret: usize,
    marked_start: usize,
    marked_end: usize,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let edit = EmbeddedTextEdit {
                session,
                expected: unsafe { text(expected) }?,
                text: unsafe { text(value) }?,
                selection: [anchor, caret],
                marked: (marked_start != usize::MAX || marked_end != usize::MAX)
                    .then_some([marked_start, marked_end]),
            };
            Ok(i32::from(view.native_text_edit(edit)))
        })
    })
}
