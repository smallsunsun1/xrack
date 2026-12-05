//! The WebView2 Win32 COM interfaces used by XRack. Method indices are from
//! the original, unversioned interfaces in Microsoft's WebView2 SDK.
use super::{Bridge, Origin, pixel_bounds};
use crate::Window;
use std::{
    cell::RefCell,
    ffi::{OsStr, c_void},
    os::windows::ffi::OsStrExt,
    ptr::{NonNull, null, null_mut},
    rc::{Rc, Weak},
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        },
    },
    core::GUID,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use xrack_layout::Rect;

type Raw = *mut c_void;
type Hr = i32;
type Loader = unsafe extern "system" fn(*const u16, *const u16, Raw, Raw) -> Hr;

const S_OK: Hr = 0;
const E_NOINTERFACE: Hr = 0x80004002u32 as i32;
const E_POINTER: Hr = 0x80004003u32 as i32;
const IUNKNOWN: u128 = 0x00000000_0000_0000_c000_000000000046;
const ENVIRONMENT_HANDLER: u128 = 0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d;
const CONTROLLER_HANDLER: u128 = 0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c;
const MESSAGE_HANDLER: u128 = 0x57213f19_00e6_49fa_8e07_898ea01ecbd2;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Raw, apartment: u32) -> Hr;
    fn CoUninitialize();
    fn CoTaskMemFree(memory: Raw);
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

thread_local! {
    static APARTMENT: RefCell<Option<Apartment>> = const { RefCell::new(None) };
}

fn initialize_apartment() -> Result<(), String> {
    APARTMENT.with(|apartment| {
        let mut apartment = apartment.borrow_mut();
        if apartment.is_none() {
            check(
                unsafe { CoInitializeEx(null_mut(), 2) },
                "initialize the WebView2 UI apartment",
            )?;
            *apartment = Some(Apartment);
        }
        Ok(())
    })
}

