//! Native webpage surfaces anchored to XRack layout.

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "ios")]
mod embedded_apple;
#[cfg(target_os = "ios")]
pub use embedded_apple::EmbeddedAppleWebView;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "android")]
use android::NativeView;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple::NativeView;
#[cfg(target_os = "linux")]
use linux::NativeView;
#[cfg(target_os = "windows")]
use windows::NativeView;

use crate::{UserEvent, Window, desktop::WindowEvents};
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

/// Mount a webpage over a named layout node. An enabled message bridge
/// restricts communication to the initial URL's main-frame origin.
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
    events: WindowEvents,
    bridge: Bridge,
}

impl WebView {
    pub fn status(&self) -> WebViewStatus {
        self.bridge.state().status.clone()
    }

    pub fn is_visible(&self) -> bool {
        let port = self.bridge.state();
        port.status == WebViewStatus::Mounted && port.visible
    }

    pub fn navigate(&self, url: impl Into<String>) -> Result<(), String> {
        let url = url.into();
        Origin::parse(&url)?;
        self.command(Action::Navigate(url))
    }

    /// Send a text message to the opted-in main-frame origin.
    pub fn post_message(&self, text: impl Into<String>) -> Result<(), String> {
        if self.bridge.origin().is_none() {
            return Err("WebView messages are disabled".into());
        }
        if self.status() != WebViewStatus::Mounted {
            return Err("WebView is still waiting for its native window".into());
        }
        let text = text.into();
        if text.len() > MAX_MESSAGE_BYTES {
            return Err("WebView message exceeds 64 KiB".into());
        }
        self.command(Action::Message(text))
    }

    pub fn take_message(&self) -> Option<String> {
        self.bridge.state().messages.pop_front()
    }

    fn command(&self, action: Action) -> Result<(), String> {
        let command = Command {
            action,
            bridge: self.bridge.clone(),
        };
        if self.events.post(UserEvent::WebView(command)) {
            Ok(())
        } else {
            Err("the XRack window is closed".into())
        }
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.bridge.close();
        let _ = self.command(Action::Remove);
    }
}

pub(crate) fn attach(events: WindowEvents, options: WebViewOptions) -> Result<WebView, String> {
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android",
        target_os = "linux"
    )))]
    return Err("native WebView is unavailable on this platform".into());
    let bridge = Bridge::new(&options)?;
    let handle = WebView { events, bridge };
    handle.command(Action::Mount(options))?;
    Ok(handle)
}

struct Port {
    status: WebViewStatus,
    visible: bool,
    messages: VecDeque<String>,
}

#[derive(Clone)]
struct Bridge {
    id: u64,
    origin: Option<Origin>,
    port: Arc<Mutex<Port>>,
}

impl Bridge {
    fn new(options: &WebViewOptions) -> Result<Self, String> {
        if options.anchor.is_empty() {
            return Err("WebView requires a named layout anchor".into());
        }
        let origin = Origin::parse(&options.url)?;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            origin: options.enable_messages.then_some(origin),
            port: Arc::new(Mutex::new(Port {
                status: WebViewStatus::Pending,
                visible: false,
                messages: VecDeque::new(),
            })),
        })
    }

    fn state(&self) -> MutexGuard<'_, Port> {
        self.port.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn origin(&self) -> Option<&Origin> {
        self.origin.as_ref()
    }

    fn mounted(&self) {
        let mut port = self.state();
        if port.status == WebViewStatus::Pending {
            port.status = WebViewStatus::Mounted;
        }
    }

    fn fail(&self, error: String) {
        let mut port = self.state();
        if port.status != WebViewStatus::Closed {
            port.status = WebViewStatus::Failed(error);
            port.visible = false;
        }
    }

    fn close(&self) {
        let mut port = self.state();
        port.status = WebViewStatus::Closed;
        port.visible = false;
        port.messages.clear();
    }

    fn receive(&self, source: &Origin, text: String) {
        if self.origin().is_none_or(|origin| source != origin) || text.len() > MAX_MESSAGE_BYTES {
            return;
        }
        let mut port = self.state();
        if port.status == WebViewStatus::Mounted && port.messages.len() < MAX_MESSAGES {
            port.messages.push_back(text);
        }
    }
}

pub(crate) struct Command {
    action: Action,
    bridge: Bridge,
}

enum Action {
    Mount(WebViewOptions),
    Navigate(String),
    Message(String),
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: u16,
}

