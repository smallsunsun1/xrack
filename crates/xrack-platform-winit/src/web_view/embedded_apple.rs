//! A WebKit overlay hosted by an SDK UIView instead of a winit window.

use super::{
    MAX_MESSAGE_BYTES, MountedView, NativeView, Origin, WebViewOptions, WebViewStatus,
    message_script,
};
use std::{ffi::c_void, ptr::NonNull};
use xrack_layout::Rect;

/// Main-thread WebKit overlay whose geometry comes from a prepared XRack frame.
pub struct EmbeddedAppleWebView(MountedView);

impl EmbeddedAppleWebView {
    pub fn new(options: WebViewOptions) -> Result<Self, String> {
        let bridge = super::Bridge::new(&options)?;
        Ok(Self(MountedView {
            native: None,
            anchor: options.anchor,
            url: options.url,
            bridge,
        }))
    }

    pub fn anchor(&self) -> &str {
        &self.0.anchor
    }

    /// # Safety
    /// The pointer must reference a live UIView on its owning UIKit thread.
    pub unsafe fn synchronize(
        &mut self,
        parent: NonNull<c_void>,
        bounds: Option<Rect>,
    ) -> Result<bool, String> {
        let view = &mut self.0;
        if bounds.is_some() && view.native.is_none() {
            // SAFETY: The parent is supplied by the owning UIKit SDK view.
            view.native =
                Some(unsafe { NativeView::embedded(parent, &view.url, view.bridge.clone()) }?);
        }
        view.native
            .as_mut()
            .map_or(Ok(false), |native| native.place(bounds, 1.0))
    }

    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        Origin::parse(url)?;
        if let Some(native) = &self.0.native {
            native.navigate(url)?;
        }
        self.0.url = url.into();
        Ok(())
    }

    pub fn post_message(&self, text: &str) -> Result<(), String> {
        let view = &self.0;
        let origin = view
            .bridge
            .origin()
            .ok_or("WebView messages are disabled")?;
        let native = view
            .native
            .as_ref()
            .ok_or("WebView is waiting for a visible anchor")?;
        if text.len() > MAX_MESSAGE_BYTES {
            return Err("WebView message exceeds 64 KiB".into());
        }
        native.evaluate(&message_script(origin, text))
    }

    pub fn take_message(&self) -> Option<String> {
        let mut state = self.0.bridge.state();
        if state.status == WebViewStatus::Mounted {
            state.messages.pop_front()
        } else {
            None
        }
    }

    pub fn suspend(&mut self) {
        self.0.suspend();
    }
}
