use crate::{Bytes, Handle, ffi, handle, text, write};
use std::cell::RefCell;
use xrack_platform_winit::oauth::{AuthorizationResponse, BrowserAuthorization};

pub struct Session {
    flow: BrowserAuthorization,
    accepted: Option<AuthorizationResponse>,
}

#[repr(C)]
pub struct Response {
    code: Bytes,
    verifier: Bytes,
    redirect_uri: Bytes,
    denial: Bytes,
}

fn bytes(value: &str) -> Bytes {
    Bytes {
        data: value.as_ptr(),
        size: value.len(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_browser_authorization_begin(
    endpoint: Bytes,
    client_id: Bytes,
    redirect_uri: Bytes,
    scope: Bytes,
) -> *mut Handle<RefCell<Session>> {
    ffi(std::ptr::null_mut(), || {
        let flow = BrowserAuthorization::begin(
            unsafe { text(endpoint)? },
            unsafe { text(client_id)? },
            unsafe { text(redirect_uri)? },
            unsafe { text(scope)? },
        )?;
        Ok(Handle::new(RefCell::new(Session {
            flow,
            accepted: None,
        })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_browser_authorization_url(
    flow: *const Handle<RefCell<Session>>,
    url: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let flow = unsafe { handle(flow)? }.borrow();
        unsafe { write(url, bytes(flow.flow.authorization_url())) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_browser_authorization_receive(
    flow: *mut Handle<RefCell<Session>>,
    callback: Bytes,
    response: *mut Response,
) -> i32 {
    ffi(-1, || {
        if response.is_null() {
            return Err("Null browser authorization response output.".into());
        }
        let mut flow = unsafe { handle(flow)? }.borrow_mut();
        let Some(accepted) = flow.flow.receive(unsafe { text(callback)? }) else {
            return Ok(0);
        };
        let (status, fields) = match flow.accepted.insert(accepted) {
            AuthorizationResponse::Code(code) => (
                1,
                Response {
                    code: bytes(&code.code),
                    verifier: bytes(&code.verifier),
                    redirect_uri: bytes(&code.redirect_uri),
                    denial: bytes(""),
                },
            ),
            AuthorizationResponse::Denied(error) => (
                2,
                Response {
                    code: bytes(""),
                    verifier: bytes(""),
                    redirect_uri: bytes(""),
                    denial: bytes(error),
                },
            ),
        };
        unsafe { response.write(fields) };
        Ok(status)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_browser_authorization_drop(flow: *mut Handle<RefCell<Session>>) {
    if !flow.is_null() {
        drop(unsafe { Box::from_raw(flow) });
    }
}