fn loader() -> Result<Loader, String> {
    static LOADER: OnceLock<Result<Loader, String>> = OnceLock::new();
    LOADER
        .get_or_init(|| {
            // Search only trusted loader locations. Winit may be started with an
            // unrelated current working directory.
            let name = wide(OsStr::new("WebView2Loader.dll"));
            let library = unsafe {
                LoadLibraryExW(
                    name.as_ptr(),
                    null_mut(),
                    LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if library.is_null() {
                return Err(
                    "WebView2Loader.dll is required beside the executable or in System32".into(),
                );
            }
            let symbol = unsafe {
                GetProcAddress(
                    library,
                    c"CreateCoreWebView2EnvironmentWithOptions".as_ptr().cast(),
                )
            }
            .ok_or("WebView2Loader.dll does not provide the environment API")?;
            // Keep the library loaded while asynchronous WebView2 callbacks exist.
            Ok(unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Loader>(symbol)
            })
        })
        .as_ref()
        .copied()
        .map_err(Clone::clone)
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn check(status: Hr, operation: &str) -> Result<(), String> {
    if status < 0 {
        Err(format!(
            "WebView2 could not {operation} (HRESULT 0x{:08x})",
            status as u32
        ))
    } else {
        Ok(())
    }
}

// Each slot below is fixed by the SDK's COM interface. The caller supplies its
// exact signature, including the interface pointer as the first parameter.
macro_rules! method {
    ($object:expr, $slot:expr, $signature:ty) => {{
        let table = *($object).cast::<*const Raw>();
        std::mem::transmute::<Raw, $signature>(*table.add($slot))
    }};
}

struct Com(NonNull<c_void>);

impl Com {
    fn returned(pointer: Raw) -> Result<Self, String> {
        NonNull::new(pointer)
            .map(Self)
            .ok_or("WebView2 returned an empty COM interface".into())
    }

    unsafe fn retain(pointer: Raw) -> Result<Self, String> {
        let owned = Self::returned(pointer)?;
        unsafe { method!(pointer, 1, unsafe extern "system" fn(Raw) -> u32)(pointer) };
        Ok(owned)
    }

    fn raw(&self) -> Raw {
        self.0.as_ptr()
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { method!(self.raw(), 2, unsafe extern "system" fn(Raw) -> u32)(self.raw()) };
    }
}

struct Controller {
    controller: Com,
    web: Com,
    messages: Option<i64>,
}

impl Controller {
    fn setup(controller: Com, bridge: &Bridge) -> Result<Self, String> {
        let mut web = null_mut();
        let pointer = controller.raw();
        unsafe {
            let core_webview = method!(pointer, 25, unsafe extern "system" fn(Raw, *mut Raw) -> Hr);
            let result = check(core_webview(pointer, &mut web), "get the browser");
            if let Err(error) = result {
                method!(pointer, 24, unsafe extern "system" fn(Raw) -> Hr)(pointer);
                return Err(error);
            }
        }
        let mut result = Self {
            controller,
            web: Com::returned(web)?,
            messages: None,
        };
        let web = result.web.raw();
        let mut settings = null_mut();
        unsafe {
            let get_settings = method!(web, 3, unsafe extern "system" fn(Raw, *mut Raw) -> Hr);
            check(get_settings(web, &mut settings), "get browser settings")?;
            let settings = Com::returned(settings)?;
            let raw = settings.raw();
            let messages = i32::from(bridge.origin().is_some());
            check(
                method!(raw, 6, unsafe extern "system" fn(Raw, i32) -> Hr)(raw, messages),
                "configure web messages",
            )?;
            // XRack exposes a text bridge, so the page has no host objects.
            check(
                method!(raw, 16, unsafe extern "system" fn(Raw, i32) -> Hr)(raw, 0),
                "disable host objects",
            )?;
            if messages != 0 {
                let handler = Handler::new(HandlerKind::Message(bridge.clone()));
                let mut token = 0;
                let subscribe =
                    method!(web, 34, unsafe extern "system" fn(Raw, Raw, *mut i64) -> Hr);
                check(
                    subscribe(web, handler.raw(), &mut token),
                    "register web message handler",
                )?;
                result.messages = Some(token);
            }
        }
        result.place(None)?;
        Ok(result)
    }

    fn place(&self, frame: Option<[i32; 4]>) -> Result<(), String> {
        let raw = self.controller.raw();
        unsafe {
            if let Some([x, y, width, height]) = frame {
                let bounds = RECT {
                    left: x,
                    top: y,
                    right: x.saturating_add(width),
                    bottom: y.saturating_add(height),
                };
                check(
                    method!(raw, 6, unsafe extern "system" fn(Raw, RECT) -> Hr)(raw, bounds),
                    "resize the browser",
                )?;
            }
            check(
                method!(raw, 4, unsafe extern "system" fn(Raw, i32) -> Hr)(
                    raw,
                    i32::from(frame.is_some()),
                ),
                "set browser visibility",
            )
        }
    }

    fn navigate(&self, url: &str) -> Result<(), String> {
        let url = wide(OsStr::new(url));
        let raw = self.web.raw();
        check(
            unsafe {
                method!(raw, 5, unsafe extern "system" fn(Raw, *const u16) -> Hr)(raw, url.as_ptr())
            },
            "start navigation",
        )
    }

    fn evaluate(&self, script: &str) -> Result<(), String> {
        let script = wide(OsStr::new(script));
        let raw = self.web.raw();
        check(
            unsafe {
                method!(
                    raw,
                    29,
                    unsafe extern "system" fn(Raw, *const u16, Raw) -> Hr
                )(raw, script.as_ptr(), null_mut())
            },
            "execute the message event",
        )
    }

    fn parent_moved(&self) {
        let raw = self.controller.raw();
        unsafe { method!(raw, 23, unsafe extern "system" fn(Raw) -> Hr)(raw) };
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            if let Some(token) = self.messages.take() {
                let raw = self.web.raw();
                method!(raw, 35, unsafe extern "system" fn(Raw, i64) -> Hr)(raw, token);
            }
            let raw = self.controller.raw();
            method!(raw, 24, unsafe extern "system" fn(Raw) -> Hr)(raw);
        }
    }
}

struct Opening {
    parent: HWND,
    url: String,
    frame: Option<[i32; 4]>,
    bridge: Bridge,
    controller: Option<Controller>,
}

pub(super) struct NativeView(Rc<RefCell<Opening>>);

impl NativeView {
    pub(super) fn new(window: &Window, url: &str, bridge: Bridge) -> Result<Self, String> {
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("WebView2 requires a Win32 window handle".into());
        };
        initialize_apartment()?;
        let open = loader()?;
        let app = std::env::current_exe().map_err(|e| e.to_string())?;
        let name = app
            .file_stem()
            .ok_or("cannot identify the Windows application")?;
        let profile = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?;
        let profile = std::path::PathBuf::from(profile)
            .join("XRack")
            .join(name)
            .join("WebView2");
        let profile = wide(profile.as_os_str());
        let state = Rc::new(RefCell::new(Opening {
            parent: handle.hwnd.get() as HWND,
            url: url.to_owned(),
            frame: None,
            bridge,
            controller: None,
        }));
        let callback = Handler::new(HandlerKind::Environment(Rc::downgrade(&state)));
        check(
            unsafe { open(null(), profile.as_ptr(), null_mut(), callback.raw()) },
            "initialize the runtime",
        )?;
        Ok(Self(state))
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), String> {
        let mut state = self.0.borrow_mut();
        if let Some(controller) = &state.controller {
            controller.navigate(url)?;
        }
        url.clone_into(&mut state.url);
        Ok(())
    }

    pub(super) fn evaluate(&self, script: &str) -> Result<(), String> {
        self.0
            .borrow()
            .controller
            .as_ref()
            .ok_or("WebView2 is still starting")?
            .evaluate(script)
    }

    pub(super) fn place(&mut self, bounds: Option<Rect>, scale: f64) -> Result<bool, String> {
        let frame = bounds.map(|bounds| pixel_bounds(bounds, scale));
        let mut state = self.0.borrow_mut();
        if frame != state.frame {
            if let Some(controller) = &state.controller {
                controller.place(frame)?;
            }
            state.frame = frame;
        }
        Ok(frame.is_some() && state.controller.is_some())
    }

    pub(super) fn parent_moved(&self) {
        if let Some(controller) = &self.0.borrow().controller {
            controller.parent_moved();
        }
    }
}

