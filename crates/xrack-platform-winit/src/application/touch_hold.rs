use super::*;

impl<C: Component> Application<C> {
    pub(super) fn arm_touch_hold(&mut self, contact: PointerContact, point: Point, now: Instant) {
        #[cfg(target_os = "ios")]
        if self
            .state
            .as_ref()
            .and_then(|state| state.file_drop.as_ref())
            .is_some_and(|bridge| bridge.can_drag_text_at(point))
        {
            // UIKit can cancel winit's touch when lifting selected text. The
            // native recognizer follows the hold through the finger's release.
            self.touch_hold = None;
            return;
        }
        self.touch_hold = self.frame.layout().and_then(|layout| {
            let hold_deadline = now + Duration::from_millis(500);
            #[cfg(target_os = "android")]
            if let Some(source) =
                self.file_drags
                    .source_at(self.frame.scene(), layout, &self.input, point)
            {
                return Some(TouchHold {
                    contact,
                    origin: point,
                    deadline: Some(hold_deadline),
                    kind: TouchHoldKind::FileDrag(source),
                });
            }
            let (kind, deadline) = if let Some(target) =
                self.input
                    .touch_context_menu_target(self.frame.scene(), layout, point)
            {
                (TouchHoldKind::ContextMenu(target), hold_deadline)
            } else if let Some(target) =
                self.input
                    .touch_text_target(self.frame.scene(), layout, point)
            {
                PointerCaret::new(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    &target,
                    point,
                    point,
                    false,
                )?;
                (TouchHoldKind::Editor(target), hold_deadline)
            } else {
                let (tooltip, deadline) =
                    self.input
                        .touch_tooltip_at(self.frame.scene(), layout, point, now)?;
                (TouchHoldKind::Tooltip(tooltip), deadline)
            };
            Some(TouchHold {
                contact,
                origin: point,
                deadline: Some(deadline),
                kind,
            })
        });
    }

    pub(super) fn tick_touch_hold(&mut self, now: Instant) {
        // Android drains input before drawing. Touch events that arrive during
        // a stalled frame must reach us before they can be outrun by this timer.
        #[cfg(target_os = "android")]
        let now = self.input_batch_started_at.unwrap_or(now);
        let Some(selection) = self
            .touch_hold
            .take_if(|selection| selection.deadline.is_some_and(|deadline| deadline <= now))
        else {
            return;
        };
        if self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
            || self.scroll_contact.map(PointerContact::for_scroll) != Some(selection.contact)
            || self.pointer_capture.as_ref().is_some_and(|capture| {
                capture.contact == selection.contact
                    && (capture.sequence.press_and_hold_deadline().is_some()
                        || capture.sequence.press_and_hold_triggered())
            })
        {
            return;
        }
        let target = match selection.kind {
            #[cfg(target_os = "android")]
            TouchHoldKind::FileDrag(source) => {
                // NativeActivity sends touches to winit before ordinary Android children see them.
                let current = self.frame.layout().and_then(|layout| {
                    self.file_drags.source_at(
                        self.frame.scene(),
                        layout,
                        &self.input,
                        selection.origin,
                    )
                });
                if current == Some(source) && self.file_drags.begin(source) {
                    self.cancel_pointer_contact(selection.contact);
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                }
                return;
            }
            TouchHoldKind::ContextMenu(target) => {
                if self.input.delay_deadline().is_none()
                    && self.input.button_hold_deadline().is_none()
                    && self.frame.layout().is_some_and(|layout| {
                        self.input.open_touch_context_menu(
                            self.frame.scene(),
                            layout,
                            target,
                            selection.origin,
                        )
                    })
                {
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                    self.update_editor();
                }
                return;
            }
            TouchHoldKind::Tooltip(candidate) => {
                if self.input.delay_deadline().is_none()
                    && self.input.button_hold_deadline().is_none()
                    && self.input.table_touch_hold_deadline().is_none()
                    && let Some(layout) = self.frame.layout()
                    && self.input.show_touch_tooltip(
                        self.frame.scene(),
                        layout,
                        candidate,
                        selection.origin,
                        now,
                    )
                {
                    self.cancel_direct_scroll();
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
                return;
            }
            TouchHoldKind::Editor(target) => target,
            TouchHoldKind::SelectingText { .. } => return,
        };
        self.cancel_drag();
        self.cancel_direct_scroll();
        if self.input.focused.as_ref() != Some(&target) {
            self.commit_spin();
        }
        #[cfg(target_os = "android")]
        if self.input.focused.as_ref() == Some(&target) {
            self.finish_committed_suggestion();
        }
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return;
        };
        if self
            .input
            .touch_text_target(self.frame.scene(), layout, selection.origin)
            .as_ref()
            != Some(&target)
        {
            return;
        }
        let Some(caret) = PointerCaret::new(
            &self.input,
            self.frame.scene(),
            layout,
            &target,
            selection.origin,
            selection.origin,
            false,
        ) else {
            return;
        };
        if self
            .input
            .focus_text_from_touch(self.frame.scene(), layout, target.clone())
            && caret.place(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
            )
            && let Some(node) = target.node_in(self.frame.scene())
        {
            self.pending_clipboard = None;
            self.input
                .apply_text_selection(self.frame.scene(), TextCommand::SelectWord);
            self.input.set_touch_selection_handles(true);
            self.touch_hold = Some(TouchHold {
                deadline: None,
                kind: TouchHoldKind::SelectingText {
                    target,
                    value: self.input.editor_value(node).into_owned(),
                },
                ..selection
            });
            self.update_editor();
        }
    }

