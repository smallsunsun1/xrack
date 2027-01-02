//! Prepare and settle snapshots, transitions, and focus before presentation.

use super::*;

impl PreviewScene {
    pub(super) fn scene(&mut self, animated: bool) -> Rc<Node> {
        let target = self.component.render_shared();
        self.input_scene = Rc::downgrade(&target);
        if !animated {
            return target;
        }
        if self.input.reduce_motion() {
            self.target = Some(target.clone());
            return target;
        }
        if let Some(previous) = &self.target
            && !Rc::ptr_eq(previous, &target)
        {
            self.transition.retarget(previous, &target, self.sampled_at);
        }
        self.target = Some(target.clone());
        self.transition.sample_shared(&target, self.sampled_at)
    }

    pub(super) fn prepare_frame(
        &mut self,
        renderer: &mut Renderer,
        animated: bool,
    ) -> PreparedFrame {
        let mut intrinsic_scene = None;
        let size = self.embedded_viewport.unwrap_or_else(|| {
            let scene = self.scene(animated);
            let dimension = |name, default| {
                scene
                    .length(name)
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .unwrap_or(default)
                    .ceil()
                    .clamp(1.0, 2048.0) as f32
            };
            let size = Size::new(dimension("width", 640.0), dimension("height", 480.0));
            intrinsic_scene = Some(scene);
            size
        });
        let (geometry, floating, docked) = xrack_layout::resolve_window_geometry(
            size,
            self.embedded_insets,
            self.embedded_keyboard,
        );
        let changed_insets = self.session.geometry().content_insets != geometry.content_insets;
        if self.session.publish_geometry(&self.component, geometry) && self.component.scene_dirty()
        {
            intrinsic_scene = None;
        }
        let scene = intrinsic_scene.unwrap_or_else(|| self.scene(animated));
        let resized = self
            .frame
            .as_ref()
            .is_none_or(|frame| frame.viewport() != size);
        self.embedded_keyboard_visible = docked || floating.is_some();
        self.input.set_floating_keyboard(floating);
        let mut frame = self.layout_preview(renderer, scene.clone());
        let (content, layout) = frame.parts();
        let mut shifted = false;
        if floating.is_some() || self.input.keyboard_avoidance().is_some() {
            let caret = floating.and_then(|_| {
                renderer
                    .text
                    .visible_multiline_caret_rect(&self.input, content, layout)
            });
            shifted = self
                .input
                .avoid_floating_keyboard(content, layout, floating, caret);
        }
        if docked && (changed_insets || resized) {
            shifted |= self.input.reveal_focused_editor(content, layout);
        }
        if shifted {
            frame = self.layout_preview(renderer, scene);
        }
        if let Some(view) = &self.viewport_camera
            && !(view.lens.as_ref().is_none_or(|lens| {
                frame.apply_preview_camera(&view.target, &lens.name, &lens.reference)
            }) && view.framing.as_ref().is_none_or(|fit| {
                frame.apply_preview_camera_fit(&view.target, fit.bounds, fit.navigation)
            }))
        {
            self.viewport_camera = None;
        }
        frame
    }

    fn layout_preview(&mut self, renderer: &mut Renderer, scene: Rc<Node>) -> PreparedFrame {
        let _layout = crate::embedded_profile::span(crate::embedded_profile::Phase::Layout);
        let frame = self.session.prepare_component(
            &self.component,
            scene,
            &self.input,
            renderer.text.typography_revision(),
            |base, size, previous| {
                renderer.prepare_scene_recycling(&self.component, base, size, &self.input, previous)
            },
        );
        renderer.use_prepared_frame(&frame);
        frame
    }

    pub(super) fn reconcile_preview_frame(&mut self, frame: &PreparedFrame) {
        let editor = if self.embedded_keyboard_visible {
            self.input.focused.clone()
        } else {
            None
        };
        self.input.reconcile_frame(frame, editor.as_ref());
    }

