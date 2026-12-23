//! Permission, device service, navigation and notification requests.
use super::*;

impl<C: Component> Application<C> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_mobile_permission(&mut self, request: permission::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::permission(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::permissions::present(request, state.ios_modal_queue.clone());
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_observe_permission(&mut self, request: permission::Observation) {
        if let Some(events) = self.events.clone() {
            let _ = self.tasks.spawn(permission::observe(
                request,
                events,
                self.permission_ready.subscribe(),
            ));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_location_authorization(
        &mut self,
        reply: permission::SettingResult<LocationAuthorization>,
    ) {
        let result = self
            .state
            .as_ref()
            .ok_or_else(|| "the window is unavailable".into())
            .and_then(|_state| {
                #[cfg(target_os = "android")]
                return android::location::authorization(&_state.android_app);
                #[cfg(target_os = "ios")]
                return ios::location::authorization();
            });
        let _ = reply.send(result);
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_notification_settings(
        &mut self,
        reply: permission::SettingResult<MobileNotificationSettings>,
    ) {
        if let Some(_state) = &self.state {
            #[cfg(target_os = "android")]
            let _ = reply.send(android::notifications::settings(&_state.android_app));
            #[cfg(target_os = "ios")]
            let _ = self.tasks.spawn(async move {
                let _ = reply.send(ios::notifications::settings().await);
            });
        } else {
            let _ = reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_refresh_permissions(&mut self) {
        let ready = *self.permission_ready.borrow();
        if ready {
            self.permission_ready.send_replace(true);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_authenticate_device(&mut self, request: device_authentication::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task =
                android::native_dialog::authenticate_device(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::device_authentication::present(request, state.ios_modal_queue.clone());
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_current_location(&mut self, request: location::Request) {
        if let Some(_state) = &self.state {
            #[cfg(target_os = "android")]
            let fix = android::location::current(_state.android_app.clone());
            #[cfg(target_os = "ios")]
            let fix = ios::location::current();
            let _ = self.tasks.spawn(request.run(fix));
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_watch_location(&mut self, request: location::WatchRequest) {
        if let Some(_state) = &self.state {
            let updates = request.updates.clone();
            #[cfg(target_os = "android")]
            let source =
                android::location::watch(_state.android_app.clone(), request.distance, updates);
            #[cfg(target_os = "ios")]
            let source = ios::location::watch(request.distance, updates);
            let _ = self.tasks.spawn(request.run(source));
        } else {
            let _ = request
                .updates
                .send(Some(Err("the window is unavailable".into())));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_mobile_navigation(&mut self, request: mobile_navigation::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task =
                android::native_dialog::mobile_navigation(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::application::open_external(request, state.ios_modal_queue.clone());
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_haptic_feedback(&mut self, feedback: HapticFeedback) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            haptics::android(&state.android_app, feedback);
            #[cfg(target_os = "ios")]
            if let Some(view) = ios::view(&state.window) {
                haptics::ios(view, feedback);
            }
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_screen_orientation(&mut self, orientation: ScreenOrientation) {
        self.screen_orientation = orientation;
        if let Some(state) = &self.state {
            state.apply_screen_orientation(orientation);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_mobile_system_bars(&mut self, options: MobileSystemBars) {
        if self.mobile_system_bars.replace(options) != Some(options)
            && let Some(state) = &self.state
        {
            state.apply_mobile_system_bars(options);
            #[cfg(target_os = "ios")]
            {
                self.publish_viewport();
                self.relayout();
            }
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_screen_privacy(&mut self, enabled: bool) {
        if self.screen_privacy != enabled {
            self.screen_privacy = enabled;
            if let Some(state) = &mut self.state {
                state.apply_screen_privacy(enabled);
            }
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_local_notification(&mut self, request: local_notification::Request) {
        if let Some(_state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::notifications::present(request, _state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::notifications::present(request);
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }
}
