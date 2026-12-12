use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn prepare_frame(&mut self, elapsed: Duration) -> bool {
        if self.frame_profiler.is_none() {
            return self.prepare_frame_inner(elapsed);
        }
        let mut prepared = false;
        let sample = xrack_runtime::update_profile::measure(|| {
            prepared = self.prepare_frame_inner(elapsed);
        });
        if let Some((profiler, sample)) = self.frame_profiler.as_mut().zip(sample) {
            profiler.preparation.add((&sample).into());
        }
        prepared
    }

    fn prepare_frame_inner(&mut self, elapsed: Duration) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        let viewport = state.viewport();
        #[cfg(target_os = "ios")]
        let (geometry, occlusion) = state.ios_content_geometry();
        #[cfg(target_os = "android")]
        let geometry = android_window_geometry(&state.window, state.android_insets);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let geometry = xrack_runtime::WindowGeometry {
            size: [f64::from(viewport.width), f64::from(viewport.height)],
            ..Default::default()
        };
        if state.window_geometry != geometry {
            self.component.publish_window_geometry(geometry);
            self.sync_base_scene();
        }
        let Some(state) = &mut self.state else {
            return false;
        };
        state.window_geometry = geometry;
        #[cfg(target_os = "ios")]
        {
            state.ios_keyboard_occlusion = occlusion;
        }
        #[cfg(target_os = "ios")]
        let previous_insets = state.safe_area;
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let insets = {
            let insets = geometry.content_insets;
            if insets != state.safe_area {
                state.safe_area = insets;
                state.frame = FrameCache::default();
            }
            insets
        };
        let base = self.transition.sample_shared(&self.base_scene, elapsed);
        if self.frame.layout().is_none() {
            state
                .renderer
                .prepare_window_text_pipelines(&base, state.config.format);
        }
        #[cfg(target_os = "ios")]
        let resized_base = self.frame.layout().and_then(|layout| {
            (previous_insets != insets
                || viewport != Size::new(layout.bounds.width, layout.bounds.height))
            .then(|| base.clone())
        });
        #[cfg(target_os = "ios")]
        let floating_keyboard = state.ios_keyboard_occlusion.floating();
        #[cfg(target_os = "ios")]
        self.input.set_floating_keyboard(floating_keyboard);
        #[cfg(target_os = "ios")]
        let floating_base = (floating_keyboard.is_some()
            || self.input.keyboard_avoidance().is_some())
        .then(|| base.clone());
        let elastic_input = self
            .input
            .has_overscroll()
            .then(|| (base.clone(), self.input.overscroll_frame()));
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let direction = state.system_layout_direction;
        let prepare_base = |base| {
            #[cfg(any(target_os = "ios", target_os = "android"))]
            let base = inset_content(base, insets);
            #[cfg(any(target_os = "ios", target_os = "android"))]
            let base = xrack_layout::apply_system_layout_direction(base, direction);
            base
        };
        let mut frame =
            state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
        let (mut scene, mut layout) = frame.parts();
        #[cfg(target_os = "ios")]
        if let Some(base) = floating_base {
            let caret = floating_keyboard.and_then(|_| {
                state
                    .renderer
                    .text
                    .visible_multiline_caret_rect(&self.input, scene, layout)
            });
            if self
                .input
                .avoid_floating_keyboard(scene, layout, floating_keyboard, caret)
            {
                frame =
                    state
                        .frame
                        .prepare_reusing(base, viewport, &self.input, |base, previous| {
                            state.renderer.prepare_scene_recycling(
                                &self.component,
                                prepare_base(base),
                                viewport,
                                &self.input,
                                previous,
                            )
                        });
                (scene, layout) = frame.parts();
            }
        }
        if self
            .frame
            .layout()
            .is_some_and(|previous| Rc::ptr_eq(previous, layout))
        {
            let cancelled = self.scale_rotate.reconcile(&scale_rotate::Context {
                scene,
                layout,
                input: &self.input,
            });
            let previous = self.frame.replace(frame);
            let swiped = self.flush_swipe_events(Some(&previous));
            if let Some(event) = cancelled {
                self.dispatch_scale_rotate(&previous, event);
                return true;
            }
            return swiped;
        }
        // A docked keyboard can clip the editor's old location completely.
        // Reveal it in the new viewport before focus reconciliation.
        #[cfg(target_os = "ios")]
        if let Some(base) = resized_base
            && self.input.reveal_focused_editor(scene, layout)
        {
            frame = state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
            (scene, layout) = frame.parts();
        }
        #[cfg(target_os = "ios")]
        let native_editor = self
            .input
            .focused
            .as_ref()
            .filter(|target| {
                self.ios_application_active
                    && state.ios_keyboard_dismissed_focus.as_ref() != Some(*target)
                    && state
                        .ios_text
                        .as_ref()
                        .is_some_and(|native| native.retains_focus(target))
            })
            .cloned();
        #[cfg(not(target_os = "ios"))]
        let native_editor = None;
        self.update_page_transitions(scene, layout, Instant::now());
        self.input.reconcile_frame(&frame, native_editor.as_ref());
        if let Some((base, offsets)) = elastic_input
            && offsets != self.input.overscroll_frame()
        {
            let Some(state) = self.state.as_mut() else {
                return false;
            };
            frame = state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
            (scene, layout) = frame.parts();
            self.input.reconcile_frame(&frame, native_editor.as_ref());
        }
        let requested = self.requested_drag_action();
        let drag = self.input.reconcile_drag(scene, layout, requested);
        let files = self.input.reconcile_file_drag(scene, layout);
        let cancelled_gesture = self
            .scale_rotate
            .reconcile(&scale_rotate::Context {
                scene,
                layout,
                input: &self.input,
            })
            .map(|event| (self.frame.scene().clone(), event));
        if self.scroll_requests.is_empty() {
            self.viewport_observers.sync_frame(&frame);
        }
        if let Some(state) = &self.state {
            self.web_views
                .sync(scene, layout, &self.input, state.window.scale_factor());
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.file_drags
                .sync(&state.window, scene, layout, &self.input);
        }
        #[cfg(target_os = "android")]
        let first_frame = self.frame.prepared().is_none();
        let previous = self.frame.replace(frame);
        self.flush_swipe_events(Some(&previous));
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.install_file_drop();
        #[cfg(target_os = "android")]
        self.sync_android_file_drop(first_frame || !Rc::ptr_eq(&previous, self.frame.scene()));
        self.dispatch_drag(drag);
        self.dispatch_drag(files);
        if let Some((previous, event)) = cancelled_gesture {
            self.dispatch_scale_rotate(&previous, event);
        }
        self.sync_window_effects(Instant::now());
        true
    }

    pub(crate) fn update_page_transitions(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) {
        if !self.reduce_motion
            && let Some(previous) = self.frame.layout()
        {
            self.stack_transitions.update_with_input(
                (self.frame.scene(), previous),
                (scene, layout),
                now,
                Some(&self.input),
            );
            self.input.sync_stack_transitions(&self.stack_transitions);
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn sync_ios_appearance(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let appearance = ios::system_appearance(&state.window);
        let direction_changed = state.system_layout_direction != appearance.layout_direction;
        state.system_layout_direction = appearance.layout_direction;
        let layout_changed = direction_changed && self.base_scene.layout_direction().is_none();
        if layout_changed {
            state.frame = FrameCache::default();
        }
        self.update_system_appearance(appearance.scheme, Some(appearance.increased_contrast));
        if layout_changed && self.frame.layout().is_some() {
            self.relayout();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn update_android_appearance(
        &mut self,
        appearance: EmbeddedAppearance,
        font_scale: Option<xrack_layout::FontScale>,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let direction_changed = state.system_layout_direction != appearance.layout_direction;
        state.system_layout_direction = appearance.layout_direction;
        let scale_changed = match font_scale {
            Some(scale) => state.renderer.set_font_scale(scale),
            None => state.renderer.set_text_scale(appearance.text_scale),
        };
        let weight_changed = state.renderer.set_system_bold_text(appearance.bold_text);
        let layout_changed = scale_changed
            || weight_changed
            || direction_changed && self.base_scene.layout_direction().is_none();
        if layout_changed {
            state.frame = FrameCache::default();
        }
        let motion_changed = self.set_reduce_motion(appearance.reduce_motion);
        self.update_system_appearance(appearance.color_scheme, Some(appearance.increased_contrast));
        if layout_changed || motion_changed {
            self.relayout();
        }
    }

    pub(super) fn update_system_appearance(
        &mut self,
        scheme: ColorScheme,
        increased_contrast: Option<bool>,
    ) {
        let Some(state) = &mut self.state else {
            return;
        };
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let direction = state.system_layout_direction;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let direction = xrack_runtime::LayoutDirection::LeftToRight;
        self.system_appearance
            .update_traits(scheme, direction, increased_contrast);
        let scheme_changed = state.renderer.set_system_color_scheme(scheme);
        let contrast_changed = increased_contrast
            .is_some_and(|increased| state.renderer.set_system_increased_contrast(increased));
        if contrast_changed
            || scheme_changed && self.base_scene.color_scheme() == Some(ColorScheme::System)
        {
            state.window.request_redraw();
        }
        let host_updated = self.publish_system_color_scheme(scheme);
        if (host_updated || self.component.scene_dirty()) && self.frame.layout().is_some() {
            self.refresh_after_update(false);
        }
    }

    pub(crate) fn publish_system_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        if self.system_color_scheme.replace(scheme) == Some(scheme) {
            return false;
        }
        let Some(handler) = &mut self.system_color_scheme_handler else {
            return false;
        };
        handler(&mut self.component, scheme);
        true
    }

    #[cfg(target_os = "ios")]
    pub(super) fn sync_ios_accessibility_preferences(&mut self) -> bool {
        let reduced = self.set_reduce_motion(ios::reduce_motion());
        let text_changed = self.state.as_mut().is_some_and(|state| {
            let labels_changed = state
                .renderer
                .set_system_switch_labels(ios::switch_labels());
            let shapes_changed = state
                .renderer
                .set_system_button_shapes(ios::button_shapes());
            let differentiation_changed = state
                .renderer
                .set_system_differentiate_without_color(ios::differentiate_without_color());
            if labels_changed || shapes_changed || differentiation_changed {
                state.window.request_redraw();
            }
            let scale_changed = state.renderer.set_text_scale(ios::text_scale());
            let weight_changed = state.renderer.set_system_bold_text(ios::bold_text());
            if scale_changed || weight_changed {
                state.frame = FrameCache::default();
                true
            } else {
                false
            }
        });
        reduced || text_changed
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    pub(crate) fn set_reduce_motion(&mut self, reduced: bool) -> bool {
        if self.reduce_motion == reduced {
            return false;
        }
        self.reduce_motion = reduced;
        self.system_appearance.set_reduce_motion(reduced);
        self.input.set_reduce_motion(reduced);
        if reduced {
            self.input.set_system_back_offset(None);
            self.transition = SceneTransition::default();
            self.animation_wake = None;
            self.stack_transitions = StackTransitions::default();
            if self.input.sync_stack_transitions(&self.stack_transitions)
                && let Some(layout) = self.frame.layout()
            {
                self.input.reconcile(self.frame.scene(), layout);
            }
        }
        true
    }

    pub(crate) fn relayout(&mut self) {
        self.relayout_with_caret(true);
    }

    pub(super) fn relayout_with_caret(&mut self, follow_caret: bool) {
        self.prepare_frame(self.transition_epoch.elapsed());
        self.layout_changed(follow_caret);
    }

    pub(super) fn layout_changed(&mut self, follow_caret: bool) {
        self.refresh_editor(follow_caret);
    }
}
