use super::*;

impl<C: Component> Application<C> {
    pub(super) fn touch_event(&mut self, touch: Touch) {
        let Some(state) = &self.state else {
            return;
        };
        let point = touch
            .location
            .to_logical::<f32>(state.window.scale_factor());
        let point = Point {
            x: point.x,
            y: point.y,
        };
        #[cfg(target_os = "android")]
        if self.android_back_motion(touch.phase, touch.id, point.x) {
            return;
        }
        #[cfg(target_os = "android")]
        if touch.phase == TouchPhase::Started
            && self
                .input
                .focused
                .as_ref()
                .and_then(|target| self.frame.layout()?.at_path(&target.path))
                .is_some_and(|item| item.visible_window_bounds(item.bounds).contains(point))
        {
            self.finish_committed_suggestion();
        }
        #[cfg(target_os = "android")]
        if touch.phase == TouchPhase::Started
            && self.frame.layout().is_some_and(|layout| {
                self.input
                    .touch_text_target(self.frame.scene(), layout, point)
                    .is_some()
            })
            && let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.android_text.as_mut())
        {
            native.request_keyboard();
        }
        self.update_touch(
            touch.device_id,
            touch.id,
            touch.phase,
            point,
            Instant::now(),
        );
    }

    pub(crate) fn update_touch(
        &mut self,
        device: DeviceId,
        id: u64,
        phase: TouchPhase,
        point: Point,
        now: Instant,
    ) {
        let contact = PointerContact::Touch(device, id);
        if phase == TouchPhase::Started {
            self.dismiss_tooltip();
        }
        if self.update_selection_handle_drag(contact, phase, point) {
            return;
        }
        if phase == TouchPhase::Started
            && self.input.touch_selection_target().is_some()
            && !self
                .touch_hold
                .as_ref()
                .is_some_and(|hold| matches!(hold.kind, TouchHoldKind::SelectingText { .. }))
        {
            self.input.set_touch_selection_handles(false);
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
        if let Some(layout) = self.frame.layout() {
            let (consumed, events) = self.scale_rotate.touch(
                &scale_rotate::Context {
                    scene: self.frame.scene(),
                    layout,
                    input: &self.input,
                },
                scale_rotate::ContactId(device, id),
                scale_rotate::phase(phase),
                point,
            );
            self.apply_scale_rotate_batch(events);
            if consumed {
                self.touch_hold = None;
                self.input.finish_touch_selection_scroll();
                return;
            }
        }
        if self.update_touch_hold(contact, phase, point) {
            return;
        }
        let route = match self.scroll_contact {
            Some(ScrollContact::Touch(current_device, current_id, route))
                if current_device == device && current_id == id =>
            {
                Some(route)
            }
            _ => None,
        };
        if matches!(route, Some(TouchRoute::Split)) {
            if matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
                && self.input.split_resize_active()
                && self.input.pointer_position() != Some(point)
                && let Some(layout) = self.frame.layout()
            {
                self.input.pointer_move(self.frame.scene(), layout, point);
                if let Some(resize) = self.input.split_drag(self.frame.scene(), layout) {
                    self.apply_split_resize(resize);
                }
            }
            if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                self.cancel_direct_scroll();
                self.update_editor();
            }
            return;
        }
        let owned = route.is_some();
        match phase {
            TouchPhase::Started
                if self.scroll_contact.is_none()
                    && self.input.drag_position().is_none()
                    && !self.input.split_resize_active()
                    && !self.input.scroll_bar_captured() =>
            {
                if self.input.menu_open() {
                    self.begin_direct_scroll(
                        ScrollContact::Touch(device, id, TouchRoute::Direct),
                        point,
                        now,
                    );
                    return;
                }
                if let Some(update) = self.frame.layout().and_then(|layout| {
                    self.input
                        .touch_scroll_bar_press(self.frame.scene(), layout, point)
                }) {
                    self.scroll_contact =
                        Some(ScrollContact::Touch(device, id, TouchRoute::Direct));
                    self.apply_scroll_bar(update, true);
                    return;
                }
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .touch_range_press(self.frame.scene(), layout, point)
                {
                    self.scroll_contact =
                        Some(ScrollContact::Touch(device, id, TouchRoute::Direct));
                    if let Some(action) = self.input.slider_press(self.frame.scene(), layout) {
                        self.adjust_range(action);
                    } else {
                        self.update_editor();
                    }
                    return;
                }
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .touch_split_press(self.frame.scene(), layout, point)
                {
                    self.scroll_contact = Some(ScrollContact::Touch(device, id, TouchRoute::Split));
                    self.pending_clipboard = None;
                    self.update_editor();
                    return;
                }
                self.begin_direct_scroll(
                    ScrollContact::Touch(device, id, TouchRoute::Direct),
                    point,
                    now,
                );
                if self.scroll_contact.is_some()
                    && let Some(layout) = self.frame.layout()
                {
                    self.input
                        .arm_touch_drag(self.frame.scene(), layout, point, now);
                }
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(current_device, current_id, _))
                    if current_device == device && current_id == id)
                {
                    self.arm_touch_hold(contact, point, now);
                    self.start_pointer(PointerContact::Touch(device, id), point, now);
                }
            }
            TouchPhase::Moved if owned && self.input.touch_range_captured() => {
                self.move_touch_range(point);
            }
            TouchPhase::Ended if owned && self.input.touch_range_captured() => {
                self.move_touch_range(point);
                let released = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.slider_release(self.frame.scene(), layout));
                self.input.finish_touch_range();
                self.scroll_contact = None;
                if let Some(action) = released {
                    self.adjust_range(action);
                } else {
                    self.update_editor();
                }
            }
            TouchPhase::Moved if owned && self.input.scroll_bar_captured() => {
                if let Some(update) = self.frame.layout().map(|layout| {
                    self.input
                        .touch_scroll_bar_drag(self.frame.scene(), layout, point)
                }) {
                    self.apply_scroll_bar(update, false);
                }
            }
            TouchPhase::Moved if owned => {
                let dragging = self.move_drag(point, now);
                if !dragging {
                    self.move_direct_scroll(point, now);
                }
                let kind = if dragging || self.input.direct_pointer_claimed() {
                    PointerEventKind::Cancel
                } else {
                    PointerEventKind::Move
                };
                self.advance_pointer(PointerContact::Touch(device, id), point, kind);
            }
            TouchPhase::Ended if owned && self.input.scroll_bar_captured() => {
                self.scroll_contact = None;
                let update = if let Some(layout) = self.frame.layout() {
                    self.input
                        .release_touch_scroll_bar(self.frame.scene(), layout, point)
                        .unwrap_or(ScrollBarUpdate::Unchanged)
                } else {
                    self.input.finish_touch_scroll_bar();
                    ScrollBarUpdate::Unchanged
                };
                self.apply_scroll_bar(update, true);
            }
            TouchPhase::Cancelled if owned && self.input.finish_touch_scroll_bar() => {
                self.scroll_contact = None;
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            TouchPhase::Ended if owned => {
                let contact = PointerContact::Touch(device, id);
                if self.finish_drag(point) {
                    self.advance_pointer(contact, point, PointerEventKind::Cancel);
                    self.scroll_contact = None;
                } else {
                    self.release_pointer(contact, point, now);
                    self.end_direct_scroll(point, now);
                }
            }
            TouchPhase::Cancelled if owned => {
                self.cancel_drag();
                self.cancel_direct_scroll();
            }
            TouchPhase::Started => {
                self.start_additional_touch(PointerContact::Touch(device, id), point, now)
            }
            phase => self.advance_pointer(
                PointerContact::Touch(device, id),
                point,
                match phase {
                    TouchPhase::Moved => PointerEventKind::Move,
                    TouchPhase::Ended => PointerEventKind::Up,
                    _ => PointerEventKind::Cancel,
                },
            ),
        }
    }
}