impl Origin {
    fn parse(url: &str) -> Result<Self, String> {
        let invalid =
            || "WebView requires an HTTP(S) URL with a host and no credentials".to_owned();
        if url
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b' ' || byte == b'\\')
        {
            return Err(invalid());
        }
        let (scheme, rest) = url.split_once("://").ok_or_else(invalid)?;
        let authority = rest.split(['/', '?', '#']).next().ok_or_else(invalid)?;
        let (host, port) = if let Some(ipv6) = authority.strip_prefix('[') {
            let (host, tail) = ipv6.split_once(']').ok_or_else(invalid)?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| invalid())?;
            let port = if tail.is_empty() {
                None
            } else {
                Some(tail.strip_prefix(':').ok_or_else(invalid)?)
            };
            (host, port)
        } else if let Some((host, port)) = authority.split_once(':') {
            if host.contains(':') {
                return Err(invalid());
            }
            (host, Some(port))
        } else {
            (authority, None)
        };
        let port = match port {
            Some(port) if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) => {
                port.parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or_else(invalid)?
            }
            Some(_) => return Err(invalid()),
            None => 0,
        };
        Self::new(scheme.to_ascii_lowercase(), host.to_owned(), port).ok_or_else(invalid)
    }

    fn new(scheme: String, host: String, port: u16) -> Option<Self> {
        let default = match scheme.as_str() {
            "http" => 80,
            "https" => 443,
            _ => return None,
        };
        let host = host
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
            .unwrap_or(&host);
        let host = if host.contains(':') {
            host.parse::<std::net::Ipv6Addr>().ok()?.to_string()
        } else if !host.is_empty()
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        {
            host.to_ascii_lowercase()
        } else {
            return None;
        };
        Some(Self {
            scheme,
            host,
            port: if port == 0 { default } else { port },
        })
    }

    fn url(&self) -> String {
        let host = if self.host.contains(':') {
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

fn message_script(origin: &Origin, text: &str) -> String {
    format!(
        "if (location.origin === {}) window.dispatchEvent(new MessageEvent('xrack', {{ data: {} }}));",
        js_string(&origin.url()),
        js_string(text),
    )
}

#[cfg(target_os = "android")]
pub fn android_web_origin(url: &str) -> Result<String, String> {
    Origin::parse(url).map(|origin| origin.url())
}

#[cfg(target_os = "android")]
pub fn android_web_message_script(origin: &str, text: &str) -> Result<String, String> {
    if text.len() > MAX_MESSAGE_BYTES {
        return Err("WebView message exceeds 64 KiB".into());
    }
    Ok(message_script(&Origin::parse(origin)?, text))
}

fn js_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for unit in value.encode_utf16() {
        let _ = write!(quoted, "\\u{unit:04x}");
    }
    quoted.push('"');
    quoted
}

struct MountedView {
    native: Option<NativeView>,
    anchor: String,
    url: String,
    bridge: Bridge,
}

impl MountedView {
    fn mount(&mut self, window: &Window) {
        self.native = NativeView::new(window, &self.url, self.bridge.clone())
            .map_err(|error| {
                self.bridge.fail(error);
            })
            .ok();
    }

    fn suspend(&mut self) {
        self.native = None;
        let mut port = self.bridge.state();
        if port.status != WebViewStatus::Closed {
            port.status = WebViewStatus::Pending;
            port.visible = false;
            port.messages.clear();
        }
    }
}

impl Drop for MountedView {
    fn drop(&mut self) {
        self.bridge.close();
    }
}

#[derive(Default)]
pub(crate) struct NativeViews(BTreeMap<u64, MountedView>);

impl NativeViews {
    pub(crate) fn command(&mut self, window: Option<&Window>, command: Command) {
        let Command { action, bridge } = command;
        if matches!(action, Action::Remove) {
            self.0.remove(&bridge.id);
            return;
        }
        if bridge.state().status == WebViewStatus::Closed {
            return;
        }
        match action {
            Action::Mount(options) => {
                let mut view = MountedView {
                    native: None,
                    anchor: options.anchor,
                    url: options.url,
                    bridge: bridge.clone(),
                };
                if let Some(window) = window {
                    view.mount(window);
                }
                self.0.insert(bridge.id, view);
            }
            Action::Navigate(url) => {
                if let Some(view) = self.0.get_mut(&bridge.id) {
                    if let Some(native) = &view.native
                        && let Err(error) = native.navigate(&url)
                    {
                        bridge.fail(error);
                        return;
                    }
                    view.url = url;
                }
            }
            Action::Message(text) => {
                if let Some(origin) = bridge.origin()
                    && let Some(native) =
                        self.0.get(&bridge.id).and_then(|view| view.native.as_ref())
                    && let Err(error) = native.evaluate(&message_script(origin, &text))
                {
                    bridge.fail(error);
                }
            }
            Action::Remove => {}
        }
    }

    pub(crate) fn resume(&mut self, window: &Window) {
        for view in self.0.values_mut() {
            if view.native.is_none() && view.bridge.state().status == WebViewStatus::Pending {
                view.mount(window);
            }
        }
    }

    pub(crate) fn suspend(&mut self) {
        for view in self.0.values_mut() {
            view.suspend();
        }
    }

    pub(crate) fn sync(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
        scale: f64,
    ) {
        if self.0.is_empty() {
            return;
        }
        let covered = covered(scene, layout, input);
        for view in self.0.values_mut() {
            if let Some(native) = &mut view.native {
                let bounds = if covered {
                    None
                } else {
                    anchor_bounds(scene, layout, &view.anchor)
                };
                match native.place(bounds, scale) {
                    Ok(visible) => view.bridge.state().visible = visible,
                    Err(error) => view.bridge.fail(error),
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn parent_moved(&self) {
        for native in self.0.values().filter_map(|view| view.native.as_ref()) {
            native.parent_moved();
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn pump(&self) {
        if let Some(native) = self.0.values().find_map(|view| view.native.as_ref()) {
            native.pump();
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn has_views(&self) -> bool {
        self.0.values().any(|view| view.native.is_some())
    }
}

#[cfg(any(
    target_os = "windows",
    target_os = "android",
    target_os = "linux",
    test
))]
pub(crate) fn pixel_bounds(rect: Rect, scale: f64) -> [i32; 4] {
    let pixel = |logical| (f64::from(logical) * scale).round() as i32;
    let x = pixel(rect.x);
    let y = pixel(rect.y);
    let width = pixel(rect.x + rect.width).saturating_sub(x).max(1);
    let height = pixel(rect.y + rect.height).saturating_sub(y).max(1);
    [x, y, width, height]
}

#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) fn embedded_anchor_bounds(
    scene: &Node,
    layout: &LayoutNode,
    input: &Interaction,
    id: &str,
) -> Option<Rect> {
    if covered(scene, layout, input) {
        None
    } else {
        anchor_bounds(scene, layout, id)
    }
}

fn covered(scene: &Node, layout: &LayoutNode, input: &Interaction) -> bool {
    input.overlay_layers(layout).next().is_some()
        || !input.menu_panels(scene, layout).is_empty()
        || input.choice_menu(scene, layout).is_some()
}

fn anchor_bounds(scene: &Node, layout: &LayoutNode, id: &str) -> Option<Rect> {
    resolve_anchor_bounds(scene, layout, id, false)
}

/// Native controls have separate layout and hit-test rectangles. Keep the
/// original size when the host clips part of a scrolling child.
#[cfg(any(target_os = "ios", target_os = "android", test))]
pub(crate) fn native_region(
    scene: &Node,
    layout: &LayoutNode,
    input: &Interaction,
    id: &str,
) -> Option<[Rect; 2]> {
    fn resolve(scene: &Node, item: &LayoutNode, id: &str) -> Option<[Rect; 2]> {
        if !item.visible || !item.enabled || scene.opacity() <= 0.0 {
            return None;
        }
        if scene.element_id() != Some(id) {
            return scene
                .materialized_children()
                .find_map(|(i, child)| resolve(child, item.children.get(i)?, id));
        }
        if item.world_transform().axis_scales() != Some([1.0, 1.0]) {
            return None;
        }
        let full = item.window_bounds(item.bounds);
        let visible = item.visible_window_bounds(item.bounds);
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return None;
        }
        // A rectangular UIKit/Android clip cannot reproduce an intersecting
        // rounded corner or rotated clip. Never expose a hidden hit target.
        if item.has_ancestor_clip_chain() {
            for x in [visible.x, (visible.x + visible.width).next_down()] {
                for y in [visible.y, (visible.y + visible.height).next_down()] {
                    if !item.contains_clip_point(xrack_layout::Point { x, y }) {
                        return None;
                    }
                }
            }
        }
        Some([full, visible])
    }
    if covered(scene, layout, input) {
        None
    } else {
        resolve(scene, layout, id)
    }
}

#[cfg(any(target_os = "ios", target_os = "android", test))]
pub(crate) fn file_drag_anchor_bounds(
    scene: &Node,
    layout: &LayoutNode,
    input: &Interaction,
    id: &str,
) -> Option<Rect> {
    if covered(scene, layout, input) {
        None
    } else {
        resolve_anchor_bounds(scene, layout, id, true)
    }
}

fn resolve_anchor_bounds(
    scene: &Node,
    layout: &LayoutNode,
    id: &str,
    require_enabled: bool,
) -> Option<Rect> {
    if !layout.visible || (require_enabled && !layout.enabled) {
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
    scene.materialized_children().find_map(|(index, child)| {
        resolve_anchor_bounds(child, layout.children.get(index)?, id, require_enabled)
    })
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    target_os = "linux"
)))]
struct NativeView;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    target_os = "linux"
)))]
impl NativeView {
    fn new(_: &Window, _: &str, _: Bridge) -> Result<Self, String> {
        Err("native WebView is unavailable on this platform".into())
    }
    fn navigate(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn evaluate(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn place(&mut self, _: Option<Rect>, _: f64) -> Result<bool, String> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_region_preserves_content_coordinates_under_clipping() {
        use xrack_layout::{Size, TextMeasurer, layout};
        struct Measure;
        impl TextMeasurer for Measure {
            fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
                Size::new(0.0, 0.0)
            }
        }
        let scene = Node::new("Rectangle", Some("plugin"));
        let mut item = layout(&scene, Size::new(110.0, 70.0), &mut Measure);
        let input = Interaction::default();
        item.clip = Rect::new(15.0, 21.0, 95.0, 32.0);
        assert_eq!(
            native_region(&scene, &item, &input, "plugin"),
            Some([item.bounds, item.clip])
        );
        assert!(native_region(&scene, &item, &input, "other").is_none());
        item.enabled = false;
        assert!(native_region(&scene, &item, &input, "plugin").is_none());
        item.enabled = true;
        item.clip = Rect::new(0.0, 100.0, 110.0, 10.0);
        assert!(native_region(&scene, &item, &input, "plugin").is_none());
    }

    #[test]
    fn a_disabled_or_hidden_region_cannot_start_a_file_drag() {
        use xrack_layout::{Size, TextMeasurer, layout};

        struct Measure;
        impl TextMeasurer for Measure {
            fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
                Size::new(0.0, 0.0)
            }
        }
        let scene = Node::new("Rectangle", Some("drag-handle"));
        let bounds = Rect::new(0.0, 0.0, 88.0, 32.0);
        let mut layout = layout(&scene, Size::new(bounds.width, bounds.height), &mut Measure);
        let input = Interaction::default();
        assert_eq!(
            file_drag_anchor_bounds(&scene, &layout, &input, "drag-handle"),
            Some(bounds)
        );
        layout.enabled = false;
        assert!(file_drag_anchor_bounds(&scene, &layout, &input, "drag-handle").is_none());
        layout.enabled = true;
        layout.visible = false;
        assert!(file_drag_anchor_bounds(&scene, &layout, &input, "drag-handle").is_none());
    }

