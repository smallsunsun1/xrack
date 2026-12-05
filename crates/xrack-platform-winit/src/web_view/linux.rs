//! GTK 3 / WebKitGTK child windows hosted by winit's X11 backend.
use super::{Bridge, js_string, pixel_bounds};
use crate::Window;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_ulong, c_void},
    ptr::{NonNull, null, null_mut},
    sync::OnceLock,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use xrack_layout::Rect;

type Object = *mut c_void;
type Callback = Option<unsafe extern "C" fn()>;
type Destroy = Option<unsafe extern "C" fn(Object, Object)>;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, mode: c_int) -> Object;
    fn dlsym(handle: Object, symbol: *const c_char) -> Object;
}

// The symbols below are the stable GTK 3 and WebKitGTK 4.x C APIs. The
// libraries stay loaded for the process lifetime, including signal callbacks.
macro_rules! native_api {
    ($($name:ident: unsafe extern "C" fn($($arg:ty),*) $(-> $ret:ty)?),* $(,)?) => {
        #[allow(non_snake_case)]
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?),* }

        impl Api {
            fn load() -> Result<Self, String> {
                let library = [c"libwebkit2gtk-4.1.so.0", c"libwebkit2gtk-4.0.so.37"]
                    .into_iter().find_map(|name| NonNull::new(unsafe { dlopen(name.as_ptr(), 2) }))
                    .ok_or("Install WebKitGTK 4.1 and GTK 3 to use XRack WebView on Linux")?;
                Ok(Self {
                    $($name: {
                        let symbol = unsafe { dlsym(library.as_ptr(), concat!(stringify!($name), "\0").as_ptr().cast()) };
                        if symbol.is_null() {
                            return Err(concat!("GTK WebView library is missing ", stringify!($name)).into());
                        }
                        unsafe { std::mem::transmute::<Object, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(symbol) }
                    }),*
                })
            }
        }
    };
}

