use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn process_user_event(&mut self, event: UserEvent) {
        let processed = match event {
            #[cfg(target_os = "macos")]
            UserEvent::FrameRetired => {
                if let Some(state) = &self.state
                    && state.game_pacer.is_some()
                {
                    self.animation_wake = None;
                    state.window.request_redraw();
                }
                return;
            }
            #[cfg(target_os = "macos")]
            UserEvent::DrawableReady(signal) => {
                if let Some(state) = &self.state
                    && let Some(wait) = state.game_pacer.as_ref().and_then(|p| p.drawable.as_ref())
                    && wait.task.matches(&signal)
                {
                    state.window.request_redraw();
                }
                return;
            }
            UserEvent::PollTasks => self.tasks.poll_ready(),
            UserEvent::WebView(command) => {
                let window = self.state.as_ref().map(|state| state.window.as_ref());
                self.web_views.command(window, command);
                if let Some(window) = window {
                    if let Some(layout) = self.frame.layout() {
                        self.web_views.sync(
                            self.frame.scene(),
                            layout,
                            &self.input,
                            window.scale_factor(),
                        );
                    }
                    window.request_redraw();
                }
                false
            }
            UserEvent::Clipboard(reply) => {
                self.finish_clipboard(reply);
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::FileDrag(command) => {
                self.file_drags.command(command);
                if let Some(state) = &self.state {
                    if let Some(layout) = self.frame.layout() {
                        self.file_drags.sync(
                            &state.window,
                            self.frame.scene(),
                            layout,
                            &self.input,
                        );
                    }
                    state.window.request_redraw();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosReadClipboard(id) => {
                self.read_ios_clipboard(id);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosText(edit) => {
                self.commit_ios_text(edit);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextMenu(session, item) => {
                let menu = self
                    .state
                    .as_ref()
                    .and_then(|state| state.ios_edit_menu.as_ref())
                    .and_then(|menu| menu.take(session));
                if let Some(menu) = menu {
                    if let (Some(layout), Some(item)) = (self.frame.layout(), item)
                        && self.ios_application_active
                        && let Some(action) = self.input.native_text_menu_input(
                            menu,
                            self.frame.scene(),
                            layout,
                            item,
                        )
                    {
                        self.apply_control(action);
                    } else {
                        self.update_accessibility();
                    }
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosControlKey(event, modifiers, modifier_key) => {
                self.modifiers = modifiers;
                if let Some(key) = modifier_key {
                    self.ios_held_modifiers.update(key, event.state);
                    let flag = key.flag();
                    self.modifiers
                        .set(flag, self.ios_held_modifiers.flags().contains(flag));
                }
                self.keyboard_input(&event, false);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyCancelled => {
                self.modifiers = ModifiersState::empty();
                self.ios_held_modifiers = Default::default();
                self.ios_edit_menu_escape_pressed = false;
                self.input.cancel_press();
                self.update_editor();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosPointer(event) => {
                self.ios_pointer_event(event);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosContentGeometryChanged => {
                self.publish_viewport();
                self.relayout();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyboardTransition(duration) => {
                if self.ios_application_active
                    && let Some(state) = &mut self.state
                {
                    state.ios_keyboard_deadline = duration
                        .filter(|duration| !duration.is_zero())
                        .and_then(|duration| Instant::now().checked_add(duration));
                    if state.ios_keyboard_deadline.is_some() {
                        state.request_display_frame(&mut self.animation_wake);
                    }
                    self.publish_viewport();
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAccessibilityPreferencesChanged => {
                if self.sync_ios_accessibility_preferences() {
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAppearanceChanged => {
                self.sync_ios_appearance();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSceneActive(active) => {
                if !active && let Some(monitor) = &mut self.submission_monitor {
                    monitor.reset();
                }
                self.set_ios_application_active(active);
                if active
                    && self.screen_orientation != ScreenOrientation::System
                    && let Some(state) = &self.state
                {
                    state.apply_screen_orientation(self.screen_orientation);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ObserveSubmissions(monitor) => {
                self.submission_monitor = monitor;
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SetAnimationFrameRate(rate) => {
                if let Some(monitor) = &mut self.submission_monitor {
                    monitor.reset();
                }
                self.animation_frame_rate = rate;
                if let Some(state) = &mut self.state
                    && state.animation_rate.set(rate)
                {
                    state.request_animation_frame(&mut self.animation_wake);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::RenderOnDisplayLink(enabled) => {
                self.render_on_display_link = enabled;
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosDisplayFrame => {
                if self.ios_application_active
                    && let Some(state) = &mut self.state
                    && let Some(clock) = &state.ios_frame_clock
                    && state
                        ._ios_scene_binding
                        .as_mut()
                        .is_some_and(|b| b.display_tick())
                {
                    clock.request();
                    return;
                }
                if self.ios_application_active {
                    self.advance_ios_keyboard_geometry();
                }
                if self.ios_application_active && self.ios_frame_callbacks.is_none() {
                    self.ios_frame_callbacks = self.mobile_display_frame();
                    if self.ios_frame_callbacks.is_some() && self.state.is_some() {
                        // The display link already delivered this frame to the
                        // event loop. Requesting a UIKit paint can wait another
                        // refresh. Consume the same prepared callbacks once.
                        if self.render_on_display_link {
                            if let Err(error) = self.redraw(false) {
                                self.fail(error);
                            }
                        } else if let Some(state) = &self.state {
                            state.window.request_redraw();
                        }
                    }
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosScrollToTop => {
                if self.ios_application_active
                    && let Some(layout) = self.frame.layout()
                    && self.input.scroll_to_top(self.frame.scene(), layout)
                {
                    self.relayout_with_caret(false);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosBackRequested(request) => {
                if self.ios_application_active {
                    self.perform_accessibility_escape(request);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosBackGesture(gesture) => {
                let changed = match gesture {
                    ios::back::Gesture::Move {
                        request,
                        displacement,
                    } if self.ios_application_active
                        && self.accessibility_escape().as_ref() == Some(&request) =>
                    {
                        match request {
                            AccessibilityEscape::Control {
                                target,
                                action: ControlAction::StackBack { .. },
                            } => self.input.follow_system_back(
                                self.frame.scene(),
                                &target.path,
                                displacement,
                            ),
                            _ => false,
                        }
                    }
                    ios::back::Gesture::Move { .. } => self.input.discard_system_back(),
                    ios::back::Gesture::End(request) => {
                        let changed = if self.ios_application_active {
                            self.input.finish_system_back(request.is_some())
                        } else {
                            self.input.discard_system_back()
                        };
                        if self.ios_application_active
                            && let Some(request) = request
                        {
                            self.perform_accessibility_escape(request);
                        }
                        changed
                    }
                };
                if changed && let Some(state) = &self.state {
                    state.window.request_redraw();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTransfer(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectDirectory(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosOpenDocument(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectContact(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::select_contact(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_contact(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScanBarcode(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::scan_barcode(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::scan_barcode(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PrintPdf(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::print_pdf(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::print_pdf(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PreviewFile(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::preview_file(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::preview_file(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::EditCalendarEvent(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::edit_calendar_event(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::edit_calendar_event(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectDateTime(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::select_date_time(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_date_time(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectMedia(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::select_media(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_media(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectColor(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            UserEvent::NativeDialogFinished { id, result } => {
                self.native_dialogs.complete(id, result)
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFoldersImported { id, folders } => {
                if self.state.is_some() {
                    let live = self.native_dialogs.is_active_request_live(id);
                    let completed = self
                        .native_dialogs
                        .complete(id, NativeDialogResult::Files(folders.paths));
                    if live && completed {
                        self.imported_folders.push(folders.directory);
                    }
                    completed
                } else {
                    self.native_dialogs
                        .complete(id, NativeDialogResult::Abandoned)
                }
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidDocumentsImported { id, mut files } => {
                let live = self.native_dialogs.is_active_request_live(id);
                let result = NativeDialogResult::Files(std::mem::take(&mut files.paths));
                let completed = self.native_dialogs.complete(id, result);
                if live
                    && completed
                    && let Some(directory) = files.retain()
                {
                    self.imported_folders.push(directory);
                }
                completed
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidSystem(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(request.present(state.android_app.clone()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobilePermission(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::permission(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::permissions::present(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ObservePermission(request) => {
                if let Some(events) = self.events.clone() {
                    let _ = self.tasks.spawn(permission::observe(
                        request,
                        events,
                        self.permission_ready.subscribe(),
                    ));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocationAuthorization(reply) => {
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
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::NotificationSettings(reply) => {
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
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RefreshPermissions => {
                let ready = *self.permission_ready.borrow();
                if ready {
                    self.permission_ready.send_replace(true);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::AuthenticateDevice(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::authenticate_device(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task =
                        ios::device_authentication::present(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CurrentLocation(request) => {
                if let Some(_state) = &self.state {
                    #[cfg(target_os = "android")]
                    let fix = android::location::current(_state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let fix = ios::location::current();
                    let _ = self.tasks.spawn(request.run(fix));
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::WatchLocation(request) => {
                if let Some(_state) = &self.state {
                    let updates = request.updates.clone();
                    #[cfg(target_os = "android")]
                    let source = android::location::watch(
                        _state.android_app.clone(),
                        request.distance,
                        updates,
                    );
                    #[cfg(target_os = "ios")]
                    let source = ios::location::watch(request.distance, updates);
                    let _ = self.tasks.spawn(request.run(source));
                } else {
                    let _ = request
                        .updates
                        .send(Some(Err("the window is unavailable".into())));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileNavigation(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::mobile_navigation(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task =
                        ios::application::open_external(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::HapticFeedback(feedback) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    haptics::android(&state.android_app, feedback);
                    #[cfg(target_os = "ios")]
                    if let Some(view) = ios::view(&state.window) {
                        haptics::ios(view, feedback);
                    }
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenOrientation(orientation) => {
                self.screen_orientation = orientation;
                if let Some(state) = &self.state {
                    state.apply_screen_orientation(orientation);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileSystemBars(options) => {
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
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenPrivacy(enabled) => {
                if self.screen_privacy != enabled {
                    self.screen_privacy = enabled;
                    if let Some(state) = &mut self.state {
                        state.apply_screen_privacy(enabled);
                    }
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CapturePhoto(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::capture_photo(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::capture_photo(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RecordVideo(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::record_video(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::record_video(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SaveToPhotoLibrary(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::save_to_photo_library(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::photo_library::save(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocalNotification(request) => {
                if let Some(_state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::notifications::present(request, _state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::notifications::present(request);
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidText(edit) => {
                self.commit_android_text(edit);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAutofill { token, changes } => {
                self.commit_android_autofill(token, changes);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidGeometry { token, insets } => {
                if let Some(state) = self.state.as_mut()
                    && state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                    && state.android_insets != insets
                {
                    state.android_insets = insets;
                    self.publish_viewport();
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAppearance {
                token,
                appearance,
                font_scale,
            } => {
                if self.state.as_ref().is_some_and(|state| {
                    state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                }) {
                    self.update_android_appearance(appearance, font_scale);
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidBack {
                token,
                phase,
                progress,
            } => {
                let current = self.state.as_ref().is_some_and(|state| {
                    state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                });
                if !current {
                    return;
                }
                match phase {
                    0 => {
                        self.discard_android_back_gesture();
                        self.android_back_gesture =
                            self.android_back_target().map(|target| AndroidBackGesture {
                                target,
                                contact: None,
                                system_progress: false,
                            });
                        if self.android_back_gesture.is_some() {
                            self.cancel_drag();
                            self.cancel_direct_scroll();
                            self.cancel_scale_rotate();
                            self.cancel_all_pointers();
                        }
                    }
                    1 => {
                        self.finish_android_back_gesture(false);
                    }
                    2 => {
                        if let Some(target) = self.finish_android_back_gesture(true)
                            && self.android_back_target().as_ref() == Some(&target)
                        {
                            self.perform_android_back(target);
                        }
                    }
                    3 => {
                        if let Some(target) = self.android_back_target() {
                            self.perform_android_back(target);
                        } else if let Some(input) = self
                            .state
                            .as_ref()
                            .and_then(|state| state.android_text.as_ref())
                            && let Err(error) = input.finish_system_back()
                        {
                            eprintln!("XRack Android back: {error}");
                        }
                    }
                    4 => self.android_back_progress(progress),
                    _ => {}
                }
                false
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            UserEvent::NativeFileDrag { window, input } => {
                self.update_native_file_drag(window, input);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidFileDrop(token, event) => {
                self.android_file_drop(token, event);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFilesCopied {
                window,
                input,
                directory,
            } => {
                if self.update_native_file_drag(window, input)
                    && let Some(bridge) = self
                        .state
                        .as_mut()
                        .and_then(|state| state.file_drop.as_mut())
                {
                    bridge.keep(directory);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropStarted {
                window,
                sequence,
                point,
                target,
            } => {
                self.start_ios_text_drop(window, sequence, point, target);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropLoaded {
                window,
                sequence,
                text,
            } => {
                self.finish_ios_text_drop(window, sequence, text);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDragStarted(window) => {
                if let Some(state) = self
                    .state
                    .as_ref()
                    .filter(|state| state.window.id() == window)
                {
                    if let Some(menu) = &state.ios_edit_menu {
                        menu.dismiss();
                    }
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectedTextHeld {
                window,
                target,
                context,
                point,
            } => {
                if self.ios_application_active
                    && self.state.as_ref().is_some_and(|state| {
                        state.window.id() == window && state.window.has_focus()
                    })
                    && context.is_current(&self.input, self.frame.scene())
                {
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                    self.input.set_touch_selection_handles(true);
                    self.open_touch_selection_menu(target, point);
                    self.update_editor();
                }
                false
            }
            #[cfg(not(target_os = "android"))]
            UserEvent::Accessibility(event) => {
                self.accessibility_event(event);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibility(token, event) => {
                if self
                    .state
                    .as_ref()
                    .is_some_and(|state| state.accessibility.owns_token(token))
                {
                    self.accessibility_event(event);
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibilitySelection(request) => {
                self.apply_android_accessibility_selection(request);
                false
            }
        };
        if processed {
            self.refresh_after_update(false);
        }
    }
}
