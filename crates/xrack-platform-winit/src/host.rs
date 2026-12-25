//! Native host contracts. A route describes how a request is delivered. It
//! does not imply that an OS permission has been granted or a device is present.
use crate::desktop::WindowEvents;
use std::sync::{Arc, Weak};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextInput {
    WindowEvents,
    UIKit,
    AndroidInputConnection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clipboard {
    Worker,
    UIKitAuthorization,
    Android,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDrop {
    Unavailable,
    AppKit,
    UIKit,
    Android,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accessibility {
    AccessKit,
    UIKit,
    Android,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub text_input: TextInput,
    pub clipboard: Clipboard,
    pub file_drop: FileDrop,
    pub accessibility: Accessibility,
    pub native_edit_menu: bool,
    pub tray_menu: bool,
    pub multiple_windows: bool,
}

impl Capabilities {
    /// File offers need a visible, enabled destination. Exact hit testing,
    /// accepted extensions and modal scopes are resolved by the prepared frame.
    pub fn accepts_files(self, node: &xrack_runtime::Node) -> bool {
        self.file_drop != FileDrop::Unavailable
            && node.is_visible()
            && node.boolean("enabled", true)
            && (node.kind == xrack_runtime::ItemKind::DropArea
                && node.boolean("accept-files", false)
                || node.children.iter().any(|child| self.accepts_files(child)))
    }

    #[cfg(any(target_os = "macos", target_os = "ios", test))]
    pub(crate) fn needs_drop_bridge(self, node: &xrack_runtime::Node) -> bool {
        fn accepts_text(node: &xrack_runtime::Node) -> bool {
            node.is_visible()
                && node.boolean("enabled", true)
                && (xrack_runtime::is_text_input(node.kind)
                    || xrack_runtime::combo_editable(node)
                    || node.children.iter().any(accepts_text))
        }
        self.accepts_files(node) || (self.file_drop == FileDrop::UIKit && accepts_text(node))
    }
}

pub trait Host {
    const CAPABILITIES: Capabilities;
}

pub struct MacOS;
pub struct Windows;
pub struct Linux;
pub struct IOS;
pub struct Android;
pub struct Other;

impl Host for Other {
    const CAPABILITIES: Capabilities = Capabilities {
        text_input: TextInput::WindowEvents,
        clipboard: Clipboard::Worker,
        file_drop: FileDrop::Unavailable,
        accessibility: Accessibility::AccessKit,
        native_edit_menu: false,
        tray_menu: false,
        multiple_windows: false,
    };
}

const DESKTOP: Capabilities = Capabilities {
    tray_menu: true,
    multiple_windows: true,
    ..Other::CAPABILITIES
};

impl Host for MacOS {
    const CAPABILITIES: Capabilities = Capabilities {
        file_drop: FileDrop::AppKit,
        ..DESKTOP
    };
}
impl Host for Linux {
    const CAPABILITIES: Capabilities = DESKTOP;
}
impl Host for Windows {
    const CAPABILITIES: Capabilities = DESKTOP;
}
impl Host for IOS {
    const CAPABILITIES: Capabilities = Capabilities {
        text_input: TextInput::UIKit,
        clipboard: Clipboard::UIKitAuthorization,
        file_drop: FileDrop::UIKit,
        accessibility: Accessibility::UIKit,
        native_edit_menu: true,
        ..Other::CAPABILITIES
    };
}
impl Host for Android {
    const CAPABILITIES: Capabilities = Capabilities {
        text_input: TextInput::AndroidInputConnection,
        clipboard: Clipboard::Android,
        file_drop: FileDrop::Android,
        accessibility: Accessibility::Android,
        ..Other::CAPABILITIES
    };
}

pub const fn capabilities() -> Capabilities {
    if cfg!(target_os = "macos") {
        MacOS::CAPABILITIES
    } else if cfg!(target_os = "windows") {
        Windows::CAPABILITIES
    } else if cfg!(target_os = "linux") {
        Linux::CAPABILITIES
    } else if cfg!(target_os = "ios") {
        IOS::CAPABILITIES
    } else if cfg!(target_os = "android") {
        Android::CAPABILITIES
    } else {
        Other::CAPABILITIES
    }
}

/// A handle in a callback must not keep its old native surface alive.
/// A Desktop window key can survive suspend and native window recreation.
#[derive(Clone, Debug)]
pub(crate) struct Ticket(Weak<()>);

impl Ticket {
    pub(crate) fn expired(&self) -> bool {
        self.0.upgrade().is_none()
    }
}

pub(crate) struct WindowSession {
    lifetime: Arc<()>,
    scale: f64,
}

impl WindowSession {
    pub(crate) fn new(scale: f64) -> Self {
        let mut session = Self {
            lifetime: Arc::new(()),
            scale: 1.0,
        };
        session.update_scale(scale);
        session
    }

    pub(crate) fn ticket(&self) -> Ticket {
        Ticket(Arc::downgrade(&self.lifetime))
    }

    pub(crate) fn update_scale(&mut self, scale: f64) -> bool {
        if !scale.is_finite() || scale <= 0.0 {
            return false;
        }
        self.scale = scale;
        true
    }

    pub(crate) fn logical_point(&self, x: f64, y: f64) -> Option<xrack_layout::Point> {
        let x = (x / self.scale) as f32;
        let y = (y / self.scale) as f32;
        (x.is_finite() && y.is_finite()).then_some(xrack_layout::Point { x, y })
    }
}

/// Mobile bridges send whole editor snapshots. A native revision belongs
/// to the XRack selection and document that were synchronized with the OS.
#[cfg(any(target_os = "ios", target_os = "android", test))]
#[derive(Default)]
pub(crate) struct EditorSession(Option<xrack_layout::CustomEditContext>);

#[cfg(any(target_os = "ios", target_os = "android", test))]
impl EditorSession {
    pub(crate) fn stale(
        &self,
        input: &xrack_layout::Interaction,
        scene: &xrack_runtime::Node,
    ) -> bool {
        self.0
            .as_ref()
            .is_some_and(|context| !context.is_current(input, scene))
    }

    pub(crate) fn synchronize(
        &mut self,
        input: &xrack_layout::Interaction,
        scene: &xrack_runtime::Node,
    ) -> bool {
        let stale = self.stale(input, scene);
        if stale && let Some(context) = self.0.take() {
            context.cancel(scene);
        }
        self.0 = xrack_layout::CustomEditContext::capture(input, scene);
        stale
    }

    /// Acknowledged native changes become the next baseline, without
    /// retiring later packets from this same input connection.
    pub(crate) fn accepted(&mut self) {
        self.0 = None;
    }
}

pub(crate) struct WindowHost {
    pub(crate) session: WindowSession,
    #[cfg(any(target_os = "ios", target_os = "android"))]
    pub(crate) editor: EditorSession,
    pub(crate) events: WindowEvents,
}

impl WindowHost {
    pub(crate) fn attach(events: &WindowEvents, scale: f64) -> Self {
        let session = WindowSession::new(scale);
        let events = events.for_surface(session.ticket());
        Self {
            session,
            events,
            #[cfg(any(target_os = "ios", target_os = "android"))]
            editor: EditorSession::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_mobile_route_their_native_services() {
        for desktop in [
            Windows::CAPABILITIES,
            Linux::CAPABILITIES,
            MacOS::CAPABILITIES,
        ] {
            assert!(desktop.multiple_windows && desktop.tray_menu);
            assert_eq!(desktop.text_input, TextInput::WindowEvents);
            assert_eq!(desktop.clipboard, Clipboard::Worker);
            assert_eq!(desktop.accessibility, Accessibility::AccessKit);
        }
        assert_eq!(MacOS::CAPABILITIES.file_drop, FileDrop::AppKit);
        assert_eq!(Linux::CAPABILITIES.file_drop, FileDrop::Unavailable);
        assert_eq!(Windows::CAPABILITIES.file_drop, FileDrop::Unavailable);
        let ios = IOS::CAPABILITIES;
        assert!(ios.native_edit_menu && !ios.tray_menu);
        assert_eq!(ios.clipboard, Clipboard::UIKitAuthorization);
        assert_eq!(ios.text_input, TextInput::UIKit);
        assert_eq!(ios.file_drop, FileDrop::UIKit);
        assert_eq!(ios.accessibility, Accessibility::UIKit);
        let android = Android::CAPABILITIES;
        assert!(!android.native_edit_menu && !android.tray_menu);
        assert_eq!(android.clipboard, Clipboard::Android);
        assert_eq!(android.text_input, TextInput::AndroidInputConnection);
        assert_eq!(android.file_drop, FileDrop::Android);
        assert_eq!(android.accessibility, Accessibility::Android);
    }

    #[test]
    fn native_drop_acceptance_follows_eligibility_and_host_text_support() {
        use xrack_runtime::Node;
        let mut root = Node::new("Window", None);
        let mut target = Node::new("DropArea", Some("files"));
        target.set_property("accept-files", true.into());
        root.children.push(target);
        for host in [
            MacOS::CAPABILITIES,
            IOS::CAPABILITIES,
            Android::CAPABILITIES,
        ] {
            assert!(host.accepts_files(&root));
            for key in ["visible", "enabled"] {
                let mut blocked = root.clone();
                blocked.set_property(key, false.into());
                assert!(!host.accepts_files(&blocked));
            }
        }
        assert!(!Windows::CAPABILITIES.accepts_files(&root));
        let field = Node::new("TextEdit", Some("notes"));
        assert!(IOS::CAPABILITIES.needs_drop_bridge(&field));
        assert!(!MacOS::CAPABILITIES.needs_drop_bridge(&field));
        assert!(!IOS::CAPABILITIES.accepts_files(&field));
    }

    #[test]
    fn dpi_and_callback_lifetime_belong_to_one_native_window() {
        let mut first = WindowSession::new(1.0);
        let second = WindowSession::new(2.0);
        let queued = first.ticket();
        let other = second.ticket();
        assert!(first.update_scale(1.25));
        assert_eq!(
            first.logical_point(125., 50.).map(|p| (p.x, p.y)),
            Some((100., 40.))
        );
        assert_eq!(
            second.logical_point(125., 50.).map(|p| (p.x, p.y)),
            Some((62.5, 25.))
        );
        for invalid in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(!first.update_scale(invalid));
        }
        assert_eq!(first.logical_point(125., 50.).map(|p| p.x), Some(100.));
        assert!(first.logical_point(f64::NAN, 1.).is_none());
        assert!(!queued.expired());
        drop(first);
        let resumed = WindowSession::new(2.);
        assert!(queued.expired());
        assert!(!resumed.ticket().expired() && !other.expired());
    }
}
