use super::*;

impl<C: Component> HostedWindow for Application<C> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn publish_application_state(&mut self, state: ApplicationState, notify: bool) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.publish_application_state(state, notify);
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_target(&self) -> Option<u64> {
        (!self.gamepad_occluded
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.window.has_focus())
            && self.component.accepts_gamepad())
        .then(|| self.component.source_generation())
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn source_generation(&self) -> u64 {
        self.component.source_generation()
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_changed(&mut self, event: xrack_runtime::GamepadEvent) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.gamepad_changed(event);
        self.refresh_dependencies();
    }

    fn refresh_after_desktop_update(&mut self) {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.refresh_after_update(false);
        if let Some(state) = &mut self.state
            && state
                .renderer
                .sync_scene_render_extensions(self.frame.scene())
        {
            state.window.request_redraw();
        }
        if let Some(inspector) = self.component.window_inspector(&self.base_scene) {
            inspector.answer_text(&self.base_scene, |query| {
                let state = self.state.as_ref().ok_or("NOT_CAPTURED")?;
                let layout = self.frame.layout().ok_or("NOT_CAPTURED")?;
                let source = self.base_scene.at_path(&query.path).ok_or("NOT_FOUND")?;
                let current = self
                    .frame
                    .scene()
                    .at_path(&query.path)
                    .ok_or("NOT_CAPTURED")?;
                if source.kind != current.kind
                    || source.element_id() != current.element_id()
                    || source.text_document_revision() != current.text_document_revision()
                    || self.base_scene.row_key_at(&query.path)
                        != self.frame.scene().row_key_at(&query.path)
                {
                    return Err("REVISION_CONFLICT");
                }
                state.renderer.text.inspect_text(
                    self.frame.scene(),
                    layout,
                    &self.input,
                    &query.path,
                    query.offset,
                    query.limit,
                )
            });
        }
        if let Some(inspector) = self.component.window_inspector(&self.base_scene)
            && let Some(input) = inspector.take_input()
        {
            let started_at = Instant::now();
            let result = self.apply_inspection_input(&inspector, input.action);
            if result.is_ok() && inspector.profiling() {
                self.profile_input_at = Some(started_at);
            }
            let _ = input.reply.send(result);
        }
        if let Some(state) = &mut self.state {
            let revision = self
                .component
                .window_inspector(&self.base_scene)
                .map(|inspector| inspector.revision());
            if state.inspection_revision != revision {
                state.inspection_revision = revision;
                state.window.request_redraw();
            }
        }
    }

    fn user_event(&mut self, event: UserEvent) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.process_user_event(event);
    }

    fn close(&mut self) {
        if let Some(state) = &self.state {
            state.set_visible(false);
        }
        self.close_async();
        self.component.take_window_close_request();
        self.component.take_window_commands();
        self.native_dialogs.close();
        self.suspend();
    }

    fn request_close(&mut self) -> bool {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.take_window_close_request();
        let accepted = self.component.close_requested();
        // Synchronous requests made during the decision belong to that decision.
        self.component.take_window_close_request();
        if !accepted {
            self.refresh_after_update(false);
        }
        accepted
    }

    fn take_close_request(&mut self) -> bool {
        self.component.take_window_close_request()
    }

    fn window_id(&self) -> Option<WindowId> {
        self.state.as_ref().map(|state| state.window.id())
    }

    fn native_window(&self) -> Option<Arc<Window>> {
        self.state.as_ref().map(|state| state.window.clone())
    }

    fn secondary_windows(&self) -> Option<Rc<[SecondaryWindowRegistration]>> {
        if self.state.is_some() && self.base_scene.boolean("visible", true) {
            self.component.secondary_windows()
        } else {
            None
        }
    }

    fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    fn resume(
        &mut self,
        event_loop: &ActiveEventLoop,
        graphics: &mut DesktopGraphics,
        owner: Option<&Window>,
    ) -> Result<WindowId, String> {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(id) = self.window_id() {
            return Ok(id);
        }
        if self.base_scene.kind == ItemKind::SystemTrayIcon {
            return Err("use Desktop::register_tray for a SystemTrayIcon component".into());
        }
        #[cfg(not(target_os = "android"))]
        let attrs = Window::default_attributes()
            .with_title(self.base_scene.text("title").unwrap_or("XRack"))
            .with_visible(false);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let attrs = WindowChrome::read(&self.base_scene).attributes(attrs, &self.base_scene);
        #[cfg(not(target_os = "android"))]
        let window = event_loop
            .create_window(window_owner::attributes(attrs, owner)?)
            .map(Arc::new)
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "android")]
        let window = event_loop.create_window()?;
        let events = self
            .events
            .as_ref()
            .ok_or("window events are unavailable")?;
        let host = crate::host::WindowHost::attach(events, window.scale_factor());
        let events = host.events.clone();
        let adapter = events.accessibility(event_loop, &window)?;
        let mut state = WindowState::new(
            window,
            (host, adapter),
            graphics,
            &self.base_scene,
            owner,
            self.game_window,
            #[cfg(target_os = "macos")]
            self.frame_presentation,
            #[cfg(target_os = "android")]
            event_loop.android_app().clone(),
        )?;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        state.animation_rate.set(self.animation_frame_rate);
        if let Some(budget) = self.game_budget {
            use xrack_renderer_wgpu::compilation::{GameProgram, Priority};
            state.renderer.set_game_gpu_budget(budget)?;
            // Preparation is speculative. A disabled cache or full worker queue
            // must still allow normal pipeline creation at draw time.
            let _ = state.renderer.prepare_game_programs(
                &[
                    GameProgram::Mesh,
                    GameProgram::SunShadowPcf16,
                    GameProgram::Display,
                ],
                Priority::Soon,
            );
            #[cfg(target_os = "ios")]
            {
                self.render_on_display_link = true;
            }
        }
        #[cfg(target_os = "android")]
        {
            match android::text::TextInput::new(state.android_app.clone(), events.clone()) {
                Ok(input) => state.android_text = Some(input),
                Err(error) => eprintln!("XRack Android input: {error}"),
            }
        }
        #[cfg(target_os = "ios")]
        {
            state.ios_frame_clock = ios::frame_clock::FrameClock::new(events.clone());
            state._ios_scene_binding = ios::scene::SceneBinding::new(
                &state.window,
                events.clone(),
                self.game_budget.is_some(),
            );
            state.ios_content_geometry_observer =
                ios::ContentGeometryObserver::new(&state.window, events.clone());
            state._ios_accessibility_observer =
                Some(ios::AccessibilityObserver::new(events.clone()));
            state._ios_scroll_to_top = ios::ScrollToTop::new(&state.window, events.clone());
            state.ios_edge_back = ios::back::EdgeBack::new(&state.window, events.clone());
            ios::observe_system_appearance(&state.window, events.clone());
            state.ios_keyboard = ios::keyboard::KeyboardInput::new(&state.window, events.clone());
            state.ios_pointer = ios::pointer::PointerInput::new(&state.window, events.clone());
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.screen_orientation != ScreenOrientation::System {
            state.apply_screen_orientation(self.screen_orientation);
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(options) = self.mobile_system_bars {
            state.apply_mobile_system_bars(options);
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        state.apply_screen_privacy(self.screen_privacy);
        let id = state.window.id();
        #[cfg(target_os = "macos")]
        {
            state._mac_display_observer = Some(macos_appearance::Observer::new(events.clone()));
        }
        state.set_visible(self.base_scene.boolean("visible", true));
        self.focus_active = state.window.has_focus();
        self.input.set_editor_window_active(self.focus_active);
        self.component
            .publish_window_status(state.sample_window_status());
        #[cfg(target_os = "android")]
        let scheme = android_color_scheme(&state.android_app).unwrap_or_default();
        #[cfg(not(any(target_os = "ios", target_os = "android", target_os = "macos")))]
        let scheme = color_scheme(state.window.theme());
        self.web_views.resume(&state.window);
        self.state = Some(state);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_permission_readiness();
        let _canvas = self.canvas_callback_scope();
        #[cfg(not(any(target_os = "ios", target_os = "macos")))]
        self.update_system_appearance(scheme, None);
        #[cfg(target_os = "macos")]
        self.sync_mac_display_options();
        #[cfg(target_os = "ios")]
        {
            self.sync_ios_appearance();
            self.sync_ios_accessibility_preferences();
        }
        self.publish_viewport();
        self.sync_base_scene();
        self.relayout();
        self.prepare_canvases();
        Ok(id)
    }
    fn suspend(&mut self) {
        self.invalidate_ime();
        self.ime_marked = false;
        self.input
            .cancel_text_composition_in(self.frame.scene(), None);
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        if let Some(state) = &mut self.state {
            match state.pipeline.drain() {
                Ok(Some(timing)) => {
                    if let Some(profiler) = &mut self.frame_profiler {
                        profiler.pipeline_complete(timing);
                    }
                }
                Ok(None) => {}
                Err(error) => self.fail(error),
            }
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(monitor) = &mut self.submission_monitor {
            monitor.reset();
        }
        self.web_views.suspend();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.file_drags.suspend();
        #[cfg(target_os = "ios")]
        self.input.discard_system_back();
        #[cfg(target_os = "android")]
        self.discard_android_back_gesture();
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            self.gamepad_occluded = false;
        }
        #[cfg(target_os = "android")]
        {
            self.modifiers = self.android_keyboard.clear();
        }
        if let Some(event) = self.scale_rotate.reset() {
            let scene = self.frame.scene().clone();
            self.dispatch_scale_rotate(&scene, event);
        }
        self.focus_requests.drain();
        self.input.dismiss_choice();
        self.focus_observers.clear();
        self.hover_observers.clear();
        self.hover_pointer = None;
        self.cancel_all_pointers();
        self.scroll_requests.drain();
        self.session.observers.clear();
        self.input.clear_scroll_events();
        self.focus_active = false;
        self.animation_wake = None;
        self.cancel_direct_scroll();
        self.pending_clipboard = None;
        self.input.dismiss_tooltip();
        self.input.dismiss_choice();
        self.input.dismiss_menu();
        self.input.discard_spin_draft();
        #[cfg(target_os = "android")]
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        self.input.cancel_press();
        self.input.pointer_leave();
        self.input.clear_file_drag();
        self.frame = WindowFrame::Unprepared(self.frame.scene().clone());
        self.session = WindowSession::default();
        self.button_animations.sync([]);
        self.image_playback.sync(Instant::now(), []);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.media.suspend_playback(Instant::now());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.media.sync([]);
        // The Android system picker can suspend the surface while the dialog is open.
        #[cfg(not(target_os = "android"))]
        self.native_dialogs.sync(&[]);
        self.state = None;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_permission_readiness();
        self.component
            .publish_window_status(xrack_runtime::WindowStatus::default());
        self.component
            .publish_window_geometry(xrack_runtime::WindowGeometry::default());
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn trim_render_caches(&mut self) {
        if let Some(state) = &mut self.state {
            state.renderer.trim_render_caches();
        }
    }

    #[cfg(target_os = "ios")]
    fn set_ios_application_active(&mut self, active: bool) {
        self.ios_application_active = active;
        if !active {
            self.ios_frame_callbacks = None;
            if let Some(state) = &mut self.state {
                state.mobile_presented_frame = None;
                state.animation_rate.pause();
                state.ios_keyboard_deadline = None;
                if let Some(clock) = &state.ios_frame_clock {
                    clock.pause();
                }
            }
            self.session.timers.reset_frame_baselines();
            self.animation_wake = None;
            self.input.suspend_scroll_motion();
            self.sync_permission_readiness();
            self.media.suspend_playback(Instant::now());
            self.pending_text_drop = None;
            self.ios_edit_menu_escape_pressed = false;
            if let Some(menu) = self
                .state
                .as_ref()
                .and_then(|state| state.ios_edit_menu.as_ref())
            {
                menu.dismiss();
            }
            if let Some(bridge) = self
                .state
                .as_ref()
                .and_then(|state| state.file_drop.as_ref())
            {
                bridge.sync_text_source(None);
            }
            self.modifiers = ModifiersState::empty();
            self.ios_held_modifiers = Default::default();
            self.input.set_editor_window_active(false);
            self.cancel_ios_pointer_button();
            self.cancel_all_pointers();
            self.cancel_scale_rotate();
            if self.hover_pointer.take().is_some() {
                self.input.pointer_leave();
                self.publish_hover();
            }
            if self
                .pending_clipboard
                .as_ref()
                .is_some_and(|request| !request.reads_text())
            {
                self.pending_clipboard = None;
            }
            return;
        }
        self.focus_active = self
            .state
            .as_ref()
            .is_some_and(|state| state.window.has_focus());
        self.sync_permission_readiness();
        self.input.set_editor_window_active(self.focus_active);
        self.sync_ios_appearance();
        if self.sync_ios_accessibility_preferences() {
            self.relayout();
        } else {
            self.update_editor();
        }
        self.finish_deferred_paste();
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    fn begin_input_batch(&mut self, started_at: Instant) {
        self.input_batch_started_at = Some(started_at);
        self.profile_input_at = Some(started_at);
    }

    #[cfg(target_os = "android")]
    fn android_event(&mut self, event: AndroidEvent) {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(state) = &self.state else { return };
        match event {
            AndroidEvent::Touch(touch) => {
                let started = touch.phase == TouchPhase::Started;
                if started {
                    self.hover_pointer = None;
                }
                self.touch_event(touch);
                if started {
                    self.publish_hover();
                }
            }
            AndroidEvent::Key(physical, event) => {
                let (event, modifiers) = self.android_keyboard.translate(physical, event);
                self.modifiers = modifiers;
                let system_back = state
                    .android_text
                    .as_ref()
                    .is_some_and(|input| input.uses_system_back);
                self.android_key_input(&event, system_back);
            }
            AndroidEvent::ConfigurationChanged => {
                let scheme = android_color_scheme(&state.android_app);
                let size = state.window.inner_size();
                self.cancel_scale_rotate();
                if let Some(scheme) = scheme {
                    self.update_system_appearance(scheme, None);
                }
                self.handle_window_event(WindowEvent::Resized(size), Instant::now());
            }
            AndroidEvent::DisplayFrame => {
                if let Err(error) = self.redraw(true) {
                    self.fail(error);
                }
            }
            AndroidEvent::RenderingPaused => {
                state.animation_rate.pause();
                self.session.timers.reset_frame_baselines();
                self.animation_wake = None;
                self.input.suspend_scroll_motion();
            }
            AndroidEvent::ContentChanged => {
                self.publish_viewport();
                self.relayout();
            }
        }
    }

    fn tick(&mut self, now: Instant) {
        let _tick = self
            .frame_profiler
            .as_ref()
            .and_then(|p| p.phase(crate::frame_profiler::Phase::Tick));
        let _canvas = self.canvas_callback_scope();
        xrack_runtime::poll_mesh_loaders();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(state) = &mut self.state {
            #[cfg(target_os = "linux")]
            self.web_views.pump();
            self.component
                .publish_window_status(state.sample_window_status());
            if state.renderer.viewport_gpu_timing_pending() {
                let inspector = self
                    .component
                    .window_inspector(&self.base_scene)
                    .filter(|inspector| inspector.profiling());
                state
                    .renderer
                    .set_scene_observation(self.component.source_generation(), inspector.is_some());
                state
                    .renderer
                    .set_viewport_statistics_enabled(inspector.is_some());
                if state.renderer.poll_viewport_gpu_timing()
                    && let Some(inspector) = inspector
                    && let Some(frame) = state
                        .renderer
                        .viewport_statistics()
                        .and_then(|statistics| statistics.gpu.clone())
                {
                    inspector.set_viewport_gpu_frame(frame);
                }
            }
        }
        if self
            .session
            .observers
            .scroll_activity_deadline()
            .is_some_and(|wake| now >= wake)
            && let Some(layout) = self.frame.layout()
        {
            self.session.observers.sync_scroll_activity(
                self.frame.scene(),
                layout,
                &self.input,
                now,
            );
        }
        self.refresh_dependencies();
        self.tick_button_holds(now);
        for _ in 0..64 {
            let Some(delivery) = self.button_animations.next(self.frame.scene(), now) else {
                break;
            };
            delivery.apply(&mut self.component, self.frame.scene());
            self.refresh_after_update(true);
        }
        self.tick_table_hold(now);
        self.tick_pointer_hold(now);
        self.tick_touch_hold(now);
        self.tick_timers(now);
        self.tick_image_playback(now);
        if self.media.advance(now) {
            self.refresh_after_update(false);
        }
    }

    fn refresh_deadline(&mut self, now: Instant) -> Option<Instant> {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let window_deadline = self.apply_window_presentation(now);
        self.refresh_dependencies();
        if self.input.expire_password_echo(now) {
            self.refresh_editor(true);
        }
        let touch_selection = self
            .selection_handle_drag
            .as_ref()
            .map(|drag| (&drag.selection.target, drag.selection.value.as_str()))
            .or_else(|| match &self.touch_hold.as_ref()?.kind {
                TouchHoldKind::SelectingText { target, value } => Some((target, value.as_str())),
                _ => None,
            });
        if self.input.text_selection_scroll_deadline().is_some()
            && touch_selection
                .is_none_or(|(target, value)| !self.touch_text_selection_is_current(target, value))
        {
            self.input.finish_touch_selection_scroll();
        }
        if let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            && PointerCaret::advance_drag_scroll(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
                now,
            )
        {
            self.pending_clipboard = None;
            self.refresh_editor(false);
        }
        self.present_native_dialog();
        self.publish_focus();
        self.update_accessibility();
        if self.button_animations.take_redraw()
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        let deadline = if let Some(state) = &self.state
            && state.window.has_focus()
            && let Some(layout) = self.frame.layout()
        {
            if self.input.update_tooltip(self.frame.scene(), layout, now) {
                state.window.request_redraw();
            }
            self.input.tooltip_deadline()
        } else {
            None
        };
        if self.animation_wake.is_some_and(|wake| now >= wake) {
            self.animation_wake = None;
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(state) = &self.state
            && state.animation_rate.take_due(now)
        {
            state.request_display_frame(&mut self.animation_wake);
        }
        let motion_wake = self.input.scroll_motion_deadline();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let motion_wake = if self.input.scroll_motion_active()
            && motion_wake.is_some_and(|wake| now >= wake)
            && let Some(state) = &self.state
        {
            state.request_animation_frame(&mut self.animation_wake);
            None
        } else {
            motion_wake
        };
        let scroll_wake = self.state.as_ref().and_then(|state| {
            let wake =
                motion_wake
                    .into_iter()
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input.drag_scroll_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_column_move_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_row_move_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_drag_selection_deadline(self.frame.scene(), layout)
                    }))
                    .min()?;
            if now >= wake {
                state.window.request_redraw();
                return None;
            }
            Some(wake)
        });
        [
            deadline,
            window_deadline,
            #[cfg(target_os = "linux")]
            self.web_views
                .has_views()
                .then_some(now + Duration::from_millis(16)),
            xrack_runtime::mesh_loader_deadline(now),
            self.state
                .as_ref()
                .is_some_and(|state| state.renderer.viewport_gpu_timing_pending())
                .then_some(now + Duration::from_millis(8)),
            (self.state.is_some() && self.component.has_window_commands()).then_some(now),
            self.animation_wake,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.state
                .as_ref()
                .and_then(|state| state.animation_rate.deadline()),
            scroll_wake,
            self.input.text_selection_scroll_deadline(),
            self.input.password_echo_deadline(),
            self.session.observers.scroll_activity_deadline(),
            self.input.table_touch_hold_deadline(),
            self.touch_hold
                .as_ref()
                .and_then(|selection| selection.deadline),
            self.input.delay_deadline(),
            self.input.button_hold_deadline(),
            self.button_animations.deadline(),
            self.pointer_capture
                .as_ref()
                .and_then(|capture| capture.sequence.press_and_hold_deadline()),
            self.session.timers.deadline(),
            self.image_playback.deadline(),
            self.media.deadline(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn window_event(&mut self, id: WindowId, event: WindowEvent) {
        self.window_event_at(id, event, Instant::now());
    }
}
