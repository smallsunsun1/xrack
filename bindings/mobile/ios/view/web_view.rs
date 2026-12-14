use crate::c::{
    Bytes, Handle, drop_handle,
    embedded::{View, ViewOutput, with_output},
    ffi, handle, text,
};
use std::{cell::RefCell, ptr};
use xrack_platform_winit::{EmbeddedAppleWebView, WebViewOptions};
use xrack_runtime::Value;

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
pub unsafe extern "C" fn xrack_ios_web_view_navigate(web: *const Handle<Web>, url: Bytes) -> i32 {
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
