use super::*;

impl<C: Component> Application<C> {
    pub(super) fn place_text_caret(
        &mut self,
        point: Point,
        selecting: bool,
        mouse_press: Option<Instant>,
        dragging: bool,
    ) {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return;
        };
        let Some(pointer) =
            PointerCaret::from_pressed(&self.input, self.frame.scene(), layout, point, selecting)
        else {
            return;
        };
        let pointer = if dragging {
            pointer.during_drag()
        } else if let Some(now) = mouse_press {
            pointer.mouse_press(&mut self.input, now)
        } else {
            pointer
        };
        if pointer.place(
            &state.renderer.text,
            &mut self.input,
            self.frame.scene(),
            layout,
        ) {
            self.pending_clipboard = None;
        }
    }

    pub(super) fn move_text_caret(&mut self, motion: TextAreaMotion, selecting: bool) -> bool {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        if !state.renderer.text.move_editor_caret(
            &mut self.input,
            self.frame.scene(),
            layout,
            motion,
            selecting,
        ) {
            return false;
        }
        self.pending_clipboard = None;
        self.update_editor();
        true
    }

    pub(super) fn scroll_text_area(&mut self, delta: Point) -> Point {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return delta;
        };
        state
            .renderer
            .text
            .scroll_editor_area(&mut self.input, self.frame.scene(), layout, delta)
    }

    #[cfg(target_os = "android")]
    pub(super) fn commit_android_autofill(&mut self, token: i64, changes: Vec<(i32, String)>) {
        let _canvas = self.canvas_callback_scope();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let mut changed = false;
        for (id, value) in changes {
            self.refresh_dependencies();
            let Some(layout) = self.frame.layout() else {
                break;
            };
            let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.android_text.as_mut())
                .filter(|native| native.owns_token(token))
            else {
                break;
            };
            let scene = self.frame.scene();
            if let Some(target) = native.autofill_target(id, &self.input, scene, layout)
                && self
                    .input
                    .autofill_text(&mut self.component, scene, layout, &target, &value)
            {
                self.pending_clipboard = None;
                changed = true;
            }
        }
        if changed {
            self.refresh_scene();
        }
    }

    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn native_editor_current(&mut self) -> bool {
        self.refresh_dependencies();
        if self
            .state
            .as_ref()
            .is_some_and(|state| state.host.editor.stale(&self.input, self.frame.scene()))
        {
            self.update_editor();
            return false;
        }
        true
    }

    #[cfg(target_os = "android")]
    pub(super) fn commit_android_text(&mut self, edit: android::text::Edit) {
        if !self.native_editor_current() {
            return;
        }
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        if self
            .frame
            .scene()
            .at_path(&target.path)
            .is_none_or(|node| node.text_read_only())
        {
            return;
        }
        let accepted = self
            .state
            .as_mut()
            .and_then(|state| state.android_text.as_mut())
            .is_some_and(|native| native.accept(&target, &edit));
        if !accepted {
            return;
        }
        if let Some(state) = &mut self.state {
            state.host.editor.accepted();
        }
        self.apply_android_text(&target, edit);
        if let Some(native) = self
            .state
            .as_mut()
            .and_then(|state| state.android_text.as_mut())
        {
            native.finish_event();
        }
        self.update_editor();
    }

    #[cfg(target_os = "android")]
    fn apply_android_text(&mut self, target: &Target, mut edit: android::text::Edit) {
        if matches!(edit.kind, 2..=4) {
            // Android publishes submit, previous field and next field in this order.
            let navigation = (edit.kind != 2).then_some(edit.kind == 3);
            self.submit_editor_action_with_navigation(target, navigation);
            return;
        }
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        if node.text_client().is_some() {
            if edit.kind == 1 {
                edit.align_preedit();
                node.apply_text_snapshot(&edit.value, edit.anchor);
                node.send_text_event(xrack_runtime::TextClientEvent::Preedit {
                    text: &edit.preedit,
                    cursor: Some((edit.selection.start, edit.selection.end)),
                });
            } else {
                node.apply_text_snapshot(&edit.value, edit.selection);
            }
            return;
        }
        if node.kind == ItemKind::DoubleSpinBox
            || node.input_type() == xrack_runtime::InputType::Decimal
        {
            edit.value = edit
                .value
                .replace(['.', ','], &decimal_separator(node).to_string());
        }
        let changed = self.input.editor_value(node) != edit.value;
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        if changed {
            self.edit_text_from(EditAction::ReplaceAll(&edit.value), EditSource::Ime);
        }
        if self.input.focused.as_ref() != Some(target) {
            return;
        }
        let Some(value) = self
            .frame
            .scene()
            .at_path(&target.path)
            .map(|node| self.input.editor_value(node).into_owned())
            .filter(|value| *value == edit.value)
        else {
            return;
        };
        if edit.kind == 1 {
            edit.align_preedit();
        }
        if let Some(editor) = self.input.editor.as_mut() {
            let selection = if edit.kind == 1 {
                edit.anchor
            } else {
                edit.selection.clone()
            };
            editor.set_selection(
                &value,
                selection.start,
                xrack_layout::TextPosition {
                    offset: selection.end,
                    trailing: false,
                },
            );
            if edit.kind == 1 {
                editor.set_preedit(
                    edit.preedit,
                    Some((edit.selection.start, edit.selection.end)),
                );
            }
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn commit_ios_text(&mut self, edit: ios::text::NativeEdit) {
        if !self.native_editor_current() {
            return;
        }
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(editor) = self
            .state
            .as_mut()
            .and_then(|state| state.ios_text.as_mut())
        else {
            return;
        };
        if !editor.accept(&target, &edit) {
            return;
        }
        if let Some(state) = &mut self.state {
            state.host.editor.accepted();
        }
        let committed = match edit.input {
            ios::text::NativeInput::Command(command) => {
                if self.ios_application_active {
                    if self.run_text_command(command) {
                        self.refresh_scene();
                    } else {
                        self.update_editor();
                    }
                }
                return;
            }
            ios::text::NativeInput::Submit => {
                self.submit_editor_action(&target);
                return;
            }
            ios::text::NativeInput::NavigateField { reverse } => {
                self.submit_editor_action_with_navigation(&target, Some(reverse));
                return;
            }
            ios::text::NativeInput::Preedit {
                value,
                marked,
                selection,
            } => {
                self.pending_clipboard = None;
                if let Some(node) = self.frame.scene().at_path(&target.path) {
                    if node.text_client().is_some() {
                        if let Some(text) = value.get(marked.clone()) {
                            let at = |i: usize| i.clamp(marked.start, marked.end) - marked.start;
                            node.send_text_event(xrack_runtime::TextClientEvent::Preedit {
                                text,
                                cursor: Some((at(selection.start), at(selection.end))),
                            });
                        }
                        self.update_editor();
                        return;
                    }
                    let committed = self.input.editor_value(node).into_owned();
                    if let Some(editor) = &mut self.input.editor {
                        editor.set_native_preedit(&committed, &value, marked, selection);
                        self.update_editor();
                    }
                }
                return;
            }
            ios::text::NativeInput::Commit { value, selection } => Some((value, selection)),
            ios::text::NativeInput::Dismissed { committed } => {
                if self.ios_application_active
                    && let Some(state) = &mut self.state
                    && state.window.has_focus()
                {
                    state.ios_keyboard_dismissed_focus = Some(target.clone());
                    if let Some(menu) = &state.ios_edit_menu {
                        menu.dismiss();
                    }
                }
                self.pending_clipboard = None;
                committed
            }
        };
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
        }
        let Some((mut value, selection)) = committed else {
            self.update_editor();
            return;
        };
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        if node.text_client().is_some() {
            node.apply_text_snapshot(&value, selection);
            self.update_editor();
            return;
        }
        if node.kind == ItemKind::DoubleSpinBox
            || node.input_type() == xrack_runtime::InputType::Decimal
        {
            value = value.replace(['.', ','], &decimal_separator(node).to_string());
        }
        let changes_text = self.input.editor_value(node) != value;
        if changes_text {
            self.edit_text_from(EditAction::ReplaceAll(&value), EditSource::Ime);
        }
        if self.input.focused.as_ref() == Some(&target)
            && let Some(displayed) = self
                .frame
                .scene()
                .at_path(&target.path)
                .map(|node| self.input.editor_value(node).into_owned())
                .filter(|displayed| *displayed == value)
            && let Some(editor) = self.input.editor.as_mut()
        {
            if editor.selection(&displayed) != selection {
                editor.set_selection(
                    &displayed,
                    selection.start,
                    xrack_layout::TextPosition {
                        offset: selection.end,
                        trailing: false,
                    },
                );
                if !changes_text {
                    self.pending_clipboard = None;
                    self.input.break_text_edit_group();
                }
            }
            self.update_editor();
        }
    }

    fn submit_editor_action(&mut self, target: &Target) {
        self.submit_editor_action_with_navigation(target, None);
    }

    fn submit_editor_action_with_navigation(&mut self, target: &Target, navigation: Option<bool>) {
        if self.input.focused.as_ref() != Some(target) {
            return;
        }
        if self.input.table_cell_editing(&target.path) {
            if navigation.is_none() {
                self.commit_table_edit();
            }
            return;
        }
        let Some(layout) = self.frame.layout() else {
            return;
        };
        let Some((submission, control)) =
            self.input
                .submit_editor(&mut self.component, self.frame.scene(), layout, navigation)
        else {
            return;
        };
        if let Some(control) = control {
            self.apply_control(control);
        } else {
            self.refresh_scene();
        }
        if self.frame.layout().is_some_and(|layout| {
            self.input
                .finish_editor_submission(self.frame.scene(), layout, submission)
        }) {
            self.relayout();
        } else {
            self.update_editor();
        }
    }

    pub(super) fn editor_return(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed || event.logical_key != Key::Named(NamedKey::Enter)
        {
            return false;
        }
        let Some(target) = self.input.focused.clone() else {
            return false;
        };
        let Some(node) = target.node_in(self.frame.scene()) else {
            return false;
        };
        #[cfg(target_os = "ios")]
        let native = !is_multiline_text_input(node.kind)
            && self
                .state
                .as_ref()
                .and_then(|state| state.ios_text.as_ref())
                .is_some_and(|input| input.editing(&target));
        #[cfg(not(target_os = "ios"))]
        let native = false;
        if !native && node.return_key() == ReturnKey::Auto {
            return false;
        }
        // UIKit's responder forwards hardware Return as a key event. Use the
        // same field validation and dismissal as its native keyboard action.
        if !event.repeat {
            self.submit_editor_action(&target);
        }
        true
    }

    pub(super) fn submit_text(&mut self, target: &Target, accept_dialog: bool) -> bool {
        if !self
            .frame
            .scene()
            .at_path(&target.path)
            .is_some_and(Node::accepts_text_submission)
        {
            return false;
        }
        if self
            .component
            .dispatch_at(self.frame.scene(), &target.path, "accepted")
        {
            self.refresh_scene();
        } else if accept_dialog
            && let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.dialog_accept(self.frame.scene(), layout))
        {
            self.apply_control(action);
        }
        true
    }

    pub(crate) fn edit_text(&mut self, action: EditAction<'_>) {
        self.edit_text_from(action, EditSource::Keyboard);
    }

    pub(crate) fn edit_text_from(&mut self, action: EditAction<'_>, source: EditSource) {
        self.edit_with_fragment(action, source, None);
    }

    pub(super) fn edit_with_fragment(
        &mut self,
        action: EditAction<'_>,
        source: EditSource,
        fragment: Option<&xrack_runtime::StyledText>,
    ) {
        self.pending_clipboard = None;
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(node) = self
            .frame
            .scene()
            .at_path(&target.path)
            .filter(|node| self.input.is_text_editor(node, &target) || spin_editable(node))
        else {
            return;
        };
        if is_spin_box(node.kind) {
            self.input
                .edit_spin_from(node, action, source, Instant::now());
            self.update_editor();
            return;
        }
        if combo_editable(node) {
            self.input.dismiss_choice();
        }
        // UIKit sends the full draft and selection together. Reveal the caret after
        // commit_ios_text restores that selection, not at the end of the replacement.
        let follow_caret = !(cfg!(target_os = "ios")
            && source == EditSource::Ime
            && is_multiline_text_input(node.kind)
            && matches!(action, EditAction::ReplaceAll(_)));
        let changed = if let Some(fragment) = fragment {
            self.input.insert_formatted_text(
                &mut self.component,
                self.frame.scene(),
                fragment,
                Instant::now(),
            )
        } else {
            self.input.edit_text(
                &mut self.component,
                self.frame.scene(),
                action,
                source,
                Instant::now(),
            )
        };
        if changed {
            self.refresh_after_update_with_caret(true, follow_caret);
            if let Some(inspector) = self.component.window_inspector(&self.base_scene)
                && self.input.focused.as_ref() == Some(&target)
            {
                inspector.record_fill(self.frame.scene(), &target.path);
            }
        } else {
            self.refresh_editor(follow_caret);
        }
    }
}
