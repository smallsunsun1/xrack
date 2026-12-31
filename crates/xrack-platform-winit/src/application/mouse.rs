use super::*;

impl<C: Component> Application<C> {
    pub(super) fn window_chrome_press(&mut self) -> bool {
        let edge = self.window_resize_cursor();
        let (Some(layout), Some(state)) = (self.frame.layout(), &mut self.state) else {
            return false;
        };
        if state.presentation.observed().full_screen
            || state.is_native_full_screen()
            || state.presentation.is_switching_full_screen()
        {
            return false;
        }
        if edge.is_some_and(|edge| state.begin_client_resize(edge)) {
            self.input.cancel_press();
        } else if !self.input.arm_window_move(self.frame.scene(), layout) {
            return false;
        }
        self.pending_clipboard = None;
        self.input.cancel_shortcut_sequence();
        self.dismiss_tooltip();
        true
    }

    pub(crate) fn left_pointer(&mut self, state: ElementState, click: Option<PointerClick>) {
        self.left_pointer_with_mode(state, click, false);
    }

    pub(super) fn left_pointer_with_mode(
        &mut self,
        state: ElementState,
        click: Option<PointerClick>,
        replay: bool,
    ) {
        let previous_button = if state == ElementState::Released {
            self.last_button_click.take()
        } else {
            None
        };
        let previous_click = if state == ElementState::Released {
            self.last_pointer_click.take()
        } else {
            None
        };
        if state == ElementState::Released && self.input.table_row_move_claimed() {
            let action = self
                .frame
                .layout()
                .and_then(|layout| self.input.finish_table_row_move(self.frame.scene(), layout));
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_table_row_move();
                self.update_editor();
            }
            return;
        }
        if state == ElementState::Released && self.input.table_drag_selection_claimed() {
            let action = self.frame.layout().and_then(|layout| {
                self.input
                    .finish_table_drag_selection(self.frame.scene(), layout)
            });
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_table_drag_selection();
                self.update_editor();
            }
            return;
        }
        if state == ElementState::Released
            && let Some(point) = self.input.drag_position()
            && self.finish_drag(point)
        {
            return;
        }
        if state == ElementState::Pressed {
            self.pending_clipboard = None;
            if self.frame.layout().is_some_and(|layout| {
                self.input.menu_press(self.frame.scene(), layout)
                    || self.input.choice_press(self.frame.scene(), layout)
            }) {
                self.update_editor();
                return;
            }
            if self.input.pointer_on_stack_slide() {
                return;
            }
            if let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.popup_outside_press(self.frame.scene(), layout))
            {
                self.apply_control(action);
            }
            if let Some(update) = self
                .frame
                .layout()
                .and_then(|layout| self.input.scroll_bar_press(self.frame.scene(), layout))
            {
                self.apply_scroll_bar(update, true);
                return;
            }
            if self
                .frame
                .layout()
                .is_some_and(|layout| self.input.dialog_pointer_press(layout))
            {
                self.update_editor();
                return;
            }
            if self.frame.layout().is_some_and(|layout| {
                self.input
                    .press_table_selection_handle(self.frame.scene(), layout)
            }) {
                self.update_editor();
                return;
            }
            if self.input.focused != self.input.hovered && !self.input.table_row_resize_cursor() {
                self.commit_spin();
            }
            if let Some(layout) = self.frame.layout() {
                if replay {
                    self.input.replay_tap_in_scene(self.frame.scene(), layout);
                } else {
                    self.input
                        .pointer_press_in_scene(self.frame.scene(), layout);
                }
            } else {
                self.input.pointer_press();
            }
            if let Some(point) = self.input.pointer_position() {
                if let Some(layout) = self.frame.layout() {
                    self.input.arm_drag(self.frame.scene(), layout, point);
                    self.input.arm_table_drag_selection(
                        self.frame.scene(),
                        layout,
                        self.modifiers.control_key() || self.modifiers.super_key(),
                    );
                }
                if !self.input.table_row_resize_cursor() {
                    let mouse_press = click
                        .as_ref()
                        .filter(|sample| !replay && sample.touch_device.is_none())
                        .map(|sample| sample.time);
                    self.place_text_caret(point, self.modifiers.shift_key(), mouse_press, false);
                }
            }
            if let Some(layout) = self.frame.layout() {
                let now = Instant::now();
                self.input
                    .begin_pointer_delay(self.frame.scene(), layout, now);
                self.input
                    .begin_pointer_button_hold(self.frame.scene(), layout, now);
                self.input.split_press(self.frame.scene(), layout);
                let _step_pressed = self.input.spin_press(self.frame.scene(), layout);
                #[cfg(target_os = "android")]
                if let Some(state) = &mut self.state {
                    // A stepper changes a number without opening an editor.
                    // A later tap on the text body restores native text input.
                    state.android_spin_step_focus = self
                        .input
                        .focused
                        .as_ref()
                        .filter(|_| _step_pressed)
                        .cloned();
                }
                #[cfg(target_os = "ios")]
                if let Some(state) = &mut self.state {
                    if !_step_pressed && self.input.hovered == self.input.focused {
                        state.ios_keyboard_dismissed_focus = None;
                    }
                    state.ios_spin_step_focus = self
                        .input
                        .focused
                        .as_ref()
                        .filter(|target| {
                            _step_pressed
                                && !state
                                    .ios_text
                                    .as_ref()
                                    .is_some_and(|input| input.editing(target))
                        })
                        .cloned();
                }
            }
            if let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.slider_press(self.frame.scene(), layout))
            {
                self.adjust_range(input);
            }
            self.update_editor();
        } else if self.input.scroll_bar_captured() {
            let update = if let Some(layout) = self.frame.layout() {
                self.input
                    .release_scroll_bar(self.frame.scene(), layout)
                    .unwrap_or(ScrollBarUpdate::Unchanged)
            } else {
                self.input.finish_scroll_bar();
                ScrollBarUpdate::Unchanged
            };
            self.apply_scroll_bar(update, true);
        } else if self.input.menu_open() {
            if let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.menu_release(self.frame.scene(), layout))
            {
                self.apply_control(action);
            } else {
                self.update_editor();
            }
        } else if self.input.choice_open() {
            if let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.choice_release(self.frame.scene(), layout))
            {
                self.apply_control(input);
            } else {
                self.update_editor();
            }
        } else if let Some(action) = self.frame.layout().and_then(|layout| {
            self.input
                .dialog_pointer_release(self.frame.scene(), layout)
        }) {
            self.apply_control(action);
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.spin_release(self.frame.scene(), layout))
        {
            self.apply_control(input);
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.slider_release(self.frame.scene(), layout))
        {
            self.adjust_range(input);
        } else if self.input.finish_split_resize() || self.input.finish_table_resize() {
            self.layout_changed(true);
        } else if self.input.table_column_move_claimed() {
            let action = self.frame.layout().and_then(|layout| {
                self.input
                    .finish_table_column_move(self.frame.scene(), layout)
            });
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_press();
                self.update_editor();
            }
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.control_part_release(self.frame.scene(), layout))
        {
            self.apply_control(input);
        } else if let Some(input) = self.input.table_header_release(
            self.frame.scene(),
            self.row_selection(false),
            self.modifiers.alt_key(),
        ) {
            self.apply_control(input);
        } else {
            let target = self.input.pointer_release_target();
            if let Some(target) = &target
                && let Some(inspector) = self.component.window_inspector(&self.base_scene)
            {
                inspector.record_click(self.frame.scene(), &target.path);
            }
            let edit_target = if self.row_selection(false) == RowSelection::Replace {
                target.as_ref()
            } else {
                None
            };
            let editing = self.frame.layout().is_some_and(|layout| {
                self.input
                    .table_cell_click(self.frame.scene(), layout, edit_target, Instant::now())
            });
            let double_button = click
                .as_ref()
                .zip(target.as_ref())
                .and_then(|(click, target)| {
                    let candidate = ButtonClick::new(
                        self.frame.scene(),
                        target,
                        click.touch_device,
                        (click.point, click.time),
                    )?;
                    if previous_button.is_some_and(|previous| candidate.follows(&previous)) {
                        Some(candidate)
                    } else {
                        self.last_button_click = Some(candidate);
                        None
                    }
                });
            let touch = click
                .as_ref()
                .is_some_and(|click| click.touch_device.is_some());
            if touch
                && let Some(point) = click.as_ref().map(|tap| tap.point)
                && let Some(layout) = self.frame.layout()
                && self
                    .input
                    .touch_text_target(self.frame.scene(), layout, point)
                    .as_ref()
                    .is_some_and(|target| self.input.focused.as_ref() == Some(target))
            {
                self.input.set_touch_selection_handles(true);
            }
            let double_click = click.zip(target.as_ref()).and_then(|(click, target)| {
                let handle = self
                    .frame
                    .scene()
                    .interactive_at_path(&target.path)?
                    .pointer_handle()?;
                if previous_click.is_some_and(|(prior, row, previous)| {
                    prior == handle && row == target.row_key && click.follows(&previous)
                }) {
                    Some(handle)
                } else {
                    self.last_pointer_click = Some((handle, target.row_key, click));
                    None
                }
            });
            let origin = if touch {
                xrack_runtime::action_trace::Origin::Touch
            } else {
                xrack_runtime::action_trace::Origin::Mouse
            };
            self.activate_with_double_click(target, double_click, origin);
            if let (Some(click), Some(layout)) = (double_button, self.frame.layout())
                && click.deliver(&mut self.component, &self.input, self.frame.scene(), layout)
            {
                self.refresh_scene();
            }
            if editing {
                self.update_editor();
            }
        }
    }

    pub(crate) fn begin_direct_scroll(
        &mut self,
        contact: ScrollContact,
        point: Point,
        now: Instant,
    ) {
        let kind = match contact {
            ScrollContact::Touch(..) => ScrollGestureKind::Touch,
            ScrollContact::MousePan(_) => ScrollGestureKind::MousePan,
            ScrollContact::MouseControl(_) => ScrollGestureKind::MouseControl,
            ScrollContact::MouseViewport(_) => {
                unreachable!("a viewport pan starts with an ordinary press")
            }
        };
        let overscroll = self.input.overscroll_frame();
        let additive = kind == ScrollGestureKind::MouseControl
            && (self.modifiers.control_key() || self.modifiers.super_key());
        if self.frame.layout().is_some_and(|layout| {
            self.input.begin_scroll_gesture_with_selection(
                self.frame.scene(),
                layout,
                point,
                now,
                kind,
                additive,
            )
        }) {
            self.scroll_contact = Some(contact);
            self.pending_clipboard = None;
            if overscroll != self.input.overscroll_frame() {
                self.relayout_with_caret(false);
            } else {
                self.layout_changed(false);
            }
        }
    }

    pub(super) fn requested_drag_action(&self) -> Option<DragAction> {
        xrack_runtime::KeyModifiers {
            control: self.modifiers.control_key(),
            shift: self.modifiers.shift_key(),
            ..Default::default()
        }
        .drag_action()
    }

    pub(super) fn dispatch_drag(&mut self, update: DragUpdate) -> bool {
        let mut handled = false;
        for event in update.events {
            handled |= event.apply(&mut self.component, self.frame.scene());
        }
        handled
    }

    fn apply_drag(&mut self, update: DragUpdate) -> bool {
        let captured = update.captured;
        if self.dispatch_drag(update) {
            self.refresh_scene();
        }
        if captured && let Some(state) = &self.state {
            self.update_pointer_cursor();
            state.window.request_redraw();
        }
        captured
    }

    pub(super) fn move_drag(&mut self, point: Point, now: Instant) -> bool {
        let requested = self.requested_drag_action();
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let update = self
            .input
            .drag_motion_at(self.frame.scene(), layout, point, requested, now);
        self.apply_drag(update)
    }

    pub(super) fn finish_drag(&mut self, point: Point) -> bool {
        let requested = self.requested_drag_action();
        let update = if let Some(layout) = self.frame.layout() {
            self.input
                .finish_drag(self.frame.scene(), layout, point, requested)
        } else {
            self.input.cancel_drag()
        };
        self.apply_drag(update)
    }

    pub(super) fn cancel_drag(&mut self) -> bool {
        let update = self.input.cancel_drag();
        self.apply_drag(update)
    }

    pub(super) fn flush_swipe_events(&mut self, previous: Option<&Node>) -> bool {
        let mut delivered = false;
        loop {
            if let Some(layout) = self.frame.layout() {
                self.input.reconcile_swipe(self.frame.scene(), layout);
            }
            let events = self.input.take_swipe_events();
            if events.is_empty() {
                return delivered;
            }
            delivered = true;
            for event in events {
                let scene = if event.matches(self.frame.scene()) {
                    &*self.frame.scene()
                } else {
                    previous.unwrap_or(self.frame.scene())
                };
                event.apply(&mut self.component, scene);
            }
        }
    }

    pub(super) fn flush_button_press_events(&mut self) -> bool {
        self.frame.layout().is_some_and(|layout| {
            self.input
                .dispatch_button_press_events(&mut self.component, self.frame.scene(), layout)
        })
    }
}
