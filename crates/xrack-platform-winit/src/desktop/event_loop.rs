//! Dispatch platform events, window updates, and idle work.

use super::*;

impl ApplicationHandler<DesktopEvent> for DesktopRuntime {
    #[cfg(target_os = "android")]
    fn application_state_changed(&mut self, state: ApplicationState) {
        self.publish_application_state(state);
    }

    #[cfg(target_os = "android")]
    fn capture_session_state(&mut self) -> Option<Vec<u8>> {
        let session = self.commands.session_state.borrow().clone()?;
        let _scope = self.tasks.enter();
        session.capture()
    }

    #[cfg(target_os = "android")]
    fn restore_initial_session_state(&mut self, bytes: Option<Vec<u8>>) {
        if let Some(bytes) = bytes {
            self.apply_session_state(&bytes);
        } else {
            self.finish_session_startup();
        }
    }

    #[cfg(target_os = "android")]
    fn new_events(&mut self) {
        let started_at = Instant::now();
        for window in self.windows.values_mut() {
            window.begin_input_batch(started_at);
        }
    }

    #[cfg(target_os = "android")]
    fn android_event(&mut self, event_loop: &ActiveEventLoop, event: AndroidEvent) {
        if matches!(&event, AndroidEvent::ConfigurationChanged)
            && let Ok(tags) =
                crate::android::application::preferred_locale_tags(event_loop.android_app())
            && self.commands.locale.set_system_locales(tags.split(','))
        {
            self.refresh_windows();
        }
        if let Some(&key) = self.native.get(&WindowId::dummy())
            && let Some(window) = self.windows.get_mut(&key)
        {
            window.android_event(event);
            if let Some(error) = window.take_error() {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
            self.exit_if_empty(event_loop);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Ok(tags) =
            crate::android::application::preferred_locale_tags(event_loop.android_app())
        {
            self.commands.locale.set_system_locales(tags.split(','));
        }
        self.resumed = true;
        self.apply_commands(event_loop);
        #[cfg(target_os = "ios")]
        for window in self.windows.values_mut() {
            window.set_ios_application_active(true);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn memory_warning(&mut self, _: &ActiveEventLoop) {
        self.trim_render_caches();
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.resumed = false;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.sync_gamepad_target();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_screen_awake();
        for tray in self.trays.values_mut() {
            tray.suspend();
        }
        // Winit delivers UIKit's WillResignActive as Suspended. System sheets
        // can send that notification without putting the app in the background.
        #[cfg(target_os = "ios")]
        for window in self.windows.values_mut().rev() {
            window.set_ios_application_active(false);
        }
        #[cfg(not(target_os = "ios"))]
        {
            self.native.clear();
            for window in self.windows.values_mut().rev() {
                window.suspend();
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.resumed = false;
            self.sync_screen_awake();
        }
        self.callbacks.close();
        self.tasks.close();
        self.commands.closed.set(true);
        self.commands.pending.take();
        self.trays.clear();
        for window in self.windows.values_mut().rev() {
            window.close();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DesktopEvent) {
        let (key, event) = match event {
            DesktopEvent::Commands => {
                self.apply_commands(event_loop);
                return;
            }
            DesktopEvent::InvokeCallbacks => {
                self.invoke_callbacks();
                return;
            }
            DesktopEvent::PollTasks => {
                let _scope = self.tasks.enter();
                if self.tasks.poll_ready() {
                    self.refresh_windows();
                }
                return;
            }
            #[cfg(target_os = "macos")]
            DesktopEvent::Gamepad(message) => {
                self.sync_gamepad_target();
                if message.epoch == self.gamepad_epoch
                    && let Some((key, generation)) = self.gamepad_target
                    && let Some(window) = self.windows.get_mut(&key)
                    && let Some(monitor) = &mut self.gamepad
                {
                    monitor.update(message.change, |event| {
                        if window.source_generation() == generation {
                            window.gamepad_changed(event);
                        }
                    });
                }
                return;
            }
            #[cfg(target_os = "ios")]
            DesktopEvent::ApplicationState(state) => {
                if state == ApplicationState::Active {
                    self.finish_session_startup();
                    if self
                        .commands
                        .locale
                        .set_system_locales(crate::ios_preferred_locales())
                    {
                        self.refresh_windows();
                    }
                }
                self.publish_application_state(state);
                return;
            }
            #[cfg(target_os = "android")]
            DesktopEvent::TrimRenderCaches => {
                self.trim_render_caches();
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::OpenUrl(url) => {
                self.receive_open_request(MobileOpenRequest::Url(url));
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::OpenDocuments(files) => {
                self.receive_open_request(MobileOpenRequest::Documents(files));
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::DocumentsReady(outcome) => {
                self.deliver_documents(outcome);
                return;
            }
            #[cfg(target_os = "ios")]
            DesktopEvent::RestoreSessionState(bytes) => {
                self.apply_session_state(&bytes);
                return;
            }
            // A window may be recreated after an OS reply was posted but
            // before it reached this queue. Application tasks have no ticket.
            DesktopEvent::Window(key, ticket, event) => {
                if ticket.as_ref().is_some_and(crate::host::Ticket::expired) {
                    return;
                }
                (key, event)
            }
            DesktopEvent::Tray(key, event) => {
                match event {
                    TrayEvent::Activated(event) if self.resumed && self.sync_tray(key) => {
                        if let Some(tray) = self.trays.get_mut(&key) {
                            tray.activate(event);
                        }
                        self.sync_tray(key);
                    }
                    TrayEvent::PollTasks => {
                        if let Some(tray) = self.trays.get(&key) {
                            tray.poll_tasks();
                        }
                        if self.resumed {
                            self.sync_tray(key);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    TrayEvent::Failed { mount, error }
                        if self
                            .trays
                            .get(&key)
                            .is_some_and(|tray| tray.has_mount(mount)) =>
                    {
                        self.error.get_or_insert(error);
                        self.trays.remove(&key);
                        self.exit_if_empty(event_loop);
                    }
                    #[cfg(target_os = "windows")]
                    TrayEvent::ContextMenu { mount, anchor }
                        if self.resumed && self.sync_tray(key) =>
                    {
                        if let Some(tray) = self.trays.get(&key) {
                            tray.request_menu(mount, anchor);
                        }
                    }
                    #[cfg(target_os = "windows")]
                    TrayEvent::Restore {
                        mount,
                        taskbar_created,
                    } if self.resumed && self.sync_tray(key) => {
                        if let Some(tray) = self.trays.get_mut(&key)
                            && let Err(error) = tray.restore(mount, taskbar_created)
                        {
                            self.error.get_or_insert(error);
                            self.trays.remove(&key);
                        }
                    }
                    _ => {}
                }
                return;
            }
        };
        if let Some(window) = self.windows.get_mut(&key) {
            window.user_event(event);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(&key) = self.native.get(&id) else {
            return;
        };
        #[cfg(target_os = "ios")]
        if matches!(event, WindowEvent::Occluded(true)) {
            // iOS reports DidEnterBackground via Occluded. Discard transient
            // input and release graphics at that point.
            self.native.remove(&id);
            if let Some(window) = self.windows.get_mut(&key) {
                window.suspend();
            }
            return;
        }
        #[cfg(target_os = "ios")]
        if !self.resumed && matches!(event, WindowEvent::RedrawRequested) {
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let gamepad_focus_changed =
            matches!(event, WindowEvent::Focused(_) | WindowEvent::Occluded(_));
        if matches!(event, WindowEvent::CloseRequested) {
            self.request_close(key);
        } else if matches!(event, WindowEvent::Destroyed) {
            self.finish_close(key);
        } else if let Some(window) = self.windows.get_mut(&key) {
            window.window_event(id, event);
            if let Some(error) = window.take_error() {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if gamepad_focus_changed {
            self.sync_gamepad_target();
        }
        self.sync_trays();
        self.exit_if_empty(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.consume_close_requests();
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.sync_gamepad_target();
        let now = Instant::now();
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let gamepad_deadline = self.poll_gamepad(now);
        for window in self.windows.values_mut() {
            window.tick(now);
        }
        let closes = self.consume_close_requests();
        let deadline = self
            .windows
            .values_mut()
            .filter_map(|window| window.refresh_deadline(now))
            .min();
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let deadline = deadline.into_iter().chain(gamepad_deadline).min();
        self.sync_secondary_windows(event_loop);
        self.sync_trays();
        event_loop.set_control_flow(if closes {
            // A close handler can request closure of another window.
            ControlFlow::Poll
        } else {
            deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
        self.exit_if_empty(event_loop);
    }
}