native_api! {
    gtk_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    gtk_window_new: unsafe extern "C" fn(c_int) -> Object,
    gtk_window_set_decorated: unsafe extern "C" fn(Object, c_int),
    gtk_window_resize: unsafe extern "C" fn(Object, c_int, c_int),
    gtk_container_add: unsafe extern "C" fn(Object, Object),
    gtk_widget_get_display: unsafe extern "C" fn(Object) -> Object,
    gtk_widget_get_window: unsafe extern "C" fn(Object) -> Object,
    gtk_widget_get_scale_factor: unsafe extern "C" fn(Object) -> c_int,
    gtk_widget_grab_focus: unsafe extern "C" fn(Object),
    gtk_widget_realize: unsafe extern "C" fn(Object),
    gtk_widget_show_all: unsafe extern "C" fn(Object),
    gtk_widget_hide: unsafe extern "C" fn(Object),
    gtk_widget_destroy: unsafe extern "C" fn(Object),
    gtk_events_pending: unsafe extern "C" fn() -> c_int,
    gtk_main_iteration_do: unsafe extern "C" fn(c_int) -> c_int,
    gdk_x11_display_get_type: unsafe extern "C" fn() -> usize,
    gdk_x11_display_get_xdisplay: unsafe extern "C" fn(Object) -> Object,
    gdk_x11_window_get_xid: unsafe extern "C" fn(Object) -> c_ulong,
    g_type_check_instance_is_a: unsafe extern "C" fn(Object, usize) -> c_int,
    g_signal_connect_data: unsafe extern "C" fn(Object, *const c_char, Callback, Object, Destroy, c_int) -> c_ulong,
    g_object_unref: unsafe extern "C" fn(Object),
    g_free: unsafe extern "C" fn(Object),
    XReparentWindow: unsafe extern "C" fn(Object, c_ulong, c_ulong, c_int, c_int) -> c_int,
    XMoveResizeWindow: unsafe extern "C" fn(Object, c_ulong, c_int, c_int, u32, u32) -> c_int,
    XSetInputFocus: unsafe extern "C" fn(Object, c_ulong, c_int, c_ulong) -> c_int,
    XFlush: unsafe extern "C" fn(Object) -> c_int,
    webkit_web_context_new_ephemeral: unsafe extern "C" fn() -> Object,
    webkit_web_view_new_with_context: unsafe extern "C" fn(Object) -> Object,
    webkit_web_view_get_user_content_manager: unsafe extern "C" fn(Object) -> Object,
    webkit_web_view_load_uri: unsafe extern "C" fn(Object, *const c_char),
    webkit_web_view_run_javascript: unsafe extern "C" fn(Object, *const c_char, Object, Callback, Object),
    webkit_web_view_stop_loading: unsafe extern "C" fn(Object),
    webkit_user_content_manager_register_script_message_handler_in_world: unsafe extern "C" fn(Object, *const c_char, *const c_char) -> c_int,
    webkit_user_content_manager_add_script: unsafe extern "C" fn(Object, Object),
    webkit_user_script_new: unsafe extern "C" fn(*const c_char, c_int, c_int, *const *const c_char, *const *const c_char) -> Object,
    webkit_user_script_new_for_world: unsafe extern "C" fn(*const c_char, c_int, c_int, *const c_char, *const *const c_char, *const *const c_char) -> Object,
    webkit_user_script_unref: unsafe extern "C" fn(Object),
    webkit_javascript_result_get_js_value: unsafe extern "C" fn(Object) -> Object,
    jsc_value_is_string: unsafe extern "C" fn(Object) -> c_int,
    jsc_value_to_string: unsafe extern "C" fn(Object) -> *mut c_char,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();
const WORLD: &CStr = c"XRackHost";
const PORT: &CStr = c"xrack";

pub(super) struct NativeView {
    api: &'static Api,
    container: NonNull<c_void>,
    web: NonNull<c_void>,
    display: Object,
    xid: c_ulong,
    placement: Option<[i32; 4]>,
}

impl NativeView {
    pub(super) fn new(window: &Window, url: &str, bridge: Bridge) -> Result<Self, String> {
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let parent = match handle.as_raw() {
            RawWindowHandle::Xlib(handle) => handle.window,
            RawWindowHandle::Xcb(handle) => c_ulong::from(handle.window.get()),
            _ => return Err("XRack WebView requires an X11 window on Linux".into()),
        };
        let api = API.get_or_init(Api::load).as_ref().map_err(Clone::clone)?;
        // All GTK and X11 calls run on the desktop event loop thread.
        unsafe {
            if (api.gtk_init_check)(null_mut(), null_mut()) == 0 {
                return Err("GTK could not open the X11 display".into());
            }
            let container =
                NonNull::new((api.gtk_window_new)(0)).ok_or("GTK window allocation failed")?;
            let display = (api.gtk_widget_get_display)(container.as_ptr());
            if display.is_null()
                || (api.g_type_check_instance_is_a)(display, (api.gdk_x11_display_get_type)()) == 0
            {
                (api.gtk_widget_destroy)(container.as_ptr());
                return Err(
                    "GTK WebView requires X11; GTK selected another display backend".into(),
                );
            }
            let display = (api.gdk_x11_display_get_xdisplay)(display);
            let context = (api.webkit_web_context_new_ephemeral)();
            if context.is_null() {
                (api.gtk_widget_destroy)(container.as_ptr());
                return Err("WebKitGTK could not create a private browsing context".into());
            }
            let web = NonNull::new((api.webkit_web_view_new_with_context)(context));
            (api.g_object_unref)(context);
            let Some(web) = web else {
                (api.gtk_widget_destroy)(container.as_ptr());
                return Err("WebKitGTK could not create a web view".into());
            };
            (api.gtk_window_set_decorated)(container.as_ptr(), 0);
            (api.gtk_container_add)(container.as_ptr(), web.as_ptr());
            (api.gtk_widget_realize)(container.as_ptr());
            let native = (api.gtk_widget_get_window)(container.as_ptr());
            if native.is_null() || display.is_null() {
                (api.gtk_widget_destroy)(container.as_ptr());
                return Err("GTK did not realize an X11 child window".into());
            }
            let xid = (api.gdk_x11_window_get_xid)(native);
            (api.XReparentWindow)(display, xid, parent, 0, 0);
            let view = Self {
                api,
                container,
                web,
                display,
                xid,
                placement: None,
            };
            view.install_focus();
            if bridge.origin().is_some() {
                view.install_bridge(bridge.clone())?;
            }
            view.navigate(url)?;
            bridge.mounted();
            Ok(view)
        }
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), String> {
        let url = CString::new(url).map_err(|e| e.to_string())?;
        unsafe { (self.api.webkit_web_view_load_uri)(self.web.as_ptr(), url.as_ptr()) };
        Ok(())
    }

    pub(super) fn evaluate(&self, script: &str) -> Result<(), String> {
        let script = CString::new(script).map_err(|e| e.to_string())?;
        unsafe {
            (self.api.webkit_web_view_run_javascript)(
                self.web.as_ptr(),
                script.as_ptr(),
                null_mut(),
                None,
                null_mut(),
            )
        };
        Ok(())
    }

    pub(super) fn place(&mut self, bounds: Option<Rect>, scale: f64) -> Result<bool, String> {
        let placement = bounds.map(|bounds| pixel_bounds(bounds, scale));
        if self.placement != placement {
            let api = self.api;
            unsafe {
                if let Some([x, y, width, height]) = placement {
                    let gtk_scale =
                        (api.gtk_widget_get_scale_factor)(self.container.as_ptr()).max(1);
                    (api.gtk_window_resize)(
                        self.container.as_ptr(),
                        (width as u32).div_ceil(gtk_scale as u32) as i32,
                        (height as u32).div_ceil(gtk_scale as u32) as i32,
                    );
                    (api.gtk_widget_show_all)(self.container.as_ptr());
                    (api.XMoveResizeWindow)(
                        self.display,
                        self.xid,
                        x,
                        y,
                        width as u32,
                        height as u32,
                    );
                } else {
                    (api.gtk_widget_hide)(self.container.as_ptr());
                }
                (api.XFlush)(self.display);
            }
            self.placement = placement;
        }
        Ok(placement.is_some())
    }

    pub(super) fn pump(&self) {
        // Bound the work so a busy page cannot monopolize winit.
        for _ in 0..32 {
            if unsafe { (self.api.gtk_events_pending)() } == 0 {
                break;
            }
            unsafe { (self.api.gtk_main_iteration_do)(0) };
        }
    }

    fn install_focus(&self) {
        let focus = Box::new(Focus {
            api: self.api,
            display: self.display,
            xid: self.xid,
        });
        // This signature matches GtkWidget::button-press-event. The signal
        // owns its context until the web widget is finalized.
        let callback: Callback = Some(unsafe {
            std::mem::transmute::<
                unsafe extern "C" fn(Object, Object, *mut Focus) -> c_int,
                unsafe extern "C" fn(),
            >(focus_web_view)
        });
        unsafe {
            (self.api.g_signal_connect_data)(
                self.web.as_ptr(),
                c"button-press-event".as_ptr(),
                callback,
                Box::into_raw(focus).cast(),
                Some(destroy_signal_data::<Focus>),
                0,
            )
        };
    }

    fn install_bridge(&self, bridge: Bridge) -> Result<(), String> {
        let origin = bridge.origin().ok_or("WebView messages are disabled")?;
        let origin = js_string(&origin.url());
        let internal = CString::new(format!(
            "if (window === window.top && location.origin === {origin}) window.addEventListener('xrack-to-host', event => {{
                if (typeof event.detail === 'string' && location.origin === {origin}) window.webkit.messageHandlers.xrack.postMessage(event.detail);
            }});"
        )).map_err(|e| e.to_string())?;
        let public = CString::new(format!(
            "if (window === window.top && location.origin === {origin}) window.xrackPostMessage = text => {{
                if (typeof text === 'string') window.dispatchEvent(new CustomEvent('xrack-to-host', {{detail: text}}));
            }};"
        )).map_err(|e| e.to_string())?;
        let api = self.api;
        unsafe {
            let manager = (api.webkit_web_view_get_user_content_manager)(self.web.as_ptr());
            if manager.is_null() {
                return Err("WebKitGTK user content manager is unavailable".into());
            }
            let data = Box::new(Message { api, bridge });
            let callback: Callback = Some(std::mem::transmute::<
                unsafe extern "C" fn(Object, Object, *mut Message),
                unsafe extern "C" fn(),
            >(receive_message));
            (api.g_signal_connect_data)(
                manager,
                c"script-message-received::xrack".as_ptr(),
                callback,
                Box::into_raw(data).cast(),
                Some(destroy_signal_data::<Message>),
                0,
            );
            if (api.webkit_user_content_manager_register_script_message_handler_in_world)(
                manager,
                PORT.as_ptr(),
                WORLD.as_ptr(),
            ) == 0
            {
                return Err("WebKitGTK could not install its message handler".into());
            }
            // 1 selects the top frame and 0 injects at document start.
            let internal = (api.webkit_user_script_new_for_world)(
                internal.as_ptr(),
                1,
                0,
                WORLD.as_ptr(),
                null(),
                null(),
            );
            (api.webkit_user_content_manager_add_script)(manager, internal);
            (api.webkit_user_script_unref)(internal);
            let public = (api.webkit_user_script_new)(public.as_ptr(), 1, 0, null(), null());
            (api.webkit_user_content_manager_add_script)(manager, public);
            (api.webkit_user_script_unref)(public);
        }
        Ok(())
    }
}

