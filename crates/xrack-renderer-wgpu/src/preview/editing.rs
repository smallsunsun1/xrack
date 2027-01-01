//! Route control actions, native text input, composition, and table editing.

use super::*;

impl PreviewScene {
    pub(super) fn apply_control(&mut self, scene: &Node, input: ControlInput) -> bool {
        let search = scene
            .at_path(&input.path)
            .is_some_and(|node| node.kind == ItemKind::SearchField);
        match input.action {
            ControlAction::TextCommand(command) => {
                if self.input.focused.as_ref().is_some_and(|target| {
                    target.path == input.path && target.row_key == scene.row_key_at(&target.path)
                }) {
                    self.text_command(scene, command);
                    return true;
                }
                false
            }
            ControlAction::Select(index) if search => self.input.select_search_suggestion(
                &mut self.component,
                scene,
                index,
                Instant::now(),
            ),
            ControlAction::ClearSearch if search => self.input.edit_text(
                &mut self.component,
                scene,
                EditAction::ReplaceAll(""),
                EditSource::Atomic,
                Instant::now(),
            ),
            action => {
                let changed = self.component.control_at(scene, &input.path, action);
                if changed
                    && matches!(action, ControlAction::Spin(_))
                    && self
                        .input
                        .focused
                        .as_ref()
                        .is_some_and(|target| target.path == input.path)
                {
                    self.input.discard_spin_draft();
                }
                changed
            }
        }
    }

    pub fn edit(&mut self, action: EditAction<'_>) {
        self.edit_from(action, EditSource::Keyboard);
    }

    pub fn begin_text_composition(&mut self, renderer: &mut Renderer, id: u64) -> bool {
        self.refresh_native_editor(renderer);
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let started = self.input.begin_text_composition(scene, id);
        if started {
            self.clipboard_edit = None;
        }
        started
    }