enum HandlerKind {
    Environment(Weak<RefCell<Opening>>),
    Controller(Weak<RefCell<Opening>>),
    Message(Bridge),
}

#[repr(C)]
struct Handler {
    vtable: *const c_void,
    references: AtomicU32,
    kind: HandlerKind,
}

#[repr(C)]
struct HandlerVTable<T> {
    query: unsafe extern "system" fn(*mut Handler, *const GUID, *mut Raw) -> Hr,
    add_ref: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
    invoke: T,
}

type Completion = unsafe extern "system" fn(*mut Handler, Hr, Raw) -> Hr;
type MessageEvent = unsafe extern "system" fn(*mut Handler, Raw, Raw) -> Hr;

static COMPLETION: HandlerVTable<Completion> = HandlerVTable {
    query,
    add_ref,
    release,
    invoke: complete,
};
static MESSAGE: HandlerVTable<MessageEvent> = HandlerVTable {
    query,
    add_ref,
    release,
    invoke: receive,
};

impl Handler {
    fn new(kind: HandlerKind) -> Com {
        let table = match kind {
            HandlerKind::Message(_) => std::ptr::from_ref(&MESSAGE).cast(),
            _ => std::ptr::from_ref(&COMPLETION).cast(),
        };
        let boxed = Box::new(Self {
            vtable: table,
            references: AtomicU32::new(1),
            kind,
        });
        Com(NonNull::from(Box::leak(boxed)).cast())
    }
}

