//! Native webpage surfaces anchored to XRack layout.

/// Mount a webpage over a named layout node. The optional message bridge
/// only accepts messages from the initial URL's main-frame origin.
#[derive(Clone, Debug)]
pub struct WebViewOptions {
    pub anchor: String,
    pub url: String,
    pub enable_messages: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebViewStatus {
    Pending,
    Mounted,
    Failed(String),
    Closed,
}

/// A UI-thread handle. Dropping it unmounts the native view.
pub struct WebView {
    #[cfg(target_os = "macos")]
    inner: macos::Handle,
    #[cfg(not(target_os = "macos"))]
    _private: (),
}

impl WebView {
    pub fn status(&self) -> WebViewStatus {
        #[cfg(target_os = "macos")]
        return self.inner.status();
        #[cfg(not(target_os = "macos"))]
        WebViewStatus::Closed
    }

    pub fn is_visible(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.inner.is_visible();
        #[cfg(not(target_os = "macos"))]
        false
    }

    pub fn navigate(&self, url: impl Into<String>) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        return self.inner.command(macos::Action::Navigate(url.into()));
        #[cfg(not(target_os = "macos"))]
        {
            let _ = url;
            Err(unavailable())
        }
    }

    /// Send a text message to the opted-in main-frame origin.
    pub fn post_message(&self, text: impl Into<String>) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        return self.inner.command(macos::Action::Message(text.into()));
        #[cfg(not(target_os = "macos"))]
        {
            let _ = text;
            Err(unavailable())
        }
    }

    /// Take the next accepted text message from the page.
    pub fn take_message(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        return self.inner.take_message();
        #[cfg(not(target_os = "macos"))]
        None
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn unavailable() -> String {
    "native XRack WebView is available on macOS".into()
}

#[cfg(target_os = "macos")]
pub(crate) use macos::{Command, NativeViews};

#[cfg(target_os = "macos")]
pub(crate) fn attach(
    events: crate::desktop::WindowEvents,
    options: WebViewOptions,
) -> Result<WebView, String> {
    macos::Handle::attach(events, options).map(|inner| WebView { inner })
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{WebViewOptions, WebViewStatus};
    use crate::{UserEvent, Window, desktop::WindowEvents};
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send,
        rc::{Allocated, Retained},
        runtime::{AnyClass, AnyObject, Bool, NSObject},
    };
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
    use std::{
        collections::{BTreeMap, VecDeque},
        fmt::Write,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
    };
    use xrack_layout::{Interaction, LayoutNode, Rect};
    use xrack_runtime::Node;

    const MAX_MESSAGE_BYTES: usize = 64 * 1024;
    const MAX_MESSAGES: usize = 32;

    struct Port {
        status: WebViewStatus,
        visible: bool,
        messages: VecDeque<String>,
    }

    fn lock(port: &Mutex<Port>) -> MutexGuard<'_, Port> {
        port.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) struct Handle {
        id: u64,
        events: WindowEvents,
        port: Arc<Mutex<Port>>,
    }

    pub(crate) struct Command {
        id: u64,
        action: Action,
        port: Arc<Mutex<Port>>,
    }

    pub(super) enum Action {
        Mount(WebViewOptions),
        Navigate(String),
        Message(String),
        Remove,
    }

    impl Handle {
        pub(super) fn attach(
            events: WindowEvents,
            options: WebViewOptions,
        ) -> Result<Self, String> {
            if options.anchor.is_empty() {
                return Err("WebView requires a named layout anchor".into());
            }
            // Catch URL errors before queuing the attach.
            let _ = parse_url(&options.url)?;
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let handle = Self {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                events,
                port: Arc::new(Mutex::new(Port {
                    status: WebViewStatus::Pending,
                    visible: false,
                    messages: VecDeque::new(),
                })),
            };
            handle.command(Action::Mount(options))?;
            Ok(handle)
        }

        pub(super) fn status(&self) -> WebViewStatus {
            lock(&self.port).status.clone()
        }

        pub(super) fn is_visible(&self) -> bool {
            lock(&self.port).visible
        }

        pub(super) fn take_message(&self) -> Option<String> {
            lock(&self.port).messages.pop_front()
        }

        pub(super) fn command(&self, action: Action) -> Result<(), String> {
            if matches!(&action, Action::Message(text) if text.len() > MAX_MESSAGE_BYTES) {
                return Err("WebView message exceeds 64 KiB".into());
            }
            if self.events.post(UserEvent::WebView(Command {
                id: self.id,
                action,
                port: self.port.clone(),
            })) {
                Ok(())
            } else {
                Err("the XRack window is closed".into())
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            {
                let mut port = lock(&self.port);
                port.status = WebViewStatus::Closed;
                port.visible = false;
            }
            let _ = self.command(Action::Remove);
        }
    }

    impl Command {
        pub(crate) fn unavailable(self) {
            let mut port = lock(&self.port);
            if port.status != WebViewStatus::Closed {
                port.status = WebViewStatus::Failed("the XRack window is not ready".into());
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Origin {
        scheme: String,
        host: String,
        port: u16,
    }

    impl Origin {
        fn new(scheme: String, host: String, port: u16) -> Option<Self> {
            let default_port = match scheme.as_str() {
                "http" => 80,
                "https" => 443,
                _ => return None,
            };
            (!host.is_empty()).then(|| Self {
                scheme,
                host: host.to_ascii_lowercase(),
                port: if port == 0 { default_port } else { port },
            })
        }

        fn url(&self) -> String {
            let host = if self.host.contains(':') && !self.host.starts_with('[') {
                format!("[{}]", self.host)
            } else {
                self.host.clone()
            };
            if (self.scheme == "https" && self.port == 443)
                || (self.scheme == "http" && self.port == 80)
            {
                format!("{}://{host}", self.scheme)
            } else {
                format!("{}://{host}:{}", self.scheme, self.port)
            }
        }
    }

    fn parse_url(string: &str) -> Result<(Retained<NSURL>, Origin), String> {
        let url = NSURL::URLWithString(&NSString::from_str(string)).ok_or("invalid WebView URL")?;
        let scheme = url
            .scheme()
            .ok_or("WebView URL requires a scheme")?
            .to_string();
        let host = url.host().ok_or("WebView URL requires a host")?.to_string();
        // NSURL supplies the optional numeric port when it is explicit.
        let port: Option<Retained<AnyObject>> = unsafe { msg_send![&*url, port] };
        let port = port.as_deref().map(|value| unsafe {
            let number: isize = msg_send![value, integerValue];
            u16::try_from(number).ok().filter(|&port| port != 0)
        });
        let port = match port {
            Some(Some(port)) => port,
            Some(None) => return Err("invalid WebView port".into()),
            None => 0,
        };
        if url.user().is_some() {
            return Err("WebView URLs cannot contain credentials".into());
        }
        let origin = Origin::new(scheme.to_ascii_lowercase(), host, port)
            .ok_or("WebView URL must use HTTP or HTTPS")?;
        Ok((url, origin))
    }

    struct MessageState {
        port: Arc<Mutex<Port>>,
        origin: Origin,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "XRackWebViewMessageTarget"]
        #[ivars = MessageState]
        struct MessageTarget;

        impl MessageTarget {
            #[unsafe(method(userContentController:didReceiveScriptMessage:))]
            fn receive(&self, _: &AnyObject, message: &AnyObject) {
                // The framework invokes this selector on the AppKit thread.
                let Some((origin, text)) = message_parts(message) else { return };
                if origin != self.ivars().origin || text.len() > MAX_MESSAGE_BYTES {
                    return;
                }
                let mut port = lock(&self.ivars().port);
                if port.status == WebViewStatus::Mounted && port.messages.len() < MAX_MESSAGES {
                    port.messages.push_back(text);
                }
            }
        }
    );

    fn message_parts(message: &AnyObject) -> Option<(Origin, String)> {
        // WKScriptMessage exposes its main-frame flag, security origin and body.
        unsafe {
            let frame: Retained<AnyObject> = msg_send![message, frameInfo];
            let main: Bool = msg_send![&*frame, isMainFrame];
            if !main.as_bool() {
                return None;
            }
            let source: Retained<AnyObject> = msg_send![&*frame, securityOrigin];
            let scheme: Retained<NSString> = msg_send![&*source, protocol];
            let host: Retained<NSString> = msg_send![&*source, host];
            let port: isize = msg_send![&*source, port];
            let origin = Origin::new(
                scheme.to_string(),
                host.to_string(),
                u16::try_from(port).ok()?,
            )?;
            let body: Retained<AnyObject> = msg_send![message, body];
            let is_string: Bool = msg_send![&*body, isKindOfClass: class!(NSString)];
            if !is_string.as_bool() {
                return None;
            }
            let string = &*Retained::as_ptr(&body).cast::<NSString>();
            Some((origin, string.to_string()))
        }
    }

    struct NativeView {
        anchor: String,
        parent: Retained<NSView>,
        view: Retained<AnyObject>,
        controller: Retained<AnyObject>,
        origin: Option<Origin>,
        port: Arc<Mutex<Port>>,
        frame: Option<NSRect>,
    }

    fn webkit() -> Result<&'static AnyClass, String> {
        if let Some(view) = AnyClass::get(c"WKWebView") {
            return Ok(view);
        }
        let path = NSString::from_str("/System/Library/Frameworks/WebKit.framework");
        // Load the system framework on demand so non-WebView applications
        // need no WebKit linker settings.
        let bundle: Option<Retained<AnyObject>> =
            unsafe { msg_send![class!(NSBundle), bundleWithPath: &*path] };
        if let Some(bundle) = bundle {
            let _: Bool = unsafe { msg_send![&*bundle, load] };
        }
        AnyClass::get(c"WKWebView")
            .ok_or_else(|| "unable to load the system WebKit framework".into())
    }

    impl NativeView {
        fn new(
            window: &Window,
            options: WebViewOptions,
            port: Arc<Mutex<Port>>,
        ) -> Result<Self, String> {
            let mtm = MainThreadMarker::new().ok_or("WebView requires the AppKit main thread")?;
            let class = webkit()?;
            let (url, origin) = parse_url(&options.url)?;
            let parent = crate::window_owner::native_window(window)?
                .contentView()
                .ok_or("XRack window has no AppKit content view")?;
            let config_class = AnyClass::get(c"WKWebViewConfiguration")
                .ok_or("WebKit configuration is unavailable")?;
            let store_class =
                AnyClass::get(c"WKWebsiteDataStore").ok_or("WebKit data store is unavailable")?;
            let origin = options.enable_messages.then_some(origin);
            // These dynamic types come from the loaded WebKit bundle. The
            // native configuration and message receiver are used only on AppKit.
            let (view, controller) = unsafe {
                let config: Retained<AnyObject> = msg_send![config_class, new];
                let store: Retained<AnyObject> = msg_send![store_class, nonPersistentDataStore];
                let _: () = msg_send![&*config, setWebsiteDataStore: &*store];
                let controller: Retained<AnyObject> = msg_send![&*config, userContentController];
                if let Some(origin) = &origin {
                    let allocated = MessageTarget::alloc(mtm).set_ivars(MessageState {
                        port: port.clone(),
                        origin: origin.clone(),
                    });
                    let target: Retained<MessageTarget> = msg_send![super(allocated), init];
                    let name = NSString::from_str("xrack");
                    let _: () =
                        msg_send![&*controller, addScriptMessageHandler: &*target, name: &*name];
                }
                let allocated: Allocated<AnyObject> = msg_send![class, alloc];
                let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
                let view: Option<Retained<AnyObject>> = msg_send![
                    allocated, initWithFrame: zero, configuration: &*config
                ];
                let view = view.ok_or("unable to initialize WKWebView")?;
                let _: () = msg_send![&*view, setHidden: Bool::YES];
                let _: () = msg_send![&*parent, addSubview: &*view];
                (view, controller)
            };
            let native = Self {
                anchor: options.anchor,
                parent,
                view,
                controller,
                origin,
                port,
                frame: None,
            };
            native.load(&url)?;
            Ok(native)
        }

        fn load(&self, url: &NSURL) -> Result<(), String> {
            let url_request =
                AnyClass::get(c"NSURLRequest").ok_or("NSURLRequest is unavailable")?;
            // Requests and navigation objects belong to WebKit on the UI thread.
            unsafe {
                let request: Retained<AnyObject> = msg_send![url_request, requestWithURL: url];
                let navigation: Option<Retained<AnyObject>> =
                    msg_send![&*self.view, loadRequest: &*request];
                navigation.ok_or("WebKit rejected the navigation")?;
            }
            Ok(())
        }

        fn post(&self, value: &str) -> Result<(), String> {
            let origin = self
                .origin
                .as_ref()
                .ok_or("WebView messages are disabled")?;
            let script = NSString::from_str(&format!(
                "if (location.origin === {}) window.dispatchEvent(new MessageEvent('xrack', {{ data: {} }}));",
                js_string(&origin.url()),
                js_string(value),
            ));
            // The main frame checks its origin at execution time, including
            // after redirects or a navigation queued ahead of this message.
            let _: () = unsafe {
                msg_send![&*self.view, evaluateJavaScript: &*script,
                    completionHandler: None::<&block2::Block<dyn Fn(*mut AnyObject, *mut AnyObject)>>]
            };
            Ok(())
        }

        fn place(&mut self, bounds: Option<Rect>) {
            // Recompute the native frame even for unchanged logical bounds.
            // AppKit may use a bottom origin that moved when the window resized.
            let frame = bounds.map(|bounds| {
                let parent = self.parent.bounds();
                let flipped: Bool = unsafe { msg_send![&*self.parent, isFlipped] };
                let y = if flipped.as_bool() {
                    f64::from(bounds.y)
                } else {
                    parent.size.height - f64::from(bounds.y + bounds.height)
                };
                NSRect::new(
                    NSPoint::new(parent.origin.x + f64::from(bounds.x), parent.origin.y + y),
                    NSSize::new(f64::from(bounds.width), f64::from(bounds.height)),
                )
            });
            if self.frame == frame {
                return;
            }
            self.frame = frame;
            lock(&self.port).visible = frame.is_some();
            unsafe {
                if let Some(frame) = frame {
                    let _: () = msg_send![&*self.view, setFrame: frame];
                }
                let _: () = msg_send![&*self.view, setHidden: Bool::new(frame.is_none())];
            }
        }
    }

    impl Drop for NativeView {
        fn drop(&mut self) {
            // Navigation and callbacks stop before releasing the anchored view.
            unsafe {
                let _: () = msg_send![&*self.view, stopLoading];
                if self.origin.is_some() {
                    let name = NSString::from_str("xrack");
                    let _: () =
                        msg_send![&*self.controller, removeScriptMessageHandlerForName: &*name];
                }
                let _: () = msg_send![&*self.view, removeFromSuperview];
            }
            let mut port = lock(&self.port);
            port.visible = false;
            if port.status == WebViewStatus::Mounted {
                port.status = WebViewStatus::Closed;
            }
        }
    }

    fn js_string(value: &str) -> String {
        let mut quoted = String::from("\"");
        for unit in value.encode_utf16() {
            let _ = write!(quoted, "\\u{unit:04x}");
        }
        quoted.push('"');
        quoted
    }

    #[derive(Default)]
    pub(crate) struct NativeViews(BTreeMap<u64, NativeView>);

    impl NativeViews {
        pub(crate) fn command(&mut self, window: &Window, command: Command) {
            let Command { id, action, port } = command;
            let result = match action {
                Action::Remove => {
                    self.0.remove(&id);
                    return;
                }
                _ if lock(&port).status == WebViewStatus::Closed => return,
                Action::Mount(options) => {
                    NativeView::new(window, options, port.clone()).map(|native| {
                        self.0.insert(id, native);
                    })
                }
                Action::Navigate(url) => self
                    .0
                    .get(&id)
                    .ok_or_else(|| "WebView is not mounted".to_owned())
                    .and_then(|view| parse_url(&url).and_then(|(url, _)| view.load(&url))),
                Action::Message(value) => self
                    .0
                    .get(&id)
                    .ok_or_else(|| "WebView is not mounted".to_owned())
                    .and_then(|view| view.post(&value)),
            };
            lock(&port).status = match result {
                Ok(()) => WebViewStatus::Mounted,
                Err(message) => WebViewStatus::Failed(message),
            };
        }

        pub(crate) fn sync(&mut self, scene: &Node, layout: &LayoutNode, input: &Interaction) {
            if self.0.is_empty() {
                return;
            }
            let covered = input.overlay_layers(layout).next().is_some()
                || !input.menu_panels(scene, layout).is_empty()
                || input.choice_menu(scene, layout).is_some();
            for view in self.0.values_mut() {
                view.place(if covered {
                    None
                } else {
                    anchor_bounds(scene, layout, &view.anchor)
                });
            }
        }
    }

    fn anchor_bounds(scene: &Node, layout: &LayoutNode, id: &str) -> Option<Rect> {
        if !layout.visible {
            return None;
        }
        if scene.element_id() == Some(id) {
            let bounds = layout.visible_window_bounds(layout.bounds);
            return (layout.world_transform().is_identity()
                && !layout.has_ancestor_clip_chain()
                && bounds == layout.bounds
                && bounds.width > 0.0
                && bounds.height > 0.0)
                .then_some(bounds);
        }
        scene
            .materialized_children()
            .find_map(|(index, child)| anchor_bounds(child, layout.children.get(index)?, id))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn web_origin_and_script_literals_are_bounded_to_the_intended_value() {
            assert_eq!(
                parse_url("https://example.com:443/help").unwrap().1.url(),
                "https://example.com"
            );
            assert!(parse_url("file:///secret").is_err());
            assert!(parse_url("https://user:password@example.com").is_err());
            assert_ne!(
                parse_url("https://example.com:444").unwrap().1,
                parse_url("https://example.com").unwrap().1
            );
            assert_eq!(js_string("\"\n😀"), "\"\\u0022\\u000a\\ud83d\\ude00\"");
        }
    }
}
