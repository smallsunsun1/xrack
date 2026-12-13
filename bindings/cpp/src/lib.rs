//! The C ABI behind the generated XRack C++ API. Values never expose Rust layout.
mod application_state_store;
mod browser_authorization;
#[cfg(target_os = "ios")]
mod ios_services;
#[cfg(target_os = "ios")]
mod ios_voice;
mod models;
mod values;

use std::{
    cell::RefCell,
    ffi::{CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    rc::Rc,
    slice,
    thread::{self, ThreadId},
};

use xrack_interpreter::{Instance, load_checked_mlir_file};
use xrack_platform_winit::DesktopWindow;
use xrack_runtime::Value;

thread_local! {
    static ERROR: RefCell<CString> = RefCell::new(CString::default());
    static WINDOW: RefCell<Option<DesktopWindow>> = const { RefCell::new(None) };
}

type Result<T> = std::result::Result<T, String>;
type DropFn = extern "C" fn(*mut c_void);
type JobFn = extern "C" fn(*mut c_void);
type Handler =
    extern "C" fn(*mut c_void, *const *const Handle<Value>, usize, *mut *mut Handle<Value>) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    data: *const u8,
    size: usize,
}

pub struct Handle<T> {
    owner: ThreadId,
    value: T,
}

impl<T> Handle<T> {
    fn new(value: T) -> *mut Self {
        Box::into_raw(Box::new(Self {
            owner: thread::current().id(),
            value,
        }))
    }
}

fn error(message: impl AsRef<str>) {
    let message = message.as_ref().replace('\0', "�");
    ERROR.with_borrow_mut(|slot| {
        if let Ok(message) = CString::new(message) {
            *slot = message;
        }
    });
}

fn ffi<T>(fallback: T, action: impl FnOnce() -> Result<T>) -> T {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(Ok(value)) => value,
        Ok(Err(message)) => {
            error(message);
            fallback
        }
        Err(_) => {
            error("XRack host operation panicked");
            fallback
        }
    }
}

unsafe fn array<'a, T>(data: *const T, size: usize) -> Result<&'a [T]> {
    if size == 0 {
        return Ok(&[]);
    }
    if data.is_null() || size > isize::MAX as usize / size_of::<T>().max(1) {
        return Err("invalid XRack input buffer".into());
    }
    Ok(unsafe { slice::from_raw_parts(data, size) })
}

unsafe fn text<'a>(value: Bytes) -> Result<&'a str> {
    std::str::from_utf8(unsafe { array(value.data, value.size)? }).map_err(|e| e.to_string())
}

unsafe fn handle<'a, T>(value: *const Handle<T>) -> Result<&'a T> {
    let value = unsafe { value.as_ref() }.ok_or("null XRack handle")?;
    if value.owner != thread::current().id() {
        return Err("XRack handle accessed from a different thread".into());
    }
    Ok(&value.value)
}

unsafe fn write<T>(out: *mut T, value: T) -> Result<i32> {
    if out.is_null() {
        return Err("null XRack output pointer".into());
    }
    unsafe { out.write(value) };
    Ok(0)
}

unsafe fn arguments(data: *const *const Handle<Value>, count: usize) -> Result<Vec<Value>> {
    unsafe { array(data, count)? }
        .iter()
        .map(|value| unsafe { handle(*value).cloned() })
        .collect()
}

struct Context {
    user: *mut c_void,
    release: DropFn,
}
impl Drop for Context {
    fn drop(&mut self) {
        (self.release)(self.user);
    }
}

