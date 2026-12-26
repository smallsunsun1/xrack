use super::*;

impl<C: Component> Application<C> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn sync_permission_readiness(&self) {
        let ready = self.state.is_some() && self.focus_active;
        #[cfg(target_os = "ios")]
        let ready = ready && self.ios_application_active;
        self.permission_ready.send_if_modified(|previous| {
            if *previous == ready {
                return false;
            }
            *previous = ready;
            true
        });
    }

    pub(super) fn refresh_scene(&mut self) {
        self.refresh_after_update(true);
    }

    pub(crate) fn refresh_dependencies(&mut self) {
        if let Some(state) = &self.state
            && self
                .frame
                .layout()
                .is_some_and(|layout| self.input.choice_artwork_dirty(self.frame.scene(), layout))
        {
            state.window.request_redraw();
        }
        if self.component.scene_dirty()
            || self.input.has_pending_swipe_events()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty()
            || (self.state.is_some() && self.session.cache().is_dirty())
        {
            self.refresh_after_update(false);
        }
    }

    pub(crate) fn refresh_after_update(&mut self, redraw_input: bool) {
        self.refresh_after_update_with_caret(redraw_input, true);
    }

    pub(super) fn refresh_after_update_with_caret(
        &mut self,
        redraw_input: bool,
        follow_caret: bool,
    ) {
        self.prepare_after_update(redraw_input, follow_caret, Window::request_redraw);
    }

    pub(super) fn prepare_after_update(
        &mut self,
        redraw_input: bool,
        follow_caret: bool,
        request_redraw: fn(&Window),
    ) -> bool {
        let _refresh = self
            .frame_profiler
            .as_ref()
            .and_then(|p| p.phase(crate::frame_profiler::Phase::Refresh));
        let needs_update = redraw_input
            || self.component.scene_dirty()
            || (self.state.is_some() && self.session.cache().is_dirty())
            || self.input.has_pending_swipe_events()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty();
        let inspector = self
            .component
            .window_inspector(&self.base_scene)
            .filter(|inspector| needs_update && inspector.profiling());
        let frame = self
            .frame_profiler
            .as_ref()
            .map(|profile| profile.next_frame());
        let mut redraw = false;
        let mut update = || {
            redraw = self.refresh_after_update_inner(redraw_input, follow_caret, request_redraw);
        };
        let sample = if let Some(inspector) = &inspector {
            inspector.measured_sample(frame, update)
        } else if let Some((window_id, frame)) = frame.filter(|_| needs_update) {
            xrack_runtime::frame_profile::measure_update(window_id, frame, update)
        } else {
            update();
            None
        };
        if let Some(sample) = sample {
            if let Some(profiler) = &mut self.frame_profiler {
                profiler.preparation.add((&sample).into());
                profiler.observe("update", &sample);
            }
            if let Some(inspector) = inspector {
                inspector.push_sample(sample);
            }
        }
        redraw
    }

    fn refresh_after_update_inner(
        &mut self,
        redraw_input: bool,
        follow_caret: bool,
        request_redraw: fn(&Window),
    ) -> bool {
        self.flush_swipe_events(None);
        let scene_changed = self.sync_base_scene();
        let redraw = self.prepare_frame(self.transition_epoch.elapsed())
            || scene_changed
            || redraw_input
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty();
        if redraw {
            // Reactive layout updates, including scroll position observers, can run
            // after manual scrolling. Only an input update should reveal the caret
            // through the surrounding viewports again.
            let reveal = match (follow_caret, redraw_input) {
                (false, _) => CaretFollow::None,
                (true, false) => CaretFollow::Editor,
                (true, true) => CaretFollow::Viewports,
            };
            self.refresh_editor_with_caret(reveal, request_redraw);
        }
        redraw
    }

    pub(super) fn publish_viewport(&mut self) {
        let Some((handler, state)) = self.viewport_handler.as_mut().zip(self.state.as_ref()) else {
            return;
        };
        let size = state.viewport();
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let size = {
            let [left, top, right, bottom] = state.content_insets();
            Size::new(
                size.width - (left + right) as f32,
                size.height - (top + bottom) as f32,
            )
        };
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        handler(
            &mut self.component,
            ViewportMetrics {
                logical_size: size,
                scale_factor: state.window.scale_factor(),
            },
        );
        self.sync_base_scene();
    }

    #[cfg(target_os = "ios")]
    pub(super) fn advance_ios_keyboard_geometry(&mut self) {
        let Some(state) = &mut self.state else {
            return;
        };
        let Some(deadline) = state.ios_keyboard_deadline else {
            return;
        };
        if Instant::now() < deadline {
            state.request_display_frame(&mut self.animation_wake);
        } else {
            state.ios_keyboard_deadline = None;
        }
        let (geometry, occlusion) = state.ios_content_geometry();
        if geometry != self.session.geometry() || occlusion != state.ios_keyboard_occlusion {
            self.publish_viewport();
            self.relayout();
        }
    }

    pub(crate) fn sync_base_scene(&mut self) -> bool {
        let target = self.component.render_shared();
        if Rc::ptr_eq(&self.base_scene, &target) {
            return false;
        }
        #[cfg(not(target_os = "android"))]
        let previous_width = self.base_scene.length("width");
        #[cfg(not(target_os = "android"))]
        let previous_height = self.base_scene.length("height");
        #[cfg(not(target_os = "android"))]
        let title_changed = self.base_scene.text("title") != target.text("title");
        let was_visible = self.base_scene.boolean("visible", true);
        #[cfg(not(target_os = "android"))]
        let previous_chrome = WindowChrome::read(&self.base_scene);
        if !self.reduce_motion {
            self.transition
                .retarget(&self.base_scene, &target, self.transition_epoch.elapsed());
        }
        self.animation_wake = None;
        self.base_scene = target;
        if let Some(state) = &mut self.state {
            #[cfg(not(target_os = "android"))]
            if title_changed {
                state
                    .window
                    .set_title(self.base_scene.text("title").unwrap_or("XRack"));
            }
            let visible = self.base_scene.boolean("visible", true);
            if visible != was_visible {
                state.set_visible(visible);
            }
            #[cfg(not(target_os = "android"))]
            {
                let chrome = WindowChrome::read(&self.base_scene);
                let width = self.base_scene.length("width");
                let height = self.base_scene.length("height");
                let size_changed = width != previous_width || height != previous_height;
                if chrome != previous_chrome || size_changed || !visible {
                    state.finish_client_resize();
                    self.input.cancel_window_move();
                }
                chrome.apply(previous_chrome, &state.window);
                let mut size = state
                    .window
                    .inner_size()
                    .to_logical::<f64>(state.window.scale_factor());
                if size_changed {
                    if width != previous_width
                        && let Some(width) = width.filter(|width| width.is_finite())
                    {
                        size.width = f64::from(width);
                    }
                    if height != previous_height
                        && let Some(height) = height.filter(|height| height.is_finite())
                    {
                        size.height = f64::from(height);
                    }
                    let _ = state.window.request_inner_size(chrome.constrain(size));
                }
            }
        }
        true
    }

    pub(super) fn apply_window_presentation(&mut self, now: Instant) -> Option<Instant> {
        let state = self.state.as_mut()?;
        let commands = self.component.take_window_commands();
        #[cfg(target_os = "macos")]
        if commands.is_empty() && state.resize_drag.is_some() {
            return None;
        }
        if !commands.is_empty() {
            state.finish_client_resize();
            self.input.cancel_window_move();
        }
        let status = state.presentation.apply(&state.window, commands, now);
        self.component.publish_window_status(status);
        state.presentation.deadline(now)
    }

    pub(super) fn update_editor(&mut self) {
        self.refresh_editor(true);
    }

    pub(super) fn publish_focus(&mut self) {
        self.flush_button_press_events();
        let Some(frame) = self.frame.prepared() else {
            self.input.sync_editor(self.frame.scene());
            return;
        };
        self.focus_observers.publish_frame(
            &mut self.input,
            &mut self.component,
            frame,
            self.focus_active,
        );
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    pub(super) fn publish_hover(&mut self) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        let pointer = self
            .hover_pointer
            .zip(self.state.as_ref())
            .map(|(position, state)| {
                let point = position.to_logical::<f32>(state.window.scale_factor());
                Point {
                    x: point.x,
                    y: point.y,
                }
            });
        self.session.observers.sync_scroll_activity(
            self.frame.scene(),
            layout,
            &self.input,
            Instant::now(),
        );
        let events = self
            .hover_observers
            .sync(&self.input, self.frame.scene(), layout, pointer);
        self.update_pointer_cursor();
        for event in events {
            event.apply(&mut self.component, self.frame.scene());
        }
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }
}
