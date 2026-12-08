use super::{Bridge, Origin};
use crate::Window;
#[cfg(target_os = "ios")]
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id as send_owned, mutability::MainThreadOnly,
};
#[cfg(target_os = "macos")]
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send as send_owned};
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::{AnyClass, AnyObject, Bool, NSObject},
};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSView;
#[cfg(target_os = "ios")]
use objc2_foundation::{CGPoint as NSPoint, CGRect as NSRect, CGSize as NSSize, MainThreadMarker};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_foundation::{NSString, NSURL};
#[cfg(target_os = "ios")]
use objc2_ui_kit::UIView as NSView;
use xrack_layout::Rect;

fn webkit_class(name: &str) -> Option<&'static AnyClass> {
    #[cfg(target_os = "macos")]
    return std::ffi::CString::new(name)
        .ok()
        .and_then(|name| AnyClass::get(&name));
    #[cfg(target_os = "ios")]
    AnyClass::get(name)
}

fn parse_url(string: &str) -> Result<Retained<NSURL>, String> {
    let string = NSString::from_str(string);
    #[cfg(target_os = "macos")]
    let url = NSURL::URLWithString(&string);
    #[cfg(target_os = "ios")]
    // The string remains live while Foundation parses it.
    let url = unsafe { NSURL::URLWithString(&string) };
    let url = url.ok_or("invalid WebView URL")?;
    Ok(url)
}

#[cfg(target_os = "macos")]
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XRackWebViewMessageTarget"]
    #[ivars = Bridge]
    struct MessageTarget;

    impl MessageTarget {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn receive(&self, _: &AnyObject, message: &AnyObject) {
            receive(self.ivars(), message);
        }
    }
);

#[cfg(target_os = "ios")]
declare_class!(
    struct MessageTarget;

    unsafe impl ClassType for MessageTarget {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackWebViewMessageTarget";
    }

    impl DeclaredClass for MessageTarget { type Ivars = Bridge; }

    unsafe impl MessageTarget {
        #[method(userContentController:didReceiveScriptMessage:)]
        fn receive(&self, _: &AnyObject, message: &AnyObject) {
            receive(self.ivars(), message);
        }
    }
);

fn receive(bridge: &Bridge, message: &AnyObject) {
    if let Some((origin, text)) = message_parts(message) {
        bridge.receive(&origin, text);
    }
}

fn message_parts(message: &AnyObject) -> Option<(Origin, String)> {
    // WKScriptMessage exposes its main-frame flag, security origin and body.
    unsafe {
        let frame: Retained<AnyObject> = send_owned![message, frameInfo];
        let main: Bool = msg_send![&*frame, isMainFrame];
        if !main.as_bool() {
            return None;
        }
        let source: Retained<AnyObject> = send_owned![&*frame, securityOrigin];
        let scheme: Retained<NSString> = send_owned![&*source, protocol];
        let host: Retained<NSString> = send_owned![&*source, host];
        let port: isize = msg_send![&*source, port];
        let origin = Origin::new(
            scheme.to_string(),
            host.to_string(),
            u16::try_from(port).ok()?,
        )?;
        let body: Retained<AnyObject> = send_owned![message, body];
        let is_string: Bool = msg_send![&*body, isKindOfClass: class!(NSString)];
        if !is_string.as_bool() {
            return None;
        }
        let string = &*Retained::as_ptr(&body).cast::<NSString>();
        let length: usize = msg_send![string, length];
        (length <= super::MAX_MESSAGE_BYTES).then(|| (origin, string.to_string()))
    }
}

pub(super) struct NativeView {
    parent: Weak<NSView>,
    view: Retained<AnyObject>,
    controller: Retained<AnyObject>,
    has_messages: bool,
    frame: Option<NSRect>,
}

#[cfg(target_os = "ios")]
#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_WKWebView"]
    static WK_WEB_VIEW: u8;
}

#[cfg(target_os = "ios")]
fn webkit() -> Result<&'static AnyClass, String> {
    // An actual class reference makes the iOS executable load WebKit even
    // when none of the other UIKit code uses it.
    Ok(unsafe { &*(&raw const WK_WEB_VIEW).cast::<AnyClass>() })
}

#[cfg(target_os = "macos")]
fn webkit() -> Result<&'static AnyClass, String> {
    if let Some(view) = webkit_class("WKWebView") {
        return Ok(view);
    }
    let path = NSString::from_str("/System/Library/Frameworks/WebKit.framework");
    // Load the system framework on demand so non-WebView applications
    // need no WebKit linker settings.
    let bundle: Option<Retained<AnyObject>> =
        unsafe { send_owned![class!(NSBundle), bundleWithPath: &*path] };
    if let Some(bundle) = bundle {
        let _: Bool = unsafe { msg_send![&*bundle, load] };
    }
    webkit_class("WKWebView").ok_or_else(|| "unable to load the system WebKit framework".into())
}