    pub fn update_text_composition(&mut self, id: u64, text: String) -> bool {
        let updated = self
            .frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| self.input.update_text_composition(scene, id, text));
        self.reveal_editor_caret |= updated;
        updated
    }

    pub fn finish_text_composition(&mut self, id: u64, text: &str) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let (ended, insert) = self.input.resolve_text_composition(scene, id, text);
        if insert && !self.list_typeahead_text(text) {
            self.edit_from(EditAction::Insert(text), EditSource::Ime);
        }
        ended
    }

    pub(super) fn list_typeahead_text(&mut self, value: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(ControlInput { path, action }) =
            self.input
                .list_typeahead(scene, layout, value, Instant::now())
        else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.component.control_at(scene, &path, action);
        true
    }

    pub(super) fn cancel_composition_session(&mut self, id: Option<u64>) -> bool {
        if let Some(frame) = &self.frame {
            self.input.cancel_text_composition_in(frame.scene(), id)
        } else {
            self.input.cancel_text_composition(id)
        }
    }

    pub fn cancel_text_composition(&mut self, id: u64) -> bool {
        let cancelled = self.cancel_composition_session(Some(id));
        self.reveal_editor_caret |= cancelled;
        cancelled
    }

    pub fn ime_area(&self) -> Option<Rect> {
        if !self.window_status.active || self.input.menu_open() {
            return None;
        }
        self.ime_area
    }

    pub(crate) fn native_editor(&self) -> Option<(&xrack_layout::Target, EmbeddedEditor)> {
        if !self.window_status.active || self.input.menu_open() {
            return None;
        }
        let frame = self.frame.as_ref()?;
        if let Some(target) = self.input.list_typeahead_focus(frame.scene()) {
            return Some((
                target,
                EmbeddedEditor {
                    session: 0,
                    text: String::new(),
                    selection: [0, 0],
                    keyboard: EmbeddedKeyboard::Search,
                    multiline: false,
                    return_key: ReturnKey::Auto,
                    field_navigation: None,
                    purpose: InputPurpose::Auto,
                    assistance: xrack_runtime::KeyboardAssistance::DISABLED,
                },
            ));
        }
        let target = self.input.focused.as_ref()?;
        let node = target.node_in(frame.scene())?;
        if let Some(client) = node.text_client() {
            if client.read_only {
                return None;
            }
            let selection =
                [client.anchor, client.focus].map(|i| client.text[..i].encode_utf16().count());
            return Some((
                target,
                EmbeddedEditor {
                    session: 0,
                    text: client.text.to_string(),
                    selection,
                    keyboard: EmbeddedKeyboard::for_node(node),
                    multiline: client.multiline,
                    return_key: ReturnKey::Auto,
                    field_navigation: None,
                    purpose: node.input_purpose(),
                    assistance: node.keyboard_assistance(),
                },
            ));
        }
        if node.text_read_only()
            || !(self.input.is_text_editor(node, target) || xrack_runtime::spin_editable(node))
        {
            return None;
        }
        let editor = self.input.editor.as_ref()?;
        let text = self.input.editor_value(node);
        let selection = [editor.anchor(&text), editor.caret(&text)]
            .map(|byte| text[..byte].encode_utf16().count());
        let keyboard = EmbeddedKeyboard::for_node(node);
        let (return_key, field_navigation) =
            self.input
                .editor_actions(frame.scene(), frame.layout(), node);
        Some((
            target,
            EmbeddedEditor {
                session: 0,
                text: text.into_owned(),
                selection,
                keyboard,
                multiline: xrack_runtime::is_multiline_text_input(node.kind),
                return_key,
                field_navigation,
                purpose: node.input_purpose(),
                assistance: node.keyboard_assistance(),
            },
        ))
    }

    pub(crate) fn refresh_native_editor(&mut self, renderer: &mut Renderer) {
        if self.component.scene_dirty()
            || !self.focus.is_empty()
            || !self.scroll.is_empty()
            || !self
                .input_scene
                .ptr_eq(&Rc::downgrade(&self.component.render_shared()))
        {
            self.refresh_input_frame(renderer);
        }
        self.flush_pointer_carets(renderer, Instant::now());
        if let Some(frame) = &self.frame {
            self.input.sync_editor(frame.scene());
        }
    }

    pub(crate) fn autofill_text(&mut self, target: &Target, value: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _focus = self.focus.enter();
        let _scroll = self.scroll.enter();
        self.reveal_editor_caret |= self.input.focused.as_ref() == Some(target);
        self.input
            .autofill_text(&mut self.component, scene, layout, target, value)
    }

    pub(crate) fn native_editor_action(
        &mut self,
        renderer: &mut Renderer,
        action: EmbeddedEditorAction,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _focus = self.focus.enter();
        let _scroll = self.scroll.enter();
        let navigation = match action {
            EmbeddedEditorAction::Submit => None,
            EmbeddedEditorAction::PreviousField => Some(true),
            EmbeddedEditorAction::NextField => Some(false),
        };
        if self.table_editing() {
            return navigation.is_none()
                && matches!(
                    self.input.finish_table_edit(&mut self.component, scene),
                    TableEditCommit::Changed | TableEditCommit::Unchanged
                );
        }
        let Some((submission, control)) =
            self.input
                .submit_editor(&mut self.component, scene, layout, navigation)
        else {
            return false;
        };
        if let Some(control) = control
            && !self
                .component
                .control_at(scene, &control.path, control.action)
        {
            return false;
        }
        self.refresh_native_editor(renderer);
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            self.reveal_editor_caret = true;
            if self
                .input
                .finish_editor_submission(scene, layout, submission)
            {
                self.refresh_input_frame(renderer);
            } else {
                self.input.sync_editor(scene);
            }
        }
        true
    }

    pub(crate) fn apply_native_edit(
        &mut self,
        renderer: &mut Renderer,
        edit: EmbeddedTextEdit<'_>,
    ) -> bool {
        let Some([anchor, focus]) = embedded_text_offsets(edit.text, edit.selection) else {
            return false;
        };
        if let Some(frame) = self.frame.as_ref()
            && let Some(node) = self.input.focused_text_client(frame.scene())
        {
            use xrack_runtime::TextClientEvent;
            let Some(client) = node.text_client() else {
                return false;
            };
            if client.text.as_ref() != edit.expected {
                return false;
            }
            if let Some(marked) = edit.marked {
                let Some([start, end]) = embedded_text_offsets(edit.text, marked) else {
                    return false;
                };
                let Some(text) = edit.text.get(start..end) else {
                    return false;
                };
                return node.send_text_event(TextClientEvent::Preedit {
                    text,
                    cursor: Some((
                        anchor.clamp(start, end) - start,
                        focus.clamp(start, end) - start,
                    )),
                });
            }
            if edit.expected != edit.text
                && !node.send_text_event(TextClientEvent::Replace {
                    start: 0,
                    end: client.text.len(),
                    text: edit.text,
                })
            {
                return false;
            }
            return node.send_text_event(TextClientEvent::Select { anchor, focus });
        }
        if self
            .frame
            .as_ref()
            .is_some_and(|frame| self.input.list_typeahead_focus(frame.scene()).is_some())
        {
            if edit.marked.is_none() && !edit.text.is_empty() {
                self.list_typeahead_text(edit.text);
            }
            return true;
        }
        if let Some(marked) = edit.marked {
            let Some([start, end]) = embedded_text_offsets(edit.text, marked) else {
                return false;
            };
            let Some(editor) = self.input.editor.as_mut().filter(|_| start <= end) else {
                return false;
            };
            let cursor = |position: usize| position.clamp(start, end) - start;
            editor.set_native_preedit(
                edit.expected,
                edit.text,
                start..end,
                cursor(anchor.min(focus))..cursor(anchor.max(focus)),
            );
            self.clipboard_edit = None;
            self.reveal_editor_caret = true;
            return true;
        }
        let target = self.input.focused.clone();
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
        }
        let text_changed = edit.text != edit.expected;
        if text_changed {
            self.edit_from(EditAction::ReplaceAll(edit.text), EditSource::Ime);
            self.refresh_native_editor(renderer);
        }
        if self.input.focused != target {
            // A text-written callback can legitimately move focus to a different editor.
            return text_changed;
        }
        let Some((_, editor)) = self.native_editor() else {
            return false;
        };
        if editor.text != edit.text {
            // Validators, input masks, and edited callbacks can normalize the buffer.
            return text_changed && editor.text != edit.expected;
        }
        if editor.selection != edit.selection {
            if let Some(editor) = &mut self.input.editor {
                editor.set_selection(
                    edit.text,
                    anchor,
                    TextPosition {
                        offset: focus,
                        trailing: false,
                    },
                );
            }
            if !text_changed {
                self.input.break_text_edit_group();
            }
        }
        self.clipboard_edit = None;
        self.reveal_editor_caret = true;
        true
    }

    /// Return `None` when a control leaves the current composition active.
    pub(crate) fn preedit_commit_for_pointer(&self, point: Point) -> Option<bool> {
        let frame = self.frame.as_ref()?;
        let target = self.input.target_at(frame.scene(), frame.layout(), point);
        if target.as_ref() == self.input.focused.as_ref() {
            return Some(false);
        }
        if target
            .as_ref()
            .and_then(|target| target.node_in(frame.scene()))
            .is_some_and(|node| !node.boolean("focus-on-click", true))
        {
            return None;
        }
        Some(true)
    }

    pub(crate) fn commit_native_preedit(
        &mut self,
        renderer: &mut Renderer,
        session: u64,
        expected: &str,
    ) -> bool {
        let Some(editor) = self
            .input
            .editor
            .as_ref()
            .filter(|edit| !edit.preedit.is_empty())
        else {
            return false;
        };
        // Commit the displayed buffer through the same validators and callbacks as an IME commit.
        let selection = editor.selection(expected);
        let caret = selection.start + editor.preedit_cursor.unwrap_or(editor.preedit.len());
        let mut text = expected.to_owned();
        text.replace_range(selection, &editor.preedit);
        let caret = text[..caret].encode_utf16().count();
        self.apply_native_edit(
            renderer,
            EmbeddedTextEdit {
                session,
                expected,
                text: &text,
                selection: [caret; 2],
                marked: None,
            },
        )
    }

    pub(crate) fn clear_native_preedit(&mut self) {
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
            self.reveal_editor_caret = true;
        }
    }

    pub(super) fn edit_from(&mut self, action: EditAction<'_>, source: EditSource) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            if let EditAction::Insert(text) = action
                && self
                    .input
                    .send_text_event(scene, xrack_runtime::TextClientEvent::Commit(text))
            {
                return;
            }
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            if source == EditSource::Keyboard {
                let navigation = match action {
                    EditAction::Left(extend) => Some((NavigationKey::Left, extend)),
                    EditAction::Right(extend) => Some((NavigationKey::Right, extend)),
                    EditAction::Home(extend) => Some((NavigationKey::Home, extend)),
                    EditAction::End(extend) => Some((NavigationKey::End, extend)),
                    _ => None,
                };
                if let Some((key, extend)) = navigation
                    && self.input.focused_tree_or_split(scene, layout)
                {
                    self.navigate(key, extend);
                    return;
                }
                if matches!(action, EditAction::Insert(" " | "\n"))
                    && let Some(ControlInput { path, action }) =
                        self.input.tree_toggle(scene, layout)
                {
                    self.component.control_at(scene, &path, action);
                    return;
                }
            }
            let enter =
                source == EditSource::Keyboard && matches!(action, EditAction::Insert("\n"));
            if enter {
                if self.table_editing() {
                    self.input.finish_table_edit(&mut self.component, scene);
                    return;
                }
                if self.input.begin_table_edit(scene, layout) {
                    return;
                }
                if let Some(target) = &self.input.focused
                    && let Some(node) = scene.interactive_at_path(&target.path)
                {
                    let action = if xrack_runtime::combo_editable(node) {
                        Some(xrack_runtime::ControlAction::AcceptComboText)
                    } else if node.kind == ItemKind::SearchField {
                        Some(xrack_runtime::ControlAction::SubmitSearch)
                    } else {
                        None
                    };
                    if let Some(action) = action {
                        self.component.control_at(scene, &target.path, action);
                        return;
                    }
                    if xrack_runtime::is_text_input(node.kind)
                        && !xrack_runtime::is_multiline_text_input(node.kind)
                    {
                        if node.accepts_text_submission()
                            && !self.component.dispatch_at(scene, &target.path, "accepted")
                            && let Some(ControlInput { path, action }) =
                                self.input.dialog_accept(scene, layout)
                        {
                            self.component.control_at(scene, &path, action);
                        }
                        return;
                    }
                }
            } else if source == EditSource::Keyboard && matches!(action, EditAction::Insert(_)) {
                self.input.begin_table_typing(scene, layout);
            }
            let spin = self
                .input
                .focused
                .as_ref()
                .and_then(|target| scene.interactive_at_path(&target.path))
                .filter(|node| xrack_runtime::is_spin_box(node.kind));
            self.reveal_editor_caret |= self.input.editor.is_some();
            if let Some(node) = spin {
                if enter {
                    if let Some(ControlInput { path, action }) = self.input.commit_spin_draft() {
                        self.component.control_at(scene, &path, action);
                    }
                } else {
                    self.input
                        .edit_spin_from(node, action, source, Instant::now());
                }
            } else {
                self.input
                    .edit_text(&mut self.component, scene, action, source, Instant::now());
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(target) = self.input.table_paste_target(scene, layout)
        {
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            if let Some(apply) = target.prepare(&*self.component, scene) {
                apply(text);
            }
            return;
        }
        self.edit_from(EditAction::Insert(text), EditSource::Paste);
    }

    pub fn replay_edit(&mut self, redo: bool) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some(path) = self.input.table_edit_history_target(scene, layout) {
            self.component.replay_table_edit_at(scene, path, redo);
        } else {
            self.input
                .replay_text_edit(&mut self.component, scene, redo);
        }
    }

    fn table_editing(&self) -> bool {
        self.input
            .focused
            .as_ref()
            .is_some_and(|target| self.input.table_cell_editing(&target.path))
    }

    /// A complete key stroke from the editing protocol.
    pub fn navigate(&mut self, key: NavigationKey, extend: bool) {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let modifiers = xrack_runtime::KeyModifiers {
            shift: extend,
            ..Default::default()
        };
        if self.navigation_control_key(key, modifiers, true) {
            self.navigation_control_key(key, modifiers, false);
        }
    }

    pub fn table_tab_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| self.input.tab_edit_origin(scene).is_some())
    }

    pub fn table_tab(&mut self, backward: bool) {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let Some(origin) = self.input.tab_edit_origin(scene) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if matches!(
            self.input.finish_table_edit(&mut self.component, scene),
            TableEditCommit::Changed | TableEditCommit::Unchanged
        ) {
            self.table_tab = Some((origin, backward));
        }
    }

    pub fn delay_keyboard_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| {
                self.input
                    .focused
                    .as_ref()
                    .and_then(|target| scene.interactive_at_path(&target.path))
                    .is_some_and(|node| node.kind == ItemKind::DelayButton)
            })
    }
}
