use super::*;

impl<C: Component> Application<C> {
    fn deliver_pointer(&mut self, delivery: PointerDelivery) {
        delivery.apply(&mut self.component, self.frame.scene());
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    pub(crate) fn start_pointer(&mut self, contact: PointerContact, point: Point, now: Instant) {
        if self.input.direct_pointer_claimed() || self.input.drag_position().is_some() {
            return;
        }
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            return;
        }
        let Some((mut sequence, delivery)) = self.new_pointer_sequence(contact, point, now) else {
            return;
        };
        if contact == PointerContact::Mouse(PointerButton::Primary)
            && !self.input.owns_pointer_press(sequence.target())
        {
            return;
        }
        if self.pointer_capture.is_some() {
            self.cancel_pointer();
        }
        if matches!(contact, PointerContact::Touch(..)) {
            if self
                .additional_touch_captures
                .iter()
                .any(|capture| capture.sequence.target() == sequence.target())
            {
                sequence.disable_press_and_hold();
                self.input.cancel_pointer_activation(sequence.target());
            }
            self.advance_touch_finger_id();
        }
        self.pointer_capture = Some(CapturedPointer { contact, sequence });
        self.deliver_pointer(delivery);
        self.refresh_dependencies();
    }

    fn new_pointer_sequence(
        &self,
        contact: PointerContact,
        point: Point,
        now: Instant,
    ) -> Option<(PointerSequence, PointerDelivery)> {
        let (button, is_touch) = contact.payload();
        let event = PointerEvent {
            button,
            is_touch,
            touch_finger_id: if is_touch {
                (self.next_touch_finger_id > 0).then_some(self.next_touch_finger_id)?
            } else {
                0
            },
            modifiers: self.input_modifiers(),
            ..Default::default()
        };
        self.input.begin_pointer_sequence(
            self.frame.scene(),
            self.frame.layout()?,
            point,
            event,
            now,
        )
    }

    fn advance_touch_finger_id(&mut self) {
        self.next_touch_finger_id = self
            .next_touch_finger_id
            .checked_add(1)
            .filter(|id| *id < xrack_runtime::FIRST_SCENE_TOUCH_FINGER_ID)
            .unwrap_or_default();
    }

    fn accepts_additional_touch(&self, target: &Target) -> bool {
        self.frame
            .scene()
            .at_path(&target.path)
            .is_some_and(|node| node.boolean("multi-touch", false))
    }

    pub(super) fn start_additional_touch(
        &mut self,
        contact: PointerContact,
        point: Point,
        now: Instant,
    ) {
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
            || self
                .additional_touch_captures
                .iter()
                .any(|capture| capture.contact == contact)
        {
            return;
        }
        let Some((mut sequence, delivery)) = self.new_pointer_sequence(contact, point, now) else {
            return;
        };
        if !self.accepts_additional_touch(sequence.target()) {
            return;
        }
        if let Some(primary) = &mut self.pointer_capture
            && matches!(primary.contact, PointerContact::Touch(..))
            && primary.sequence.target() == sequence.target()
        {
            primary.sequence.disable_press_and_hold();
            self.input
                .cancel_pointer_activation(primary.sequence.target());
        }
        sequence.disable_press_and_hold();
        self.advance_touch_finger_id();
        self.additional_touch_captures
            .push(CapturedPointer { contact, sequence });
        self.deliver_pointer(delivery);
        self.refresh_dependencies();
    }

    pub(super) fn advance_pointer(
        &mut self,
        contact: PointerContact,
        point: Point,
        kind: PointerEventKind,
    ) {
        let additional = self
            .additional_touch_captures
            .iter()
            .position(|capture| capture.contact == contact);
        let mut capture = if let Some(index) = additional {
            self.additional_touch_captures.remove(index)
        } else if let Some(capture) = self
            .pointer_capture
            .take_if(|capture| capture.contact == contact)
        {
            capture
        } else {
            return;
        };
        let modifiers = self.input_modifiers();
        let delivery = if kind == PointerEventKind::Cancel
            || additional.is_some() && !self.accepts_additional_touch(capture.sequence.target())
        {
            None
        } else {
            self.frame.layout().and_then(|layout| {
                capture.sequence.sample(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    point,
                    kind,
                    modifiers,
                )
            })
        };
        if let Some(delivery) = delivery {
            if kind == PointerEventKind::Move {
                if let Some(index) = additional {
                    self.additional_touch_captures.insert(index, capture);
                } else {
                    self.pointer_capture = Some(capture);
                }
            } else if capture.sequence.press_and_hold_triggered() {
                self.last_pointer_click = None;
                self.last_button_click = None;
                self.input
                    .cancel_pointer_activation(capture.sequence.target());
            }
            self.deliver_pointer(delivery);
        } else if additional.is_some() {
            self.deliver_pointer_cancel(capture.sequence);
        } else {
            self.cancel_captured_pointer(capture);
        }
        self.refresh_dependencies();
    }

    pub(super) fn cancel_pointer(&mut self) {
        self.last_pointer_click = None;
        self.last_button_click = None;
        if let Some(capture) = self.pointer_capture.take() {
            self.cancel_captured_pointer(capture);
        }
    }

    pub(super) fn cancel_all_pointers(&mut self) {
        self.touch_hold = None;
        self.selection_handle_drag = None;
        self.input.finish_touch_selection_scroll();
        self.input.set_touch_selection_handles(false);
        self.cancel_pointer();
        for capture in std::mem::take(&mut self.additional_touch_captures) {
            self.deliver_pointer_cancel(capture.sequence);
        }
    }

