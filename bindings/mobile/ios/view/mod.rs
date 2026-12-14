//! Metal presentation and UIKit services for an embedded XRack view.
mod file_drag;
mod web_view;

use crate::c::{
    Bytes, Context, DropFn, Handle, JobFn, drop_handle,
    embedded::{View, ViewOutput, with_output},
    ffi, handle, text, write,
};
use std::{cell::RefCell, ptr};
use xrack_interpreter::Instance;
use xrack_platform_winit::{EmbeddedPresent, MobileEmbeddedView, MobileSurfaceTarget};

drop_handle!(
    xrack_ios_privacy_drop,
    xrack_platform_winit::IosScreenPrivacy
);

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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_present(view: *const Handle<View>) -> i32 {
    unsafe { xrack_view_display_frame(view, 1, std::ptr::null_mut()) }
}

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
