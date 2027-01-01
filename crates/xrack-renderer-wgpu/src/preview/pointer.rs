//! Handle pointer capture, panning, selection, reordering, and wheel input.

use super::*;

impl PreviewScene {
    pub(super) fn begin_pointer_for_device(
        &mut self,
        point: Point,
        touch: bool,
        additive: bool,
    ) -> bool {
        let cancelled = self.cancel_pointer_captures()
            | self.cancel_delay_key()
            | self.cancel_composition_session(None);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let scroll_bar = if touch {
            self.input.touch_scroll_bar_press(scene, layout, point)
        } else {
            self.input.pointer_move(scene, layout, point);
            self.input.scroll_bar_press(scene, layout)
        };
        if let Some(update) = scroll_bar {
            update.apply(&mut self.component, scene);
            self.pointer_capture = Some(PointerCapture::ScrollBar { touch });
            return true;
        }
        if !touch && self.input.press_table_selection_handle(scene, layout) {
            self.pointer_capture = Some(PointerCapture::TableSelection);
            return true;
        }
        if !touch && (self.input.table_resize_cursor() || self.input.table_row_resize_cursor()) {
            self.input.pointer_press_in_scene(scene, layout);
            self.pointer_capture = Some(PointerCapture::TableResize);
            return true;
        }
        if !touch && self.input.press_table_reorder(scene, layout) {
            self.pointer_capture = Some(PointerCapture::TableReorder);
            return true;
        }
        if self.begin_split_drag(point) {
            self.pointer_capture = Some(PointerCapture::Split);
            return true;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        if self.input.range_pointer_press(scene, layout, point) {
            self.pointer_capture = Some(PointerCapture::Range);
            if let Some(input) = self.input.slider_press(scene, layout) {
                self.component
                    .adjust_range_at(scene, &input.path, input.action);
            }
            return true;
        }
        if touch {
            // Keep the full touch route available to arbitrate tap versus pan,
            // including when the initial target is on a 3D material surface.
            return cancelled;
        }
        if self.input.begin_scroll_gesture_with_selection(
            scene,
            layout,
            point,
            Instant::now(),
            ScrollGestureKind::MouseControl,
            additive,
        ) {
            self.pointer_capture = Some(PointerCapture::ScrollGesture);
            return true;
        }
        self.input.pointer_move(scene, layout, point);
        let hovered = self
            .input
            .hovered
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path));
        let observed = hovered.is_some_and(|node| node.button_press_handle().is_some());
        let texture = self.input.texture_pointer_active();
        if !texture
            && !observed
            && !hovered.is_some_and(|node| {
                (node.kind == ItemKind::DelayButton && !node.boolean("checked", false))
                    || (node.kind.is_push_button()
                        && (node.boolean("auto-repeat", false) || node.press_and_hold_handler()))
            })
        {
            return cancelled;
        }
        self.input.pointer_press_in_scene(scene, layout);
        let now = Instant::now();
        self.input.begin_pointer_delay(scene, layout, now);
        self.pointer_capture =
            if self.input.begin_pointer_button_hold(scene, layout, now) || observed || texture {
                Some(PointerCapture::ButtonHold)
            } else if self.input.delay_deadline().is_some() {
                Some(PointerCapture::Delay)
            } else {
                self.input.cancel_press();
                return cancelled;
            };
        true
    }

    pub fn begin_pan(&mut self, point: Point) -> bool {
        let cancelled = self.cancel_pointer_captures() | self.cancel_delay_key();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        if !self.input.begin_scroll_gesture(
            scene,
            layout,
            point,
            Instant::now(),
            ScrollGestureKind::MousePan,
        ) {
            return cancelled;
        }
        self.pointer_capture = Some(PointerCapture::ScrollGesture);
        true
    }

    pub fn move_pointer(&mut self, point: Point) -> bool {
        self.move_pointer_at(point, Instant::now())
    }

    pub(super) fn move_pointer_at(&mut self, point: Point, sampled_at: Instant) -> bool {
        match self.pointer_capture {
            Some(PointerCapture::Split) => self.move_split_drag(point),
            Some(PointerCapture::ScrollGesture) => self
                .frame
                .as_ref()
                .map(PreparedFrame::parts)
                .is_some_and(|(scene, layout)| {
                    let moved = self
                        .input
                        .move_scroll_gesture(scene, layout, point, sampled_at);
                    moved || self.input.has_pending_swipe_events()
                }),
            Some(PointerCapture::ScrollBar { touch }) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                let update = if touch {
                    Some(self.input.touch_scroll_bar_drag(scene, layout, point))
                } else {
                    self.input.pointer_move(scene, layout, point);
                    self.input.scroll_bar_drag(scene, layout)
                };
                update.is_some_and(|update| update.apply(&mut self.component, scene))
            }
            Some(PointerCapture::TableResize) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                let changed = self.input.pointer_move(scene, layout, point);
                if let Some(ControlInput { path, action }) = self
                    .input
                    .table_resize_drag(scene, layout)
                    .or_else(|| self.input.table_row_resize_drag(scene, layout))
                {
                    self.component.control_at(scene, &path, action) || changed
                } else {
                    changed
                }
            }
            Some(PointerCapture::TextSelection) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                if self.input.pointer_position() == Some(point) {
                    return false;
                }
                self.input.pointer_move(scene, layout, point);
                let Some(caret) =
                    PointerCaret::from_pressed(&self.input, scene, layout, point, true)
                else {
                    return false;
                };
                // Preserve a queued press and coalesce later drag positions.
                if self.pointer_carets.len() == 2 {
                    self.pointer_carets.pop();
                }
                self.pointer_carets.push(caret.during_drag());
                true
            }
            Some(PointerCapture::TableReorder) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let moved = self.input.pointer_move(scene, layout, point);
                let now = Instant::now();
                self.input.table_row_move_drag(layout, now)
                    || self.input.table_column_move_drag(layout, now)
                    || moved
            }
            Some(PointerCapture::TableSelection) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _focus = self.focus.enter();
                let moved = self.input.pointer_move(scene, layout, point);
                self.input.move_table_drag_selection(layout, Instant::now()) || moved
            }
            Some(PointerCapture::Range) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                if self.input.pointer_position() == Some(point) {
                    return false;
                }
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.input.pointer_move(scene, layout, point);
                if let Some(input) = self.input.slider_drag(scene, layout) {
                    self.component
                        .adjust_range_at(scene, &input.path, input.action);
                }
                true
            }
            Some(PointerCapture::Delay | PointerCapture::ButtonHold) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.input.pointer_move(scene, layout, point);
                if let Some(ControlInput { path, action }) =
                    self.input.advance_delay(scene, layout, Instant::now())
                {
                    self.component.control_at(scene, &path, action);
                }
                true
            }
            None => false,
        }
    }

    pub fn release_pointer(&mut self, point: Point, click: bool) -> bool {
        self.release_pointer_with_modifiers(point, click, Default::default(), false, Instant::now())
    }

    pub(super) fn release_pointer_with_modifiers(
        &mut self,
        point: Point,
        click: bool,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        sampled_at: Instant,
    ) -> bool {
        let previous = self.last_button_click.take();
        if matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture)) {
            self.pointer_capture = None;
            let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                return false;
            };
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            let end = self.input.end_scroll_gesture_sample(
                scene,
                layout,
                point,
                sampled_at,
                Instant::now(),
            );
            if let Some(ControlInput { path, action }) = end.control {
                self.component.control_at(scene, &path, action);
            } else if end.tap {
                self.click_with_modifiers(point, modifiers, touch, previous, true);
            }
            return true;
        }
        if let Some(PointerCapture::ScrollBar { touch }) = self.pointer_capture {
            self.pointer_capture = None;
            let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                return false;
            };
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            let update = if touch {
                self.input.release_touch_scroll_bar(scene, layout, point)
            } else {
                self.input.pointer_move(scene, layout, point);
                self.input.release_scroll_bar(scene, layout)
            };
            if let Some(update) = update {
                update.apply(&mut self.component, scene);
            }
            return true;
        }
        if let Some(capture @ (PointerCapture::TableSelection | PointerCapture::TableReorder)) =
            self.pointer_capture
        {
            self.move_pointer(point);
            self.pointer_capture = None;
            let committed = match capture {
                PointerCapture::TableReorder => self.finish_table_reorder(),
                _ => self.finish_table_selection(),
            };
            if !committed {
                if click {
                    self.release_pressed_click(modifiers, touch, previous, false);
                } else {
                    self.input.cancel_press();
                }
            }
            return true;
        }
        if matches!(
            self.pointer_capture,
            Some(PointerCapture::TextSelection | PointerCapture::ButtonHold)
        ) {
            self.move_pointer(point);
            self.pointer_capture = None;
            if click {
                self.release_pressed_click(modifiers, touch, previous, false);
            } else {
                self.input.cancel_press();
            }
            return true;
        }
        if self.pointer_capture.is_some() {
            self.move_pointer(point);
            if matches!(self.pointer_capture, Some(PointerCapture::Range))
                && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                && let Some(input) = self.input.slider_release(scene, layout)
            {
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.component
                    .adjust_range_at(scene, &input.path, input.action);
            }
            self.cancel_pointer();
            return true;
        }
        if click {
            self.click_with_modifiers(point, modifiers, touch, previous, false);
        }
        click
    }

    fn finish_table_reorder(&mut self) -> bool {
        let row = self.input.table_row_move_claimed();
        if !row && !self.input.table_column_move_claimed() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            let action = if row {
                self.input.finish_table_row_move(scene, layout)
            } else {
                self.input.finish_table_column_move(scene, layout)
            };
            if let Some(ControlInput { path, action }) = action {
                self.component.control_at(scene, &path, action);
            }
        } else {
            self.input.cancel_press();
        }
        true
    }

    fn finish_table_selection(&mut self) -> bool {
        if !self.input.table_drag_selection_claimed() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) =
                self.input.finish_table_drag_selection(scene, layout)
        {
            self.component.control_at(scene, &path, action);
        } else {
            self.input.cancel_table_drag_selection();
        }
        true
    }

    pub fn cancel_pointer(&mut self) -> bool {
        self.last_button_click = None;
        self.pending_button_double_click = None;
        self.pending_button_click = None;
        let canceled = self.cancel_pointer_captures();
        let scale_rotate = self.scale_rotate.cancel();
        let drag = self.input.cancel_drag();
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return canceled;
        };
        let scene = scene.clone();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut changed = canceled || scale_rotate.is_some();
        if let Some(event) = scale_rotate {
            event.apply(&mut self.component, &scene);
        }
        changed |= self.dispatch_drag(drag, &scene);
        changed
    }

    pub(crate) fn cancel_touch_stream(&mut self) -> bool {
        let selection = self.embedded_selection_drag.take().is_some();
        self.pending_text_menu = None;
        self.input.finish_touch_selection_scroll();
        let changed = self.cancel_pointer();
        // A host-wide cancel ends every physical contact, so no later up will release held IDs.
        self.scale_rotate.reset();
        changed || selection
    }

    fn cancel_pointer_captures(&mut self) -> bool {
        let widgets = self.cancel_widget_capture();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return widgets;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers.cancel_all(&mut context) || widgets
    }

    pub(super) fn cancel_widget_capture(&mut self) -> bool {
        self.widget_contact = None;
        match self.pointer_capture.take() {
            Some(PointerCapture::Split) => self.finish_split_drag(),
            Some(PointerCapture::ScrollGesture) => {
                self.input.cancel_scroll_table_drag();
                self.input.cancel_scroll_gesture();
                true
            }
            Some(PointerCapture::TextSelection) => {
                self.pointer_carets.clear();
                self.input.cancel_press();
                true
            }
            Some(PointerCapture::ScrollBar { touch: true }) => self.input.finish_touch_scroll_bar(),
            Some(PointerCapture::ScrollBar { touch: false }) => self.input.finish_scroll_bar(),
            Some(
                PointerCapture::Delay
                | PointerCapture::ButtonHold
                | PointerCapture::Range
                | PointerCapture::TableSelection
                | PointerCapture::TableResize
                | PointerCapture::TableReorder,
            ) => {
                self.input.cancel_press();
                true
            }
            None => false,
        }
    }

    pub fn begin_split_drag(&mut self, point: Point) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, layout)| self.input.touch_split_press(scene, layout, point))
    }

    pub fn move_split_drag(&mut self, point: Point) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        if !self.input.split_resize_active() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        if let Some(resize) = self.input.split_drag(scene, layout) {
            resize.apply(&mut self.component, scene);
        }
        true
    }

    pub fn finish_split_drag(&mut self) -> bool {
        self.input.finish_split_resize()
    }

    pub fn wheel(&mut self, point: Point, delta: Point, shift: bool) {
        self.wheel_event(
            point,
            WheelEvent {
                delta_x: xrack_runtime::Length(f64::from(delta.x)),
                delta_y: xrack_runtime::Length(f64::from(delta.y)),
                modifiers: xrack_runtime::KeyModifiers {
                    shift,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }

    pub fn wheel_event(&mut self, point: Point, event: WheelEvent) {
        self.wheel_input(point, event, None);
    }

    pub fn wheel_event_with_renderer(
        &mut self,
        renderer: &mut Renderer,
        point: Point,
        event: WheelEvent,
    ) {
        self.wheel_input(point, event, Some(renderer));
    }

    pub(crate) fn wheel_input(
        &mut self,
        point: Point,
        event: WheelEvent,
        mut renderer: Option<&mut Renderer>,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        self.input.dismiss_tooltip();
        let delta = Point {
            x: event.delta_x.0 as f32,
            y: event.delta_y.0 as f32,
        };
        let rows = if delta.y == 0.0 {
            0
        } else {
            delta.y.signum() as isize * ((delta.y.abs() / 28.0).round() as isize).max(1)
        };
        if self.input.menu_scroll(scene, layout, rows)
            || self.input.choice_scroll(scene, layout, rows)
        {
            self.input.reset_wheel_adjustment();
            return true;
        }
        let handled = self
            .input
            .wheel_route(scene, layout, event)
            .map(|route| route.dispatch(&mut self.component, scene));
        if handled == Some(EventResult::Accept) {
            self.input.reset_wheel_adjustment();
            return true;
        }
        if handled.is_some()
            && (self.component.scene_dirty() || !self.focus.is_empty() || !self.scroll.is_empty())
            && let Some(renderer) = renderer.as_deref_mut()
        {
            self.refresh_input_frame(renderer);
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let changed = match self
            .input
            .wheel_adjustment(scene, layout, event, Instant::now())
        {
            Some(WheelAdjustment::Pending) => true,
            Some(WheelAdjustment::Range(input)) => {
                self.component
                    .adjust_range_at(scene, &input.path, input.action)
            }
            Some(WheelAdjustment::Spin(input)) => {
                let scene = scene.clone();
                self.apply_control(&scene, input)
            }
            None => false,
        };
        if changed {
            return true;
        }
        if !event.modifiers.shift
            && delta.y.abs() > delta.x.abs()
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
        {
            let distance = if event.is_line {
                event.lines_y as f32
            } else {
                delta.y
            };
            match self
                .input
                .tumbler_scroll(scene, layout, distance, event.is_line)
            {
                TumblerScroll::Select(ControlInput { path, action }) => {
                    self.component.control_at(scene, &path, action);
                    return true;
                }
                TumblerScroll::Pending => return true,
                TumblerScroll::Unhandled => {}
            }
        }
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            let remaining = renderer.as_deref().map_or(delta, |renderer| {
                renderer
                    .text
                    .scroll_editor_area(&mut self.input, scene, layout, delta)
            });
            return self.input.scroll_wheel_in_scene(
                scene,
                layout,
                remaining,
                event.modifiers.shift && delta.x == 0.0,
            ) || remaining != delta;
        }
        false
    }
}
