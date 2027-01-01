//! Route gamepad, lifecycle, and document events to active windows.

use super::*;

impl DesktopRuntime {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub(super) fn sync_gamepad_target(&mut self) {
        let target = if self.resumed {
            self.windows.iter().find_map(|(&key, window)| {
                window.gamepad_target().map(|generation| (key, generation))
            })
        } else {
            None
        };
        if self.gamepad_target == target {
            return;
        }

        let previous = std::mem::replace(&mut self.gamepad_target, target);
        #[cfg(target_os = "macos")]
        {
            self.gamepad_epoch = self.gamepad_epoch.wrapping_add(1);
        }
        if let Some(previous_monitor) = self.gamepad.take() {
            let disconnects = previous_monitor.stop();
            if let Some((key, generation)) = previous
                && let Some(window) = self.windows.get_mut(&key)
            {
                for event in disconnects {
                    if window.source_generation() != generation {
                        break;
                    }
                    window.gamepad_changed(event);
                }
            }
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if target.is_some() {
            self.gamepad = GamepadMonitor::new();
        }
        #[cfg(target_os = "macos")]
        if let Some((key, generation)) = target
            && let Some(window) = self.windows.get_mut(&key)
        {
            let proxy = self.commands.proxy.clone();
            let epoch = self.gamepad_epoch;
            self.gamepad = GamepadMonitor::new(move |change| {
                let _ = proxy.send_event(DesktopEvent::Gamepad(macos_gamepad::Message {
                    epoch,
                    change,
                }));
            });
            if let Some(monitor) = &mut self.gamepad {
                for event in monitor.discover() {
                    if window.source_generation() != generation {
                        break;
                    }
                    window.gamepad_changed(event);
                }
            }
        }
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub(super) fn poll_gamepad(&mut self, now: Instant) -> Option<Instant> {
        let (key, generation) = self.gamepad_target?;
        let window = self.windows.get_mut(&key)?;
        let (changes, deadline) = self.gamepad.as_mut()?.poll(now);
        for event in changes {
            if window.source_generation() != generation {
                break;
            }
            window.gamepad_changed(event);
        }
        Some(deadline)
    }

    pub(super) fn register_event_loop(&self) -> Result<EventLoopRegistration, String> {
        let callbacks = self.callbacks.clone();
        EventLoopRegistration::new(move |callback| {
            callbacks.try_push(callback).map_err(|error| match error {
                TrySendError::Full(_) => EventLoopError::QueueFull,
                TrySendError::Disconnected(_) => EventLoopError::NotRunning,
            })
        })
        .map_err(|error| error.to_string())
    }

    pub(super) fn invoke_callbacks(&mut self) {
        let _scope = self.tasks.enter();
        let callbacks = self.callbacks.take_batch();
        if callbacks.is_empty() {
            return;
        }
        for callback in callbacks {
            callback();
        }
        self.refresh_windows();
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn apply_session_state(&mut self, bytes: &[u8]) {
        if self.pending_open_requests.is_none() {
            return;
        }
        let session = self.commands.session_state.borrow().clone();
        if let Some(session) = session {
            let _scope = self.tasks.enter();
            session.restore(bytes);
            self.refresh_windows();
        }
        self.finish_session_startup();
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn finish_session_startup(&mut self) {
        let Some(pending) = self.pending_open_requests.take() else {
            return;
        };
        if let Some(session) = self.commands.session_state.borrow().as_ref() {
            session.finish_startup();
        }
        for request in pending {
            self.deliver_open_request(request);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn receive_open_request(&mut self, request: MobileOpenRequest) {
        // The platform can deliver launch input before the saved scene is available.
        let request = match (
            self.pending_open_requests.as_mut(),
            self.commands.session_state.borrow().as_ref(),
        ) {
            (Some(pending), Some(session)) => session.defer_open_request(request, pending),
            _ => Some(request),
        };
        if let Some(request) = request {
            self.deliver_open_request(request);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn deliver_open_request(&mut self, request: MobileOpenRequest) {
        match request {
            MobileOpenRequest::Url(url) => self.deliver_url(url),
            MobileOpenRequest::Documents(files) => self.enqueue_documents(files),
        }
    }

    pub(super) fn refresh_windows(&mut self) {
        for window in self.windows.values_mut() {
            window.refresh_after_desktop_update();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn publish_application_state(&mut self, state: ApplicationState) {
        if self
            .commands
            .application_state
            .send_if_modified(|previous| {
                if *previous == state {
                    return false;
                }
                *previous = state;
                true
            })
        {
            self.sync_screen_awake();
            #[cfg(target_os = "ios")]
            self.commands
                .motion
                .set_active(state == ApplicationState::Active);
            if state == ApplicationState::Background {
                self.trim_render_caches();
                #[cfg(target_os = "ios")]
                crate::ios::speech::stop();
            }
            let handler = self.commands.state_handler.borrow().clone();
            let _scope = self.tasks.enter();
            self.commands
                .foreground
                .set_active(state == ApplicationState::Active);
            for window in self.windows.values_mut() {
                window.publish_application_state(state, true);
            }
            if let Some(handler) = handler {
                handler(state);
            }
            self.refresh_windows();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn trim_render_caches(&mut self) {
        // Android may destroy the window surface before reporting background.
        Renderer::trim_shared_image_cache();
        for window in self.windows.values_mut() {
            window.trim_render_caches();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn sync_screen_awake(&mut self) {
        let active =
            self.resumed && *self.commands.application_state.borrow() == ApplicationState::Active;
        if let Err(error) = self
            .idle_timer
            .set_awake(self.screen_awake.effective(active))
        {
            eprintln!("XRack screen awake: {error}");
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn deliver_url(&mut self, url: String) {
        let handler = self.commands.url_handler.borrow().clone();
        if let Some(handler) = handler {
            let _scope = self.tasks.enter();
            handler(&url);
            self.refresh_windows();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn enqueue_documents(&mut self, files: crate::open_documents::Documents) {
        let delivery = self
            .commands
            .documents_handler
            .borrow()
            .as_ref()
            .map(|(limit, handler)| (*limit, handler.delivery_mode()));
        if let Some((inbox, (limit, mode))) = self.document_inbox.as_ref().zip(delivery)
            && let Err(error) = inbox.try_send((files, limit, mode))
        {
            let message = match error {
                std::sync::mpsc::TrySendError::Full(_) => {
                    "The document inbox is full. Open the files again after the current import."
                }
                std::sync::mpsc::TrySendError::Disconnected(_) => {
                    "The document import worker has stopped."
                }
            };
            use crate::open_documents::{Delivery, DeliveryMode};
            self.deliver_documents(match mode {
                DeliveryMode::Temporary => Delivery::Temporary(Err(message.into())),
                #[cfg(target_os = "android")]
                DeliveryMode::ShareInbox => Delivery::Saved(Err(message.into())),
            });
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn deliver_documents(&mut self, outcome: crate::open_documents::Delivery) {
        use crate::open_documents::Delivery;
        let handler = self
            .commands
            .documents_handler
            .borrow()
            .as_ref()
            .map(|(_, handler)| handler.clone());
        if let Some(handler) = handler {
            let _scope = self.tasks.enter();
            match (handler, outcome) {
                (DocumentsHandler::Temporary(handler), Delivery::Temporary(result)) => {
                    handler(result)
                }
                #[cfg(target_os = "android")]
                (DocumentsHandler::ShareInbox(handler), Delivery::Saved(result)) => handler(result),
                #[cfg(target_os = "android")]
                _ => return,
            }
            self.refresh_windows();
        }
    }
}