impl Drop for NativeView {
    fn drop(&mut self) {
        unsafe {
            (self.api.webkit_web_view_stop_loading)(self.web.as_ptr());
            (self.api.gtk_widget_destroy)(self.container.as_ptr());
        }
    }
}

struct Focus {
    api: &'static Api,
    display: Object,
    xid: c_ulong,
}

unsafe extern "C" fn focus_web_view(widget: Object, _: Object, focus: *mut Focus) -> c_int {
    let focus = unsafe { &*focus };
    unsafe {
        (focus.api.XSetInputFocus)(focus.display, focus.xid, 2, 0);
        (focus.api.gtk_widget_grab_focus)(widget);
    }
    0
}

struct Message {
    api: &'static Api,
    bridge: Bridge,
}

unsafe extern "C" fn receive_message(_: Object, result: Object, data: *mut Message) {
    let Message { api, bridge } = unsafe { &*data };
    unsafe {
        let value = (api.webkit_javascript_result_get_js_value)(result);
        if value.is_null() || (api.jsc_value_is_string)(value) == 0 {
            return;
        }
        let string = (api.jsc_value_to_string)(value);
        if string.is_null() {
            return;
        }
        if let Some(origin) = bridge.origin() {
            let text = CStr::from_ptr(string).to_string_lossy().into_owned();
            bridge.receive(origin, text);
        }
        (api.g_free)(string.cast());
    }
}

unsafe extern "C" fn destroy_signal_data<T>(data: Object, _: Object) {
    unsafe { drop(Box::from_raw(data.cast::<T>())) };
}
