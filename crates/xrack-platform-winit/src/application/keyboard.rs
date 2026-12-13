use super::*;

impl<C: Component> Application<C> {
    pub(super) fn keyboard_input(&mut self, event: &KeyEvent, is_synthetic: bool) {
        #[cfg(target_os = "ios")]
        {
            let session = self.ios_edit_menu_session();
            match edit_menu_escape_key(
                event,
                is_synthetic,
                &mut self.ios_edit_menu_escape_pressed,
                session,
            ) {
                EditMenuEscapeKey::Continue => {}
                EditMenuEscapeKey::Consume => return,
                EditMenuEscapeKey::Dismiss(session) => {
                    self.dismiss_ios_edit_menu(session);
                    return;
                }
            }
        }
        if event.state == ElementState::Pressed {
            self.input.clear_editor_click();
        }
        let route = (!is_synthetic)
            .then(|| {
                self.input
                    .key_route(self.frame.scene(), self.frame.layout().map(Rc::as_ref)?)
            })
            .flatten();
        let Some(route) = route else {
            self.default_key_input(event, is_synthetic);
            return;
        };
        let (capture, bubble) = if event.state == ElementState::Pressed {
            (KeyPhase::CapturePressed, KeyPhase::Pressed)
        } else {
            (KeyPhase::CaptureReleased, KeyPhase::Released)
        };
        let key = xrack_runtime::KeyEvent {
            key: match &event.logical_key {
                Key::Character(text) => text.to_string(),
                Key::Named(key) => format!("{key:?}"),
                Key::Dead(_) => "Dead".into(),
                Key::Unidentified(_) => "Unidentified".into(),
            },
            text: event.text.as_deref().unwrap_or_default().to_owned(),
            repeat: event.repeat,
            modifiers: self.input_modifiers(),
        };
        if let Some(result) = self.frame.layout().and_then(|layout| {
            route.dispatch(
                &mut self.component,
                self.frame.scene(),
                layout,
                capture,
                &key,
            )
        }) {
            if result == EventResult::Accept {
                self.input.cancel_shortcut_sequence();
                if event.state == ElementState::Released {
                    if let Some(key) = activation_key_value(&event.logical_key) {
                        self.input.key_release_target(key);
                    }
                    if let Some(key) = navigation_key_value(&event.logical_key) {
                        self.input.discard_range_key(key);
                    }
                }
                self.refresh_scene();
                return;
            }
            self.refresh_after_update(false);
        }
        if self.input.focused.as_ref() != Some(route.focused())
            || self.default_key_input(event, is_synthetic)
            || self.input.focused.as_ref() != Some(route.focused())
        {
            return;
        }
        if self
            .frame
            .layout()
            .and_then(|layout| {
                route.dispatch(
                    &mut self.component,
                    self.frame.scene(),
                    layout,
                    bubble,
                    &key,
                )
            })
            .is_some()
        {
            self.refresh_after_update(false);
        }
    }