    #[test]
    fn scaled_web_bounds_snap_edges_together() {
        assert_eq!(
            pixel_bounds(Rect::new(0.4, 4.0, 10.0, 20.0), 1.5),
            [1, 6, 15, 30]
        );
        let right = pixel_bounds(Rect::new(10.4, 4.0, 11.0, 20.0), 1.5);
        assert_eq!(right[0], 16);
    }

    #[test]
    fn bridge_accepts_only_bounded_messages_from_its_mounted_origin() {
        let origin = Origin::parse("https://example.com").unwrap();
        let foreign = Origin::parse("https://example.org").unwrap();
        let bridge = Bridge {
            id: 1,
            origin: Some(origin.clone()),
            port: Arc::new(Mutex::new(Port {
                status: WebViewStatus::Pending,
                visible: false,
                messages: VecDeque::new(),
            })),
        };
        bridge.receive(&origin, "pending".into());
        bridge.mounted();
        bridge.receive(&foreign, "wrong origin".into());
        bridge.receive(&origin, "x".repeat(MAX_MESSAGE_BYTES + 1));
        assert!(bridge.state().messages.is_empty());
        for index in 0..=MAX_MESSAGES {
            bridge.receive(&origin, index.to_string());
        }
        assert_eq!(bridge.state().messages.len(), MAX_MESSAGES);
        assert_eq!(
            bridge.state().messages.front().map(String::as_str),
            Some("0")
        );
        bridge.close();
        bridge.mounted();
        assert_eq!(bridge.state().status, WebViewStatus::Closed);
        assert!(bridge.state().messages.is_empty());
    }

    #[test]
    fn web_origin_and_script_literals_use_canonical_origins() {
        assert_eq!(
            Origin::parse("HTTPS://EXAMPLE.COM:443/help").unwrap().url(),
            "https://example.com"
        );
        assert_eq!(
            Origin::parse("http://[0:0::1]:8000/path").unwrap().url(),
            "http://[::1]:8000"
        );
        for url in [
            "file:///x",
            "https://a:b@example.com",
            "https://example.com:0",
            "https://x\\@example.com",
            "https://[example.com]",
        ] {
            assert!(Origin::parse(url).is_err(), "{url}");
        }
        assert_ne!(
            Origin::parse("https://example.com:444").unwrap(),
            Origin::parse("https://example.com").unwrap()
        );
        assert_eq!(js_string("\"\n😀"), "\"\\u0022\\u000a\\ud83d\\ude00\"");
    }
}