impl NativeView {
    pub(super) fn new(window: &Window, url: &str, bridge: Bridge) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        let parent = crate::window_owner::native_window(window)?
            .contentView()
            .ok_or("XRack window has no AppKit content view")?;
        #[cfg(target_os = "ios")]
        let parent = {
            let parent = crate::ios::view(window).ok_or("XRack window has no UIKit view")?;
            // UIKit retains the host view for the lifetime of the borrowed window.
            unsafe { Retained::retain((parent as *const NSView).cast_mut()) }
                .ok_or("XRack window has no UIKit view")?
        };
        Self::in_parent(parent, url, bridge)
    }

    #[cfg(target_os = "ios")]
    pub(super) unsafe fn embedded(
        parent: std::ptr::NonNull<std::ffi::c_void>,
        url: &str,
        bridge: Bridge,
    ) -> Result<Self, String> {
        MainThreadMarker::new().ok_or("WebView requires the Apple main thread")?;
        // SAFETY: The SDK passes the live UIView that owns the WebView overlay.
        let parent = unsafe { Retained::retain(parent.as_ptr().cast::<NSView>()) }
            .ok_or("XRack has no UIKit WebView host")?;
        Self::in_parent(parent, url, bridge)
    }

    fn in_parent(parent: Retained<NSView>, url: &str, bridge: Bridge) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("WebView requires the Apple main thread")?;
        let class = webkit()?;
        let url = parse_url(url)?;
        let config_class =
            webkit_class("WKWebViewConfiguration").ok_or("WebKit configuration is unavailable")?;
        let store_class =
            webkit_class("WKWebsiteDataStore").ok_or("WebKit data store is unavailable")?;
        let has_messages = bridge.origin().is_some();
        // These dynamic types come from the loaded WebKit bundle. The
        // native configuration and message receiver stay on the UI thread.
        let (view, controller) = unsafe {
            let config: Retained<AnyObject> = send_owned![config_class, new];
            let store: Retained<AnyObject> = send_owned![store_class, nonPersistentDataStore];
            let _: () = msg_send![&*config, setWebsiteDataStore: &*store];
            let controller: Retained<AnyObject> = send_owned![&*config, userContentController];
            if has_messages {
                #[cfg(target_os = "macos")]
                let allocated = MessageTarget::alloc(mtm).set_ivars(bridge.clone());
                #[cfg(target_os = "ios")]
                let allocated = mtm.alloc::<MessageTarget>().set_ivars(bridge.clone());
                let target: Retained<MessageTarget> = send_owned![super(allocated), init];
                let name = NSString::from_str("xrack");
                let _: () =
                    msg_send![&*controller, addScriptMessageHandler: &*target, name: &*name];
            }
            let allocated: Allocated<AnyObject> = send_owned![class, alloc];
            let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
            let view: Option<Retained<AnyObject>> = send_owned![
                allocated, initWithFrame: zero, configuration: &*config
            ];
            let view = view.ok_or("unable to initialize WKWebView")?;
            let _: () = msg_send![&*view, setHidden: Bool::YES];
            let _: () = msg_send![&*parent, addSubview: &*view];
            (view, controller)
        };
        let native = Self {
            parent: Weak::new(&*parent),
            view,
            controller,
            has_messages,
            frame: None,
        };
        native.load(&url)?;
        bridge.mounted();
        Ok(native)
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), String> {
        let url = parse_url(url)?;
        self.load(&url)
    }

    fn load(&self, url: &NSURL) -> Result<(), String> {
        let url_request = webkit_class("NSURLRequest").ok_or("NSURLRequest is unavailable")?;
        // Requests and navigation objects belong to WebKit on the UI thread.
        unsafe {
            let request: Retained<AnyObject> = send_owned![url_request, requestWithURL: url];
            let navigation: Option<Retained<AnyObject>> =
                send_owned![&*self.view, loadRequest: &*request];
            navigation.ok_or("WebKit rejected the navigation")?;
        }
        Ok(())
    }

    pub(super) fn evaluate(&self, script: &str) -> Result<(), String> {
        let script = NSString::from_str(script);
        // The main frame checks its origin at execution time, including
        // after redirects or a navigation queued ahead of this message.
        let _: () = unsafe {
            msg_send![&*self.view, evaluateJavaScript: &*script,
                completionHandler: None::<&block2::Block<dyn Fn(*mut AnyObject, *mut AnyObject)>>]
        };
        Ok(())
    }

    pub(super) fn place(&mut self, bounds: Option<Rect>, _: f64) -> Result<bool, String> {
        // Recompute the native frame even for unchanged logical bounds.
        // AppKit may use a bottom origin that moved when the window resized.
        let frame = bounds.and_then(|bounds| {
            let host = self.parent.load()?;
            let parent = host.bounds();
            #[cfg(target_os = "macos")]
            let flipped: Bool = unsafe { msg_send![&*host, isFlipped] };
            #[cfg(target_os = "ios")]
            let flipped = Bool::YES;
            let y = if flipped.as_bool() {
                f64::from(bounds.y)
            } else {
                parent.size.height - f64::from(bounds.y + bounds.height)
            };
            Some(NSRect::new(
                NSPoint::new(parent.origin.x + f64::from(bounds.x), parent.origin.y + y),
                NSSize::new(f64::from(bounds.width), f64::from(bounds.height)),
            ))
        });
        if self.frame == frame {
            return Ok(frame.is_some());
        }
        self.frame = frame;
        unsafe {
            if let Some(frame) = frame {
                let _: () = msg_send![&*self.view, setFrame: frame];
            }
            let _: () = msg_send![&*self.view, setHidden: Bool::new(frame.is_none())];
        }
        Ok(frame.is_some())
    }
}

impl Drop for NativeView {
    fn drop(&mut self) {
        // Navigation and callbacks stop before releasing the anchored view.
        unsafe {
            let _: () = msg_send![&*self.view, stopLoading];
            if self.has_messages {
                let name = NSString::from_str("xrack");
                let _: () = msg_send![&*self.controller, removeScriptMessageHandlerForName: &*name];
            }
            let _: () = msg_send![&*self.view, removeFromSuperview];
        }
    }
}