    pub(crate) fn default_key_input(&mut self, event: &KeyEvent, is_synthetic: bool) -> bool {
        #[cfg(target_os = "android")]
        if self.android_back_key(event) {
            return true;
        }
        if !is_synthetic
            && event.logical_key == Key::Named(NamedKey::Tab)
            && self
                .modifiers
                .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
            && self.shortcut_key(event)
        {
            return true;
        }
        if event.state == ElementState::Pressed
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Tab | NamedKey::Escape)
            )
        {
            self.input.cancel_shortcut_sequence();
            self.input.reset_list_typeahead();
        }
        if event.state == ElementState::Pressed && event.logical_key == Key::Named(NamedKey::Escape)
        {
            if self.cancel_drag() {
                return true;
            }
            if self.input.button_hold_deadline().is_some() {
                self.input.cancel_press();
                self.update_editor();
                return true;
            }
            if self.input.cancel_slider_preview()
                || self.input.has_switch_preview()
                || self.input.tab_move_active()
                || self.input.cancel_table_drag_selection()
                || self.input.cancel_table_row_move()
                || self.input.cancel_delay()
            {
                self.cancel_direct_scroll();
                self.update_editor();
                return true;
            }
        }
        // Android can deliver the preceding shortcut's key-up after a new touch
        // has started. Only key presses interrupt the pointer's scroll/tap route.
        if event.state == ElementState::Pressed {
            self.cancel_direct_scroll_with_key(Some(&event.logical_key));
        }
        if event.state == ElementState::Pressed && event.logical_key != Key::Named(NamedKey::Tab) {
            let dismissed = self.dismiss_tooltip();
            if dismissed && event.logical_key == Key::Named(NamedKey::Escape) {
                return true;
            }
        }
        if event.logical_key == Key::Named(NamedKey::Tab)
            && event.state == ElementState::Pressed
            && !event.repeat
        {
            self.pending_clipboard = None;
            self.commit_spin();
            if self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path))
            {
                let origin = self.input.tab_edit_origin(self.frame.scene());
                if self
                    .input
                    .editor
                    .as_ref()
                    .is_none_or(|editor| editor.preedit.is_empty())
                {
                    let result = self.commit_table_edit();
                    if result == TableEditCommit::Kept {
                        return true;
                    }
                    if matches!(
                        result,
                        TableEditCommit::Changed | TableEditCommit::Unchanged
                    ) && let Some(origin) = origin
                        && self.continue_table_edit(&origin, self.modifiers.shift_key())
                    {
                        return true;
                    }
                } else if origin.is_some() {
                    return true;
                } else {
                    self.input.cancel_table_edit();
                }
            }
            self.input.dismiss_choice();
            self.input.dismiss_menu();
            if self.frame.layout().is_some_and(|layout| {
                self.input
                    .focus_next(self.frame.scene(), layout, self.modifiers.shift_key())
            }) {
                self.relayout();
            } else {
                self.update_editor();
            }
            return true;
        }
        if self.context_menu_key(event)
            || !is_synthetic && self.shortcut_key(event)
            || self.menu_key(event)
        {
            return true;
        }
        if !is_synthetic && self.editor_return(event) {
            return true;
        }
        if self.choice_key(event)
            || self.tab_close_key(event)
            || !is_synthetic && self.list_typeahead_key(event)
            || self.table_edit_key(event)
            || self.selection_key(event)
            || self.tree_toggle_key(event)
            || self.dialog_key(event)
            || self.spin_key(event)
            || self.text_key(event)
            || self.table_clipboard_key(event)
            || self.navigation_key(event)
        {
            return true;
        }
        let Some(key) = activation_key_value(&event.logical_key).filter(|_| !event.repeat) else {
            return false;
        };
        if !self.input.focused.as_ref().is_some_and(|target| {
            self.frame
                .scene()
                .at_path(&target.path)
                .is_some_and(|node| {
                    node.kind != ItemKind::FocusScope
                        && !self.input.is_text_editor(node, target)
                        && !spin_editable(node)
                })
        }) {
            return false;
        }
        if event.state == ElementState::Pressed {
            self.input.key_press_with_scene(self.frame.scene(), key);
            if let Some(layout) = self.frame.layout() {
                let now = Instant::now();
                self.input
                    .begin_key_delay(self.frame.scene(), layout, key, now);
                self.input
                    .begin_key_button_hold(self.frame.scene(), layout, key, now);
            }
            self.flush_button_press_events();
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        } else {
            let target = self.input.key_release_with_scene(self.frame.scene(), key);
            let target = target.map(|target| {
                self.frame
                    .layout()
                    .and_then(|layout| {
                        self.input
                            .current_item_delegate(self.frame.scene(), layout, &target)
                    })
                    .unwrap_or(target)
            });
            if target.is_some() {
                self.last_button_click = None;
            }
            self.activate(target, xrack_runtime::action_trace::Origin::Keyboard);
        }
        true
    }

    fn tab_close_key(&mut self, event: &KeyEvent) -> bool {
        let modifiers = self.input_modifiers();
        if event.state != ElementState::Pressed
            || event.repeat
            || event.logical_key != Key::Named(NamedKey::Delete)
            || modifiers.shift
            || modifiers.control
            || modifiers.alt
            || modifiers.meta
        {
            return false;
        }
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.focused_tab_close(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_key_input(&mut self, event: &KeyEvent, system_back: bool) {
        // Android can forward a raw key-down even when the dispatcher will
        // commit (or cancel) Back on key-up. The queues can drain in either
        // order. Never pass that duplicate through capture or default actions.
        if system_back && event.logical_key == Key::Named(NamedKey::BrowserBack) {
            return;
        }
        self.keyboard_input(event, false);
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_back_key(&mut self, event: &KeyEvent) -> bool {
        if event.logical_key != Key::Named(NamedKey::BrowserBack) {
            return false;
        }
        // One physical Back gesture dismisses at most one layer. Its key-up
        // and repeated key-down events must not reach the layer underneath.
        if event.state != ElementState::Pressed || event.repeat {
            return true;
        }
        let Some(target) = self.android_back_target() else {
            return false;
        };
        self.perform_android_back(target);
        true
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn android_back_target(&self) -> Option<AndroidBackTarget> {
        let (scene, layout) = self.frame.prepared()?.parts();
        if self.input.menu_open() || self.input.choice_open() {
            return Some(
                self.accessibility_escape()
                    .map_or(AndroidBackTarget::Blocked, AndroidBackTarget::Escape),
            );
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return Some(AndroidBackTarget::Blocked);
        }
        if self.input.tooltip_popup(scene, layout).is_some() {
            return Some(AndroidBackTarget::Tooltip);
        }
        if let Some(escape) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .and_then(|action| self.escape_control(action))
            .or_else(|| self.accessibility_escape())
        {
            return Some(AndroidBackTarget::Escape(escape));
        }
        (!layout.dialog_paths().is_empty()
            || layout
                .overlay_paths()
                .iter()
                .any(|path| self.input.allows_popup(layout, path))
            || self.input.window_stack_back(scene, layout)
                == xrack_layout::WindowStackBack::Ambiguous)
            .then_some(AndroidBackTarget::Blocked)
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn perform_android_back(&mut self, target: AndroidBackTarget) {
        match target {
            AndroidBackTarget::Escape(AccessibilityEscape::Control { target, action }) => {
                self.apply_control(ControlInput {
                    path: target.path,
                    action,
                });
            }
            AndroidBackTarget::Escape(request) => self.perform_accessibility_escape(request),
            AndroidBackTarget::Tooltip => {
                self.dismiss_tooltip();
            }
            AndroidBackTarget::Blocked => {}
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn discard_android_back_gesture(&mut self) {
        self.android_back_gesture = None;
        if self.input.discard_system_back()
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn finish_android_back_gesture(
        &mut self,
        commit: bool,
    ) -> Option<AndroidBackTarget> {
        if self.input.finish_system_back(commit)
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        self.android_back_gesture
            .take()
            .map(|gesture| gesture.target)
    }

    #[cfg(target_os = "android")]
    pub(super) fn android_back_motion(&mut self, phase: TouchPhase, id: u64, x: f32) -> bool {
        let Some(gesture) = self.android_back_gesture.as_mut() else {
            return false;
        };
        // NativeActivity can receive the drag through the native input queue
        // without an onBackProgressed callback. Never apply both streams.
        if phase == TouchPhase::Moved && !gesture.system_progress && !self.reduce_motion {
            let (contact, origin) = *gesture.contact.get_or_insert((id, x));
            if contact == id {
                self.update_android_back_motion(|_| x - origin);
            }
        }
        true
    }

    #[cfg(target_os = "android")]
    pub(super) fn android_back_progress(&mut self, progress: f32) {
        if let Some(gesture) = &mut self.android_back_gesture {
            gesture.system_progress |= progress != 0.0;
        }
        self.update_android_back_motion(|width| progress * width);
    }

    #[cfg(target_os = "android")]
    fn update_android_back_motion(&mut self, displacement: impl FnOnce(f32) -> f32) {
        let captured = self
            .android_back_gesture
            .as_ref()
            .map(|gesture| &gesture.target);
        let changed = if let Some(AndroidBackTarget::Escape(AccessibilityEscape::Control {
            target,
            action: ControlAction::StackBack { .. },
        })) = captured
            && self.android_back_target().as_ref() == captured
            && let Some(item) = self
                .frame
                .layout()
                .and_then(|layout| layout.at_path(&target.path))
        {
            self.input.follow_system_back(
                self.frame.scene(),
                &target.path,
                displacement(item.bounds.width),
            )
        } else {
            self.input.discard_system_back()
        };
        if changed && let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn navigation_key(&mut self, event: &KeyEvent) -> bool {
        if event.logical_key == Key::Named(NamedKey::BrowserBack)
            || self.modifiers.alt_key() && event.logical_key == Key::Named(NamedKey::ArrowLeft)
        {
            return event.state == ElementState::Pressed && !event.repeat && self.back_in_stack();
        }
        let Some(key) = navigation_key_value(&event.logical_key) else {
            return false;
        };
        let modifiers = self.input_modifiers();
        if event.state == ElementState::Pressed
            && modifiers.primary
            && modifiers.shift
            && !modifiers.alt
            && let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.tab_move_key(self.frame.scene(), layout, key))
        {
            if let Some(action) = action {
                self.apply_control(action);
            }
            return true;
        }
        if event.state == ElementState::Pressed
            && self.modifiers.alt_key()
            && !self.modifiers.shift_key()
            && !self.modifiers.control_key()
            && !self.modifiers.super_key()
            && let Some(action) = self.frame.layout().and_then(|layout| {
                self.input
                    .table_row_move_key(self.frame.scene(), layout, key)
            })
        {
            self.apply_control(action);
            return true;
        }
        if event.state == ElementState::Pressed
            && let Some(update) = self
                .frame
                .layout()
                .and_then(|layout| self.input.scroll_bar_key(self.frame.scene(), layout, key))
        {
            self.apply_scroll_bar(update, false);
            return true;
        }
        if event.state == ElementState::Pressed
            && let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.split_key(self.frame.scene(), layout, key))
        {
            self.apply_split_resize(input);
            return true;
        }
        if let Some(input) = self.frame.layout().and_then(|layout| {
            self.input.slider_key(
                self.frame.scene(),
                layout,
                key,
                event.state == ElementState::Pressed,
            )
        }) {
            self.adjust_range(input);
            return true;
        }
        if event.state == ElementState::Pressed
            && self.frame.layout().is_some_and(|layout| {
                self.input
                    .calendar_page_key(self.frame.scene(), layout, key)
            })
        {
            self.relayout();
            return true;
        }
        let operation = self.row_selection(true);
        if event.state == ElementState::Pressed
            && let Some(input) = self.frame.layout().and_then(|layout| {
                self.input
                    .tree_key_with_selection(self.frame.scene(), layout, key, operation)
                    .or_else(|| {
                        self.input.list_key_with_selection(
                            self.frame.scene(),
                            layout,
                            key,
                            operation,
                        )
                    })
                    .or_else(|| self.input.group_key(self.frame.scene(), layout, key))
                    .or_else(|| {
                        self.input
                            .page_indicator_key(self.frame.scene(), layout, key)
                    })
                    .or_else(|| self.input.calendar_key(self.frame.scene(), layout, key))
                    .or_else(|| self.input.tumbler_key(self.frame.scene(), layout, key))
                    .or_else(|| {
                        self.input
                            .swipe_delegate_key(self.frame.scene(), layout, key)
                    })
                    .or_else(|| self.input.swipe_key(self.frame.scene(), layout, key))
            })
        {
            self.apply_control(input);
            return true;
        }
        false
    }

    pub(super) fn back_in_stack(&mut self) -> bool {
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.stack_back(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    fn tree_toggle_key(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed
            || event.repeat
            || !matches!(
                event.logical_key,
                Key::Named(NamedKey::Enter | NamedKey::Space)
            )
        {
            return false;
        }
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.tree_toggle(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    pub(super) fn row_selection(&self, keyboard: bool) -> RowSelection {
        RowSelection::from_modifiers(self.input_modifiers(), keyboard)
    }

    fn selection_key(&mut self, event: &KeyEvent) -> bool {
        let key = match &event.logical_key {
            Key::Named(NamedKey::Space) => " ",
            Key::Named(NamedKey::Escape) => "Escape",
            Key::Character(key) => key.as_str(),
            _ => return false,
        };
        let input = self.frame.layout().and_then(|layout| {
            self.input
                .selection_key_action(self.frame.scene(), layout, key, self.input_modifiers())
        });
        let Some(input) = input else {
            return false;
        };
        if event.state == ElementState::Pressed && !event.repeat {
            self.apply_control(input);
        }
        true
    }
}