    pub(super) fn cancel_pointer_contact(&mut self, contact: PointerContact) {
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            self.cancel_pointer();
        } else if let Some(index) = self
            .additional_touch_captures
            .iter()
            .position(|capture| capture.contact == contact)
        {
            let capture = self.additional_touch_captures.remove(index);
            self.deliver_pointer_cancel(capture.sequence);
        }
    }

    fn cancel_captured_pointer(&mut self, capture: CapturedPointer) {
        self.last_pointer_click = None;
        self.last_button_click = None;
        if capture.contact.payload().0 == PointerButton::Primary {
            self.input
                .cancel_pointer_activation(capture.sequence.target());
        }
        self.deliver_pointer_cancel(capture.sequence);
    }

    fn deliver_pointer_cancel(&mut self, sequence: PointerSequence) {
        let event = sequence.cancel(self.input_modifiers());
        self.deliver_pointer(event);
    }

    pub(crate) fn reconcile_pointer(&mut self) {
        if self.pointer_capture.as_ref().is_some_and(|capture| {
            self.input.direct_pointer_claimed()
                || capture.contact == PointerContact::Mouse(PointerButton::Primary)
                    && !self.input.owns_pointer_press(capture.sequence.target())
                || self.frame.layout().is_none_or(|layout| {
                    !capture
                        .sequence
                        .is_live(&self.input, self.frame.scene(), layout)
                })
        }) {
            self.cancel_pointer();
        } else if let (Some(capture), Some(layout)) =
            (&mut self.pointer_capture, self.frame.layout())
        {
            capture.sequence.constrain_press_and_hold(
                &self.input,
                self.frame.scene(),
                layout,
                None,
            );
        }
        let mut index = 0;
        while index < self.additional_touch_captures.len() {
            let sequence = &self.additional_touch_captures[index].sequence;
            if self.frame.layout().is_some_and(|layout| {
                sequence.is_live(&self.input, self.frame.scene(), layout)
                    && self.accepts_additional_touch(sequence.target())
            }) {
                index += 1;
            } else {
                let capture = self.additional_touch_captures.remove(index);
                self.deliver_pointer_cancel(capture.sequence);
            }
        }
    }

    pub(super) fn tick_pointer_hold(&mut self, now: Instant) {
        if let (Some(capture), Some(layout)) = (&mut self.pointer_capture, self.frame.layout())
            && capture.sequence.advance_press_and_hold(
                &self.input,
                self.frame.scene(),
                layout,
                &mut self.component,
                now,
            )
        {
            self.last_pointer_click = None;
            self.last_button_click = None;
            self.refresh_dependencies();
        }
    }

    pub(crate) fn move_mouse_pointer(&mut self, point: Point) {
        let Some(contact @ PointerContact::Mouse(_)) =
            self.pointer_capture.as_ref().map(|capture| capture.contact)
        else {
            return;
        };
        let claimed = self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
            || self.input.table_drag_selection_claimed()
            || self.input.table_row_move_claimed();
        let kind = if claimed {
            PointerEventKind::Cancel
        } else {
            PointerEventKind::Move
        };
        self.advance_pointer(contact, point, kind);
    }

    pub(crate) fn release_pointer(&mut self, contact: PointerContact, point: Point, now: Instant) {
        if !self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            return;
        }
        if self.scroll_contact.map(PointerContact::for_scroll) == Some(contact) {
            self.move_direct_scroll(point, now);
        }
        let kind = if self.input.direct_pointer_claimed() {
            PointerEventKind::Cancel
        } else {
            if let (Some(capture), Some(layout)) = (&mut self.pointer_capture, self.frame.layout())
            {
                capture.sequence.constrain_press_and_hold(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    Some(point),
                );
            }
            self.tick_pointer_hold(now);
            PointerEventKind::Up
        };
        self.advance_pointer(contact, point, kind);
    }

    pub(crate) fn wheel_event(
        &self,
        delta: Point,
        lines: Option<Point>,
    ) -> xrack_runtime::WheelEvent {
        xrack_runtime::WheelEvent {
            delta_x: xrack_runtime::Length(f64::from(delta.x)),
            delta_y: xrack_runtime::Length(f64::from(delta.y)),
            lines_x: lines.map_or(0.0, |lines| f64::from(lines.x)),
            lines_y: lines.map_or(0.0, |lines| f64::from(lines.y)),
            is_line: lines.is_some(),
            modifiers: self.input_modifiers(),
            ..Default::default()
        }
    }

    pub(super) fn dispatch_wheel(&mut self, event: xrack_runtime::WheelEvent) -> bool {
        let Some(route) = self
            .frame
            .layout()
            .and_then(|layout| self.input.wheel_route(self.frame.scene(), layout, event))
        else {
            return false;
        };
        let result = route.dispatch(&mut self.component, self.frame.scene());
        self.refresh_dependencies();
        result == EventResult::Accept
    }

    pub(crate) fn adjust_wheel(&mut self, event: xrack_runtime::WheelEvent, now: Instant) -> bool {
        let Some(adjustment) = self.frame.layout().and_then(|layout| {
            self.input
                .wheel_adjustment(self.frame.scene(), layout, event, now)
        }) else {
            return false;
        };
        let changed = match adjustment {
            WheelAdjustment::Pending => return true,
            WheelAdjustment::Range(input) => {
                self.component
                    .adjust_range_at(self.frame.scene(), &input.path, input.action)
            }
            WheelAdjustment::Spin(input) => {
                let changed =
                    self.component
                        .control_at(self.frame.scene(), &input.path, input.action);
                if changed
                    && self
                        .input
                        .focused
                        .as_ref()
                        .is_some_and(|focus| focus.path == input.path)
                {
                    self.input.discard_spin_draft();
                }
                changed
            }
        };
        if changed {
            self.refresh_scene();
        }
        changed
    }
}