unsafe extern "system" fn query(this: *mut Handler, iid: *const GUID, result: *mut Raw) -> Hr {
    if iid.is_null() || result.is_null() {
        return E_POINTER;
    }
    let expected = match unsafe { &(*this).kind } {
        HandlerKind::Environment(_) => ENVIRONMENT_HANDLER,
        HandlerKind::Controller(_) => CONTROLLER_HANDLER,
        HandlerKind::Message(_) => MESSAGE_HANDLER,
    };
    let key = unsafe { &*iid };
    let matches = |value| {
        let guid = GUID::from_u128(value);
        key.data1 == guid.data1
            && key.data2 == guid.data2
            && key.data3 == guid.data3
            && key.data4 == guid.data4
    };
    unsafe {
        *result = null_mut();
        if !matches(expected) && !matches(IUNKNOWN) {
            return E_NOINTERFACE;
        }
        add_ref(this);
        *result = this.cast();
    }
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut Handler) -> u32 {
    unsafe { (*this).references.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut Handler) -> u32 {
    let remaining = unsafe { (*this).references.fetch_sub(1, Ordering::AcqRel) - 1 };
    if remaining == 0 {
        unsafe { drop(Box::from_raw(this)) };
    }
    remaining
}

unsafe extern "system" fn complete(this: *mut Handler, status: Hr, value: Raw) -> Hr {
    match unsafe { &(*this).kind } {
        HandlerKind::Environment(state) => {
            if let Some(state) = state.upgrade() {
                let state_data = state.borrow();
                let parent = state_data.parent;
                let bridge = state_data.bridge.clone();
                drop(state_data);
                let result = check(status, "create the browsing environment").and_then(|()| {
                    let environment =
                        NonNull::new(value).ok_or("WebView2 browsing environment is missing")?;
                    let callback = Handler::new(HandlerKind::Controller(Rc::downgrade(&state)));
                    let raw = environment.as_ptr();
                    let create =
                        unsafe { method!(raw, 3, unsafe extern "system" fn(Raw, HWND, Raw) -> Hr) };
                    check(
                        unsafe { create(raw, parent, callback.raw()) },
                        "create the child browser",
                    )
                });
                if let Err(error) = result {
                    bridge.fail(error);
                }
            }
        }
        HandlerKind::Controller(state) => {
            if let Some(state) = state.upgrade() {
                let mut state = state.borrow_mut();
                let result = check(status, "create the child browser").and_then(|()| {
                    let controller =
                        Controller::setup(unsafe { Com::retain(value) }?, &state.bridge)?;
                    controller.place(state.frame)?;
                    controller.navigate(&state.url)?;
                    Ok(controller)
                });
                match result {
                    Ok(controller) => {
                        state.controller = Some(controller);
                        state.bridge.mounted();
                        let mut port = state.bridge.state();
                        port.visible = state.frame.is_some();
                    }
                    Err(error) => state.bridge.fail(error),
                }
            } else if status >= 0 && !value.is_null() {
                unsafe { method!(value, 24, unsafe extern "system" fn(Raw) -> Hr)(value) };
            }
        }
        HandlerKind::Message(_) => {}
    }
    S_OK
}

unsafe extern "system" fn receive(this: *mut Handler, _: Raw, args: Raw) -> Hr {
    let HandlerKind::Message(bridge) = (unsafe { &(*this).kind }) else {
        return S_OK;
    };
    if !args.is_null()
        && let Some(origin) = read_string(args, 3).and_then(|source| Origin::parse(&source).ok())
        && bridge.origin() == Some(&origin)
        && let Some(text) = read_string(args, 5)
    {
        bridge.receive(&origin, text);
    }
    S_OK
}

fn read_string(args: Raw, slot: usize) -> Option<String> {
    let mut value = null_mut();
    let status = unsafe {
        method!(
            args,
            slot,
            unsafe extern "system" fn(Raw, *mut *mut u16) -> Hr
        )(args, &mut value)
    };
    if status < 0 || value.is_null() {
        return None;
    }
    let mut len = 0;
    // WebView2 returns a CoTaskMem-allocated, NUL-terminated UTF-16 string.
    let text = unsafe {
        while len <= super::MAX_MESSAGE_BYTES && *value.add(len) != 0 {
            len += 1;
        }
        let text = (len <= super::MAX_MESSAGE_BYTES)
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(value, len)));
        CoTaskMemFree(value.cast());
        text
    };
    text
}
