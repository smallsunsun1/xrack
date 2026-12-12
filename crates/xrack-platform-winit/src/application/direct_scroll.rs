use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn move_direct_scroll(&mut self, point: Point, now: Instant) -> bool {
        let was_claimed = self.input.mouse_viewport_pan_claimed();
        let was_dragging_table = self.input.scroll_table_drag_claimed();
        let moved = self.frame.layout().is_some_and(|layout| {
            self.input
                .move_scroll_gesture(self.frame.scene(), layout, point, now)
        });
        #[cfg(target_os = "ios")]
        let dismissed_keyboard = self.dismiss_ios_keyboard_for_scroll();
        #[cfg(target_os = "android")]
        self.dismiss_android_keyboard_for_scroll();
        #[cfg(not(target_os = "ios"))]
        let dismissed_keyboard = false;
        let claimed = self.input.mouse_viewport_pan_claimed();
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        } else if moved && self.input.scroll_table_drag_claimed() {
            if !was_dragging_table {
                self.update_editor();
            } else if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        } else if moved {
            self.relayout_after_scroll();
        } else if dismissed_keyboard {
            self.layout_changed(false);
        } else if claimed && !was_claimed {
            self.update_editor();
        }
        if self.flush_button_press_events() {
            self.refresh_scene();
        }
        claimed
    }

    #[cfg(target_os = "ios")]
    fn dismiss_ios_keyboard_for_scroll(&mut self) -> bool {
        if !self.input.take_scroll_keyboard_dismissal()
            || self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return false;
        }
        let (Some(state), Some(target)) = (&mut self.state, &self.input.focused) else {
            return false;
        };
        let Some(editor) = &state.ios_text else {
            return false;
        };
        if state.ios_keyboard_dismissed_focus.is_some()
            || !editor.can_dismiss_for_scroll(target)
            || !ios::software_keyboard_visible(&state.window, editor)
        {
            return false;
        }
        state.ios_keyboard_dismissed_focus = Some(target.clone());
        true
    }

    #[cfg(target_os = "android")]
    fn dismiss_android_keyboard_for_scroll(&mut self) {
        if !self.input.take_scroll_keyboard_dismissal() {
            return;
        }
        // Android IMEs can mark an already committed word for suggestions.
        self.finish_committed_suggestion();
        if !self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
            && let Some(state) = &self.state
            && let Some((native, target)) =
                state.android_text.as_ref().zip(self.input.focused.as_ref())
        {
            native.dismiss_keyboard_for_scroll(target);
        }
    }

    pub(super) fn relayout_after_scroll(&mut self) {
        if self.component.scene_dirty() {
            self.sync_base_scene();
        }
        self.relayout_with_caret(false);
    }

    pub(crate) fn end_direct_scroll(&mut self, point: Point, now: Instant) {
        let contact = self.scroll_contact.take();
        let Some(layout) = self.frame.layout() else {
            self.cancel_direct_scroll();
            return;
        };
        let outcome = self
            .input
            .end_scroll_gesture(self.frame.scene(), layout, point, now);
        #[cfg(target_os = "ios")]
        self.dismiss_ios_keyboard_for_scroll();
        #[cfg(target_os = "android")]
        self.dismiss_android_keyboard_for_scroll();
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        }
        if outcome.scrolled {
            self.relayout_after_scroll();
        }
        if let Some(control) = outcome.control {
            self.apply_control(control);
        }
        if (outcome.tap
            || matches!(
                contact,
                Some(
                    ScrollContact::MousePan(_)
                        | ScrollContact::MouseControl(_)
                        | ScrollContact::MouseViewport(_)
                )
            ))
            && let Some(layout) = self.frame.layout()
        {
            self.input.pointer_move(self.frame.scene(), layout, point);
        }
        let previous_target = self.input.hovered.clone();
        let handled = self.flush_button_press_events();
        if handled {
            self.refresh_scene();
        }
        if outcome.tap && (!handled || previous_target == self.input.hovered) {
            let touch_device = match contact {
                Some(ScrollContact::Touch(device, _, _)) => Some(device),
                _ => None,
            };
            self.left_pointer_with_mode(ElementState::Pressed, None, true);
            self.left_pointer(
                ElementState::Released,
                Some(PointerClick {
                    touch_device,
                    point,
                    time: now,
                }),
            );
            self.input.pointer_leave();
        } else if !matches!(contact, Some(ScrollContact::MousePan(_))) {
            self.last_pointer_click = None;
            self.last_button_click = None;
        }
        self.layout_changed(false);
    }

    pub(super) fn cancel_direct_scroll(&mut self) {
        self.cancel_direct_scroll_with_key(None);
    }

    pub(super) fn cancel_direct_scroll_with_key(&mut self, key: Option<&Key>) {
        self.touch_hold = None;
        if self.pointer_capture.as_ref().is_some_and(|capture| {
            self.scroll_contact.map(PointerContact::for_scroll) == Some(capture.contact)
        }) {
            self.cancel_pointer();
        }
        let range_capture = self.input.touch_range_captured();
        let split_capture = match self.scroll_contact {
            Some(ScrollContact::Touch(_, _, TouchRoute::Split)) => {
                self.input.finish_split_resize();
                self.input.pointer_leave();
                true
            }
            Some(ScrollContact::Touch(_, _, TouchRoute::Direct)) => {
                self.input.finish_touch_scroll_bar();
                self.input.finish_touch_range();
                false
            }
            _ => false,
        };
        self.scroll_contact = None;
        let preview = self.input.tab_move_active()
            || self.input.tumbler_preview().is_some()
            || self.input.has_switch_preview()
            || self.input.has_swipe_preview()
            || self.input.drawer_preview().is_some()
            || self.input.has_overscroll();
        let table_drag = self.input.cancel_scroll_table_drag();
        match (self.frame.layout(), key) {
            (Some(layout), Some(Key::Named(NamedKey::Tab))) => self
                .input
                .cancel_scroll_gesture_for_picker_key(self.frame.scene(), layout, false),
            (Some(layout), Some(key)) if activation_key_value(key).is_some() => self
                .input
                .cancel_scroll_gesture_for_picker_key(self.frame.scene(), layout, true),
            _ => self.input.cancel_scroll_gesture(),
        }
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        } else if preview || self.component.scene_dirty() {
            self.relayout_after_scroll();
        } else if (table_drag || range_capture || split_capture)
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }
}