struct Posted(Context, JobFn);
// Posted contexts are transferred by the C ABI caller and must be
// destructible on either thread. They run only on the registered UI loop.
unsafe impl Send for Posted {}
impl Posted {
    fn call(self) {
        (self.1)(self.0.user);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_host_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_last_error() -> *const c_char {
    ERROR.with_borrow(|message| message.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_set_error(message: Bytes) {
    if let Ok(message) = unsafe { text(message) } {
        error(message);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_open(
    path: Bytes,
    name: Bytes,
    interface: Bytes,
) -> *mut Handle<Instance> {
    ffi(ptr::null_mut(), || unsafe {
        open_component(text(path)?, text(name)?, text(interface)?, None)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_open_with_state(
    path: Bytes,
    name: Bytes,
    interface: Bytes,
    saved: Bytes,
) -> *mut Handle<Instance> {
    ffi(ptr::null_mut(), || {
        let (path, name, interface, saved) = unsafe {
            (
                text(path)?,
                text(name)?,
                text(interface)?,
                array(saved.data, saved.size)?,
            )
        };
        open_component(path, name, interface, Some(saved))
    })
}

fn open_component(
    path: &str,
    name: &str,
    interface: &str,
    saved: Option<&[u8]>,
) -> Result<*mut Handle<Instance>> {
    let program = load_checked_mlir_file(path, interface).map_err(|error| error.to_string())?;
    if !program.exported_components().any(|export| export == name) {
        return Err(format!("unknown exported XRack component {name}"));
    }
    #[cfg(target_os = "ios")]
    {
        let locale = xrack_runtime::LocaleContext::default();
        locale.set_system_locales(xrack_platform_winit::ios_preferred_locales());
        xrack_host::state::open_with_locale(&program, name, saved, locale).map(Handle::new)
    }
    #[cfg(not(target_os = "ios"))]
    xrack_host::state::open(&program, name, saved).map(Handle::new)
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_locale(
    component: *const Handle<Instance>,
    locale: Bytes,
) -> i32 {
    ffi(-1, || {
        let context = unsafe { handle(component)? }.locale_context();
        let locale = unsafe { text(locale)? };
        if locale.is_empty() {
            context.follow_system_locale();
        } else {
            context.set_locale(locale)?;
        }
        Ok(0)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_refresh_ios_languages(component: *const Handle<Instance>) {
    ffi((), || {
        unsafe { handle(component)? }
            .locale_context()
            .set_system_locales(xrack_platform_winit::ios_preferred_locales());
        Ok(())
    });
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_application_state(
    component: *const Handle<Instance>,
    state: i32,
    notify: u8,
) {
    use xrack_runtime::{ApplicationState, Component};

    ffi((), || {
        let mut instance = unsafe { handle(component)? }.clone();
        let state = ApplicationState::from_mobile_code(state).ok_or("invalid application state")?;
        instance.publish_application_state(state, notify != 0);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_save_state(
    component: *const Handle<Instance>,
    properties: *const Bytes,
    count: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component)? };
        let properties: Vec<_> = unsafe { array(properties, count)? }
            .iter()
            .map(|property| unsafe { text(*property) })
            .collect::<Result<_>>()?;
        let state = xrack_host::state::save(component, &properties)?;
        Ok(Handle::new(Value::String(state)))
    })
}

macro_rules! drop_handle {
    ($function:ident, $type:ty) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $function(value: *mut Handle<$type>) {
            ffi((), || {
                if !value.is_null() {
                    unsafe { handle(value)? };
                    drop(unsafe { Box::from_raw(value) });
                }
                Ok(())
            });
        }
    };
}
drop_handle!(xrack_close, Instance);
drop_handle!(xrack_value_drop, Value);
drop_handle!(xrack_observation_drop, Rc<xrack_host::PropertyObservation>);

mod embedded;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_run(component: *const Handle<Instance>) -> i32 {
    ffi(-1, || {
        let instance = unsafe { handle(component)? }.clone();
        let result = xrack_platform_winit::run_desktop(move |desktop| {
            WINDOW.set(Some(desktop.open(instance)?));
            Ok(())
        });
        WINDOW.take();
        result.map(|()| 0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_quit_window() -> i32 {
    ffi(-1, || {
        WINDOW.with_borrow(|window| {
            window
                .as_ref()
                .ok_or("XRack window is not running")?
                .close()
        })?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_get(
    component: *const Handle<Instance>,
    name: Bytes,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let (component, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        component
            .get_snapshot(name)
            .map(Handle::new)
            .map_err(|e| e.to_string())
    })
}

/// # Safety
/// The component and name must remain valid for this call. The caller
/// transfers context to release and provides a non-reentrant wake function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_observe(
    component: *const Handle<Instance>,
    name: Bytes,
    wake: JobFn,
    user: *mut c_void,
    release: DropFn,
) -> *mut Handle<Rc<xrack_host::PropertyObservation>> {
    let context = Rc::new(Context { user, release });
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component)? }.clone();
        let watch =
            xrack_host::PropertyObservation::new(&component, unsafe { text(name)? }, move || {
                wake(context.user);
            })?;
        Ok(Handle::new(Rc::new(watch)))
    })
}

/// # Safety
/// Pass a live observation from the calling UI thread. Drop the returned
/// value with xrack_value_drop.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_observation_read(
    observation: *const Handle<Rc<xrack_host::PropertyObservation>>,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let watch = unsafe { handle(observation)? }.clone();
        watch.read().map(Handle::new)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_set(
    component: *const Handle<Instance>,
    name: Bytes,
    value: *const Handle<Value>,
) -> i32 {
    ffi(-1, || {
        let (component, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        component
            .set(name, unsafe { handle(value)? }.clone())
            .map_err(|e| e.to_string())?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_invoke(
    component: *const Handle<Instance>,
    name: Bytes,
    values: *const *const Handle<Value>,
    count: usize,
    out: *mut *mut Handle<Value>,
) -> i32 {
    ffi(-1, || {
        unsafe { write(out, ptr::null_mut())? };
        let (component, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        let args = unsafe { arguments(values, count)? };
        let result = component.invoke(name, &args).map_err(|e| e.to_string())?;
        unsafe { write(out, result.map_or(ptr::null_mut(), Handle::new)) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_check_events(component: *const Handle<Instance>) -> i32 {
    ffi(-1, || {
        let component = unsafe { handle(component)? };
        component
            .take_error()
            .map_or(Ok(0), |error| Err(error.to_string()))
    })
}

fn host_handler(handler: Handler, context: Rc<Context>) -> xrack_interpreter::Callback {
    Rc::new(move |args| {
        let borrowed: Vec<_> = args
            .iter()
            .cloned()
            .map(|value| Handle {
                owner: thread::current().id(),
                value,
            })
            .collect();
        let pointers: Vec<_> = borrowed.iter().map(ptr::from_ref).collect();
        let mut out = ptr::null_mut();
        let status = handler(context.user, pointers.as_ptr(), pointers.len(), &mut out);
        let out = if out.is_null() {
            None
        } else {
            Some(unsafe { Box::from_raw(out) }.value)
        };
        if status == 0 {
            Ok(out)
        } else {
            Err(ERROR.with_borrow(|message| message.to_string_lossy().into_owned()))
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_on(
    component: *const Handle<Instance>,
    name: Bytes,
    handler: Handler,
    user: *mut c_void,
    release: DropFn,
) -> i32 {
    let context = Rc::new(Context { user, release });
    ffi(-1, || {
        let (component, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        component
            .on(name, host_handler(handler, context))
            .map_err(|e| e.to_string())?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_connect(
    component: *const Handle<Instance>,
    name: Bytes,
    handler: Handler,
    user: *mut c_void,
    release: DropFn,
) -> *mut Handle<xrack_runtime::Connection> {
    let context = Rc::new(Context { user, release });
    ffi(ptr::null_mut(), || {
        let (component, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        component
            .connect_host(name, host_handler(handler, context))
            .map(Handle::new)
            .map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_connection_active(
    connection: *const Handle<xrack_runtime::Connection>,
) -> i32 {
    ffi(0, || {
        Ok(i32::from(unsafe { handle(connection)? }.is_connected()))
    })
}

drop_handle!(xrack_disconnect, xrack_runtime::Connection);

#[unsafe(no_mangle)]
pub extern "C" fn xrack_post(job: JobFn, user: *mut c_void, release: DropFn) -> i32 {
    let posted = Posted(Context { user, release }, job);
    ffi(-1, || {
        match xrack_runtime::invoke_from_event_loop(move || posted.call()) {
            Ok(()) => Ok(0),
            Err(xrack_runtime::EventLoopError::QueueFull) => {
                error(xrack_runtime::EventLoopError::QueueFull.to_string());
                Ok(1)
            }
            Err(error) => Err(error.to_string()),
        }
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_copy_opened_documents(
    urls: *const *const c_void,
    count: usize,
    max_total_bytes: u64,
) -> *mut xrack_platform_winit::OpenedDocuments {
    ffi(ptr::null_mut(), || {
        let urls = unsafe { array(urls, count)? };
        let batch =
            unsafe { xrack_platform_winit::copy_ios_opened_documents(urls, max_total_bytes)? };
        Ok(Box::into_raw(Box::new(batch)))
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_count(
    batch: *const xrack_platform_winit::OpenedDocuments,
) -> usize {
    unsafe { batch.as_ref() }.map_or(0, |batch| batch.paths().len())
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_path(
    batch: *const xrack_platform_winit::OpenedDocuments,
    index: usize,
    out: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let batch = unsafe { batch.as_ref() }.ok_or("Expected a document batch.")?;
        let path = batch
            .paths()
            .get(index)
            .and_then(|path| path.to_str())
            .ok_or("The document path is missing or not UTF-8.")?;
        let output = unsafe { out.as_mut() }.ok_or("Expected a document path output.")?;
        *output = Bytes {
            data: path.as_ptr(),
            size: path.len(),
        };
        Ok(0)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_drop(batch: *mut xrack_platform_winit::OpenedDocuments) {
    ffi((), || {
        if !batch.is_null() {
            drop(unsafe { Box::from_raw(batch) });
        }
        Ok(())
    });
}