    pub(super) fn update_touch_hold(
        &mut self,
        contact: PointerContact,
        phase: TouchPhase,
        point: Point,
    ) -> bool {
        let Some(selection) = self.touch_hold.as_ref() else {
            return false;
        };
        if selection.contact != contact {
            if selection.deadline.is_none() {
                return true;
            }
            if phase == TouchPhase::Started {
                self.touch_hold = None;
            }
            return false;
        }
        let distance = (point.x - selection.origin.x).hypot(point.y - selection.origin.y);
        if selection.deadline.is_some() {
            // A queued release or swipe can arrive after the clock deadline.
            // Only the event-loop timer can activate a hold while contact continues.
            if distance > TOUCH_HOLD_SLOP
                || matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
            {
                self.touch_hold = None;
            }
            return false;
        }
        let Some(selection) = self.touch_hold.take() else {
            return false;
        };
        let TouchHoldKind::SelectingText { target, value } = &selection.kind else {
            return false;
        };
        let current = self.touch_text_selection_is_current(target, value);
        if let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            && current
            && matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
            && distance > TOUCH_HOLD_SLOP
            && let Some(caret) = PointerCaret::new(
                &self.input,
                self.frame.scene(),
                layout,
                target,
                selection.origin,
                point,
                true,
            )
        {
            caret.during_touch_drag().place(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
            );
        } else {
            self.input.finish_touch_selection_scroll();
        }
        if phase == TouchPhase::Moved {
            self.touch_hold = Some(selection);
        } else {
            self.input.finish_touch_selection_scroll();
            if phase == TouchPhase::Ended && current {
                self.open_touch_selection_menu(target.clone(), point);
            }
        }
        self.update_editor();
        true
    }

    pub(super) fn update_selection_handle_drag(
        &mut self,
        contact: PointerContact,
        phase: TouchPhase,
        point: Point,
    ) -> bool {
        if let Some(drag) = self.selection_handle_drag.take() {
            if drag.contact != contact {
                self.selection_handle_drag = Some(drag);
                return true;
            }
            if matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
                && drag.selection.is_current(&self.input, self.frame.scene())
                && let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            {
                drag.selection.update(
                    &state.renderer.text,
                    &mut self.input,
                    self.frame.scene(),
                    layout,
                    point,
                );
                if phase == TouchPhase::Ended {
                    self.input.finish_touch_selection_scroll();
                    self.open_touch_selection_menu(drag.selection.target, point);
                } else {
                    self.selection_handle_drag = Some(drag);
                }
            } else {
                self.input.finish_touch_selection_scroll();
                if phase == TouchPhase::Moved {
                    self.selection_handle_drag = Some(drag);
                }
            }
            self.update_editor();
            return true;
        }
        if phase != TouchPhase::Started || self.scroll_contact.is_some() {
            return false;
        }
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        let Some(selection) = TouchSelectionDrag::begin(
            &state.renderer.text,
            &mut self.input,
            self.frame.scene(),
            layout,
            point,
        ) else {
            return false;
        };
        self.pending_clipboard = None;
        self.input.dismiss_menu();
        self.selection_handle_drag = Some(SelectionHandleDrag { contact, selection });
        self.update_editor();
        true
    }

    pub(super) fn touch_text_selection_is_current(&self, target: &Target, value: &str) -> bool {
        self.input.touch_selection_target() == Some(target)
            && self.input.editor_active(&target.path)
            && target
                .node_in(self.frame.scene())
                .is_some_and(|node| self.input.editor_value(node) == value)
    }

    pub(super) fn open_touch_selection_menu(&mut self, target: Target, mut point: Point) {
        let (Some(state), Some(layout)) = (&mut self.state, self.frame.layout()) else {
            return;
        };
        let handles =
            state
                .renderer
                .text
                .touch_selection_handles(self.frame.scene(), layout, &self.input);
        for handle in handles {
            point.y = point.y.max(handle.center.y + 14.0);
        }
        self.input
            .open_touch_text_menu(self.frame.scene(), layout, target, point);
        #[cfg(target_os = "ios")]
        if self.input.menu_open() {
            if state.ios_edit_menu.is_none() {
                state.ios_edit_menu = self.events.as_ref().and_then(|events| {
                    ios::edit_menu::EditMenu::new(&state.window, events.clone())
                });
            }
            if let Some(menu) = &state.ios_edit_menu
                && let Some(snapshot) = self.input.take_native_text_menu()
            {
                if let Some(anchor) = state.renderer.text.editor_menu_anchor(
                    self.frame.scene(),
                    layout,
                    &mut self.input,
                    state.ios_keyboard_occlusion.floating(),
                ) {
                    menu.present(snapshot, anchor);
                } else {
                    menu.dismiss();
                }
            }
        }
    }

    pub(super) fn move_touch_range(&mut self, point: Point) {
        if self.input.pointer_position() == Some(point) {
            return;
        }
        if let Some(layout) = self.frame.layout() {
            self.input.pointer_move(self.frame.scene(), layout, point);
            if let Some(action) = self.input.slider_drag(self.frame.scene(), layout) {
                self.adjust_range(action);
            } else if self.input.has_slider_preview()
                && let Some(state) = &self.state
            {
                state.window.request_redraw();
            }
        }
    }
}
