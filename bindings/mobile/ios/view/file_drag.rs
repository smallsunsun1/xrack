use crate::c::{
    Bytes, Handle, drop_handle,
    embedded::{View, ViewOutput, with_output},
    ffi, handle, text,
};
use std::{cell::RefCell, ptr};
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