    fn settle_frame(&mut self, renderer: &mut Renderer, animated: bool) -> PreparedFrame {
        let prepared = self.prepare_frame(renderer, animated);
        self.reconcile_preview_frame(&prepared);
        let deliveries = self
            .input
            .take_scroll_events(prepared.scene(), prepared.layout());
        let previous = self.frame.as_ref().map(|frame| frame.scene().clone());
        let mut host = PreviewFrame {
            view: self,
            renderer,
            prepared,
            previous,
            deliveries,
            animated,
        };
        let result = xrack_layout::FrameDriver::settle(&mut host);
        host.view.loader_redraw |= result.pending_events;
        host.prepared
    }

    pub(super) fn prepare_snapshot(&mut self, renderer: &mut Renderer, animated: bool) {
        let _canvas = self.canvas_callback_scope(renderer);
        if crate::SCENE_3D_ENABLED {
            xrack_runtime::poll_mesh_loaders();
        }
        self.loader_redraw = false;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut prepared = self.settle_frame(renderer, animated);
        if renderer.prepare_canvas_frame(prepared.parts().0) {
            prepared = self.settle_frame(renderer, animated);
        }
        let (mut scene, mut layout) = prepared.parts();
        if self
            .input
            .dispatch_button_press_events(&mut self.component, scene, layout)
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(target) = self.pending_button_click.take()
            && let Some(item) = prepared.resolve_target(&target)
            && self
                .input
                .accessibility_target(scene, layout, &item.path)
                .is_some()
            && prepared.dispatch(
                &mut self.component,
                &target,
                xrack_runtime::RoutedEvent::Dispatch("clicked"),
            )
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(click) = self.pending_button_double_click.take()
            && click.deliver(&mut self.component, &self.input, scene, layout)
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some((view, row)) = self.list_item_click.take()
            && let Some(target) = self.input.resolve_item_delegate(scene, layout, &view, row)
        {
            self.component.dispatch_at(scene, &target.path, "clicked");
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(target) = self.table_cell_click.take() {
            if let Some(action) = self.input.text_link_activation(scene, layout, &target) {
                self.apply_control(scene, action);
            } else if target.text_link_index().is_none()
                && self
                    .input
                    .accessibility_target(scene, layout, &target.path)
                    .as_ref()
                    == Some(&target)
            {
                self.component.dispatch_at(scene, &target.path, "clicked");
            }
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if animated {
            let now = self.clock + self.sampled_at;
            if self.input.advance_table_touch_hold(scene, layout, now) {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if self.input.advance_table_column_move(scene, layout, now)
                || self.input.advance_table_row_move(scene, layout, now)
                || self.input.advance_table_drag_selection(scene, layout, now)
            {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            let tumbler = self.input.advance_tumbler_motion(scene, layout, now);
            if let Some(action) = tumbler.control {
                self.apply_control(scene, action);
            }
            if self.input.advance_scroll_motion(scene, layout, now) || tumbler.scrolled {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if let Some(ControlInput { path, action }) =
                self.input.advance_delay(scene, layout, now)
            {
                self.component.control_at(scene, &path, action);
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if let Some((target, event)) = self.input.advance_button_hold(scene, layout, now) {
                self.last_button_click = None;
                self.component
                    .dispatch_at(scene, &target.path, event.handler());
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
        }
        if animated && (self.manual_time.is_none() || std::mem::take(&mut self.step_pending)) {
            let now = self.manual_time.unwrap_or(self.clock + self.sampled_at);
            for _ in 0..64 {
                let Some(delivery) = self.session.timers.next_due(now) else {
                    break;
                };
                if delivery.fire() {
                    // Reconcile visibility and registrations before delivering another due timer.
                    prepared = self.settle_frame(renderer, animated);
                    (scene, layout) = prepared.parts();
                }
            }
            if self.window_closed || self.window_status.minimized == Some(true) {
                self.session.timers.reset_frame_baselines();
            } else if self.session.timers.has_frame_animations() {
                let mut deliveries = self
                    .session
                    .timers
                    .frame_deliveries(now)
                    .into_iter()
                    .peekable();
                while let Some(delivery) = deliveries.next() {
                    if self
                        .session
                        .timers
                        .fire_frame_group(delivery, &mut deliveries, || {
                            self.focus.is_empty()
                                && self.scroll.is_empty()
                                && !self.input.has_pending_swipe_events()
                        })
                    {
                        prepared = self.settle_frame(renderer, animated);
                        (scene, layout) = prepared.parts();
                    }
                }
            }
        }
        if let Some((origin, backward)) = self.table_tab.take() {
            if let Some(target) =
                self.input
                    .next_table_edit_target(&self.component, scene, layout, &origin, backward)
            {
                if self
                    .input
                    .apply_scroll_requests(scene, layout, [target.scroll_request()])
                {
                    prepared = self.prepare_frame(renderer, animated);
                    (scene, layout) = prepared.parts();
                    self.reconcile_preview_frame(&prepared);
                    self.session.sync_observers(
                        &prepared,
                        &self.input,
                        self.clock + self.sampled_at,
                    );
                    if animated {
                        self.sync_window_effects(&prepared);
                    }
                }
                self.input.begin_table_edit_target(scene, layout, &target);
            } else if self.input.focus_next(scene, layout, backward) {
                prepared = self.settle_frame(renderer, animated);
            }
        }
        prepared = self.settle_focus(renderer, animated, prepared);
        (scene, layout) = prepared.parts();
        if animated {
            for _ in 0..8 {
                let mut context = PointerContext {
                    input: &mut self.input,
                    component: &mut self.component,
                    scene,
                    layout,
                };
                let pointer = self.direct_pointers.sync(&mut context, Instant::now());
                if !self.sync_hover(scene, layout) && !pointer {
                    break;
                }
                let frame = self.settle_frame(renderer, animated);
                prepared = self.settle_focus(renderer, animated, frame);
                (scene, layout) = prepared.parts();
            }
        }
        if animated && self.component.take_window_close_request() {
            self.window_closed = self.component.close_requested();
            self.component.take_window_close_request();
            if self.window_closed {
                self.input.dismiss_choice();
                self.dialogs.close();
            } else {
                let frame = self.settle_frame(renderer, animated);
                prepared = self.settle_focus(renderer, animated, frame);
                (scene, layout) = prepared.parts();
            }
        }
        self.update_stack_transitions(scene, layout, animated);
        self.input.sync_editor(scene);
        if animated && self.window_status.active {
            self.input.update_tooltip(scene, layout, Instant::now());
        }
        self.renderer_needs_redraw = false;
        self.frame = Some(prepared);
        self.reconcile_back_gesture();
        let now = if animated {
            self.clock + self.sampled_at
        } else {
            Instant::now()
        };
        let placed = self.flush_pointer_carets(renderer, now);
        if let Some((_, drag)) = &self.embedded_selection_drag
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| !drag.is_current(&self.input, frame.scene()))
        {
            self.input.finish_touch_selection_scroll();
            self.input.set_touch_selection_handles(false);
        }
        let scrolled = animated
            && self
                .frame
                .as_ref()
                .map(PreparedFrame::parts)
                .is_some_and(|(scene, layout)| {
                    PointerCaret::advance_drag_scroll(
                        &renderer.text,
                        &mut self.input,
                        scene,
                        layout,
                        now,
                    )
                });
        if scrolled {
            self.clipboard_edit = None;
        }
        if (placed || scrolled)
            && let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts)
        {
            self.focus_observers.sync_text_editor(&self.input, scene);
            if self.component.scene_dirty() {
                self.refresh_input_frame(renderer);
            }
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let follow = std::mem::take(&mut self.reveal_editor_caret);
        let previous_scroll = self
            .input
            .focused
            .as_ref()
            .map(|t| self.input.text_scroll(&t.path));
        self.ime_area = renderer
            .text
            .editor_ime_area(&mut self.input, scene, layout, follow)
            .or_else(|| self.input.custom_ime_area(scene, layout))
            .or_else(|| self.input.list_typeahead_ime_area(scene, layout));
        // Pointer placement and following the caret can both change the
        // painted position after the main layout loop has settled.
        let current_scroll = self
            .input
            .focused
            .as_ref()
            .map(|t| self.input.text_scroll(&t.path));
        if (placed || scrolled || previous_scroll != current_scroll)
            && let Some(frame) = self.frame.as_ref()
        {
            self.session
                .observers
                .sync_text(frame, &self.input, &mut renderer.text);
            if self.component.scene_dirty() {
                self.refresh_input_frame(renderer);
            }
        }
    }

    pub(super) fn flush_pointer_carets(&mut self, renderer: &Renderer, now: Instant) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            self.pointer_carets.clear();
            return false;
        };
        let mut placed = false;
        for caret in self.pointer_carets.drain(..) {
            if caret.place_at(&renderer.text, &mut self.input, scene, layout, now) {
                self.clipboard_edit = None;
                placed = true;
            }
        }
        placed
    }

    pub(super) fn refresh_input_frame(&mut self, renderer: &mut Renderer) {
        let frame = self.settle_frame(renderer, true);
        let prepared = self.settle_focus(renderer, true, frame);
        let (scene, layout) = prepared.parts();
        self.update_stack_transitions(scene, layout, true);
        self.frame = Some(prepared);
        self.reconcile_back_gesture();
    }

    fn update_stack_transitions(&mut self, scene: &Node, layout: &LayoutNode, animated: bool) {
        if animated && !self.input.reduce_motion() {
            let now = Instant::now();
            self.stack_transitions.advance(now);
            if let Some((previous_scene, previous_layout)) =
                self.frame.as_ref().map(PreparedFrame::parts)
            {
                self.stack_transitions.update_with_input(
                    (previous_scene, previous_layout),
                    (scene, layout),
                    now,
                    Some(&self.input),
                );
            }
        } else {
            self.stack_transitions = StackTransitions::default();
        }
        if self.input.sync_stack_transitions(&self.stack_transitions) {
            self.input.reconcile(scene, layout);
        }
    }

    fn settle_focus(
        &mut self,
        renderer: &mut Renderer,
        animated: bool,
        mut frame: PreparedFrame,
    ) -> PreparedFrame {
        for _ in 0..8 {
            let dirty_on_entry = self.component.scene_dirty();
            let had_requests = !self.focus.is_empty();
            if self.scene_touches.reconcile(
                &mut self.input,
                &mut self.component,
                frame.scene(),
                frame.layout(),
            ) {
                frame = self.settle_frame(renderer, animated);
            }
            for request in self.focus.drain_commands() {
                use xrack_layout::FrameRequestOutcome;
                let (command, scrolled) = match frame.apply_input_request(
                    &mut self.component,
                    &mut self.input,
                    &mut self.scene_touches,
                    request,
                ) {
                    FrameRequestOutcome::Skipped => continue,
                    FrameRequestOutcome::Focus { command, scrolled } => (command, scrolled),
                    FrameRequestOutcome::SceneTouch => {
                        frame = self.settle_frame(renderer, animated);
                        continue;
                    }
                    FrameRequestOutcome::TextEdited { focused } => {
                        self.reveal_editor_caret |= focused;
                        if self.component.scene_dirty() || !self.scroll.is_empty() {
                            frame = self.settle_frame(renderer, animated);
                        }
                        continue;
                    }
                };
                if scrolled {
                    frame = self.settle_frame(renderer, animated);
                }
                if let Some(command) = command {
                    self.input.sync_editor(frame.scene());
                    self.text_command(frame.scene(), command);
                    if self.component.scene_dirty() || !self.scroll.is_empty() {
                        frame = self.settle_frame(renderer, animated);
                    }
                }
            }
            let delivered = self.focus_observers.publish_frame_events(
                &mut self.input,
                &mut self.component,
                &frame,
                self.window_status.active,
            );
            if had_requests || delivered {
                self.session
                    .observers
                    .sync_text(&frame, &self.input, &mut renderer.text);
            }
            // A continuously invalidated scene has already been through
            // settle_frame. Do not multiply its retry budget by the focus
            // loop when no focus command or event could have changed it.
            let stale =
                dirty_on_entry && !had_requests && !delivered && !self.session.has_pending_commit();
            if (stale || !self.component.scene_dirty())
                && self.focus.is_empty()
                && self.scroll.is_empty()
            {
                break;
            }
            frame = self.settle_frame(renderer, animated);
        }
        frame
    }
}
