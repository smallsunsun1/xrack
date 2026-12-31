use super::rich_edit::{EditRequest, deliver_edit};
use super::*;
use xrack_runtime::StyledText;

impl Interaction {
    pub fn sync_editor(&mut self, scene: &Node) {
        // Keep keyboard focus on the same control but retire the old text
        // session. Mobile keyboard adapters hold their own copies of Target.
        if let Some(target) = &mut self.focused
            && let Some(node) = target.node_in(scene)
            && target.document_revision != node.text_document_revision()
        {
            target.document_revision = node.text_document_revision();
            self.editor = None;
            self.editor_press = None;
            self.last_editor_click = None;
            self.text_selection_scroll = None;
            self.touch_selection_handles = None;
            self.touch_drag_selecting = None;
            self.text_offsets.remove(&target.path);
            self.history.break_group();
        }
        let target_node = self
            .focused
            .as_ref()
            .and_then(|target| Some((target, target.node_in(scene)?)));
        if let Some((target, node)) = target_node
            .filter(|(target, node)| self.is_text_editor(node, target) || spin_editable(node))
        {
            let persistent = node.boolean("persistent-selection", false)
                && (is_text_input(node.kind)
                    || combo_editable(node)
                    || node.selectable_styled_text());
            if persistent {
                if let Some(source) = &mut self.persistent_editor {
                    if !source.matches(node) {
                        self.editor = None;
                        if let Some(handle) = source.handle() {
                            handle.clear_text_state();
                        }
                        *source = PersistentEditor::new(target, node);
                    } else {
                        source.target.path.clone_from(&target.path);
                    }
                } else {
                    // Retire a saved selection for this control even if
                    // its document changed. A subsequent reconciliation of
                    // that stale entry must not clear the freshly published
                    // selection on the same focus handle.
                    if let Some(index) = self
                        .retained_selections
                        .iter()
                        .position(|s| s.source.same_target(target))
                    {
                        let saved = self.retained_selections.remove(index);
                        if saved.source.matches(node) {
                            if self.editor.is_none() {
                                self.editor = Some(saved.editor);
                            }
                        } else if let Some(handle) = saved.source.handle() {
                            handle.clear_text_state();
                        }
                    }
                    self.persistent_editor = Some(PersistentEditor::new(target, node));
                }
            } else {
                self.persistent_editor = None;
            }
            if self.editor.is_none() {
                self.editor = Some(TextEdit::at_end(&self.editor_value(node)));
            }
            if let Some(editor) = &mut self.editor
                && editor
                    .password_echo
                    .as_ref()
                    .is_some_and(|echo| !echo.matches(node, text_input_value(node)))
            {
                editor.password_echo = None;
            }
            if (is_text_input(node.kind) || combo_editable(node))
                && let Some(target) = &self.focused
                && let Some(history) = self.history.get_mut(&EditorKey::new(scene, target))
                && history.observe_content(text_input_value(node), node.editable_styled_text())
                && let Some(editor) = &mut self.editor
            {
                editor.typing_style = None;
            }
        } else {
            self.persistent_editor = None;
            self.editor = None;
            self.spin_draft = None;
        }
        self.reconcile_text_composition(scene);
    }

    pub(super) fn retain_editor_selection(&mut self) {
        let old = self.editor.take();
        let Some(source) = self.persistent_editor.take() else {
            return;
        };
        let Some(editor) = old else { return };
        let state = editor.selection_state(&source.text);
        // A rich toolbar may take keyboard or accessibility focus between
        // commands, including at a collapsed caret after a paste.
        if state.collapsed() && source.document.is_none() {
            return;
        }
        let mut saved = TextEdit::default();
        saved.restore_selection(&source.text, state);
        saved.set_horizontal_drag_scroll(editor.horizontal_drag_scroll());
        if let Some(handle) = source.handle() {
            let range = saved.selection(&source.text);
            let text = if source.password {
                ""
            } else {
                &source.text[range.clone()]
            };
            handle.publish_text_selection(saved.caret(&source.text), range, text);
            if source.document.is_none() {
                handle.publish_text_commands(Default::default());
            }
        }
        self.retained_selections.push(RetainedSelection {
            source,
            editor: saved,
        });
    }

    #[doc(hidden)]
    pub fn set_editor_window_active(&mut self, active: bool) {
        self.editor_window_inactive = !active;
        if !active {
            self.set_touch_selection_handles(false);
        }
        if !active && let Some(editor) = &mut self.editor {
            editor.password_echo = None;
        }
    }

    #[doc(hidden)]
    pub fn password_echo_deadline(&self) -> Option<Instant> {
        Some(self.editor.as_ref()?.password_echo.as_ref()?.deadline)
    }

    #[doc(hidden)]
    pub fn expire_password_echo(&mut self, now: Instant) -> bool {
        if let Some(editor) = &mut self.editor
            && editor
                .password_echo
                .as_ref()
                .is_some_and(|echo| now >= echo.deadline)
        {
            editor.password_echo = None;
            return true;
        }
        false
    }

    #[doc(hidden)]
    pub fn editor_active(&self, path: &[usize]) -> bool {
        !self.editor_window_inactive && self.is_focused(path)
    }

    #[doc(hidden)]
    pub fn displayed_editor(&self, node: &Node, path: &[usize]) -> Option<&TextEdit> {
        if self.is_focused(path) {
            return self.editor.as_ref().filter(|_| {
                !self.editor_window_inactive
                    || self
                        .persistent_editor
                        .as_ref()
                        .is_some_and(|source| source.matches(node))
            });
        }
        self.retained_selections.iter().find_map(|selection| {
            (selection.source.target.path == path && selection.source.matches(node))
                .then_some(&selection.editor)
        })
    }

    pub(crate) fn retained_editor_for<'a>(
        &'a self,
        scene: &'a Node,
        target: &Target,
        handle: &FocusHandle,
    ) -> Option<(&'a TextEdit, &'a Node)> {
        for selection in &self.retained_selections {
            let source = &selection.source;
            if source.handle().as_ref() == Some(handle)
                && source.target.row_key == target.row_key
                && let Some(node) = source
                    .target
                    .node_in(scene)
                    .filter(|node| source.matches(node))
            {
                return Some((&selection.editor, node));
            }
        }
        let source = self.persistent_editor.as_ref()?;
        if !self.editor_window_inactive
            || !source.same_target(target)
            || source.handle().as_ref() != Some(handle)
        {
            return None;
        }
        let node = source
            .target
            .node_in(scene)
            .filter(|node| source.matches(node))?;
        Some((self.editor.as_ref()?, node))
    }

    pub fn break_text_edit_group(&mut self) {
        self.history.break_group();
        if let Some(draft) = &mut self.spin_draft {
            draft.history.break_group();
        }
        if let Some(edit) = &mut self.table_edit {
            edit.history.break_group();
        }
    }

    pub fn edit_text(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        action: EditAction<'_>,
        source: EditSource,
        now: Instant,
    ) -> bool {
        if source == EditSource::Keyboard
            && let Some(changed) = self.rich_block_key(component, scene, action, now)
        {
            return changed;
        }
        // LF separates outer anchors. A paragraph typed or pasted into
        // a cell stays inside that anchor, also with a native IME.
        let local;
        let action = if let EditAction::Insert(value) = action
            && value.contains(['\r', '\n'])
            && let Some(target) = self.focused.as_ref()
            && let Some(node) = target.node_in(scene)
            && let Some(doc) = crate::editor_styles(node, text_input_value(node))
            && let Some(editor) = self.editor.as_ref()
            && let selected = editor.selection(doc.text())
            && doc
                .table_cell_at(selected.start)
                .is_some_and(|p| selected.end <= p.end)
        {
            local = value
                .replace("\r\n", "\n")
                .replace(['\n', '\r'], "\u{2029}");
            EditAction::Insert(&local)
        } else {
            action
        };
        self.apply_text_edit(scene, action, source, now, |target, text, document| {
            deliver_edit(component, scene, target, text, document)
        })
    }

    /// Apply a fill to its original field without moving the user's focus.
    #[doc(hidden)]
    pub fn autofill_text(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        value: &str,
    ) -> bool {
        let focused = self.focused.as_ref() == Some(target);
        if !self.allows_popup(layout, &target.path)
            || !valid(target, scene, layout)
            || focused && self.editor.as_ref().is_some_and(TextEdit::is_composing)
        {
            return false;
        }
        self.apply_text_edit_at(
            scene,
            target,
            EditRequest::plain(
                EditAction::ReplaceAll(value),
                EditSource::Atomic,
                Instant::now(),
            ),
            |target, text, document| deliver_edit(component, scene, target, text, document),
        )
    }

    fn apply_text_edit(
        &mut self,
        scene: &Node,
        action: EditAction<'_>,
        source: EditSource,
        now: Instant,
        commit: impl FnOnce(&Target, String, Option<&StyledText>) -> bool,
    ) -> bool {
        let Some(target) = self.focused.clone() else {
            return false;
        };
        self.apply_text_edit_at(
            scene,
            &target,
            EditRequest::plain(action, source, now),
            commit,
        )
    }

    #[doc(hidden)]
    pub fn apply_text_replacement(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        layout: &LayoutNode,
        focus: &xrack_runtime::FocusTarget,
        replacement: &xrack_runtime::TextReplacement,
        now: Instant,
    ) -> Option<Target> {
        let handle = focus.resolve()?;
        let modal = self.active_dialog(layout).unwrap_or_default();
        let target = crate::focus_scope::handle_target(scene, layout, modal, &handle, true)?;
        let focused = self.focused.as_ref() == Some(&target);
        if focused {
            if self.editor.as_ref().is_some_and(TextEdit::is_composing) {
                return None;
            }
            self.sync_editor(scene);
        }
        let action = EditAction::ReplaceRange {
            start: replacement.start,
            end: replacement.end,
            text: &replacement.text,
        };
        let changed = self.apply_text_edit_at(
            scene,
            &target,
            EditRequest::plain(action, EditSource::Atomic, now),
            |target, text, document| deliver_edit(component, scene, target, text, document),
        );
        if changed && !focused {
            handle.discard_editor_changes();
        }
        changed.then_some(target)
    }

    pub(super) fn apply_text_edit_at(
        &mut self,
        scene: &Node,
        target: &Target,
        request: EditRequest<'_>,
        commit: impl FnOnce(&Target, String, Option<&StyledText>) -> bool,
    ) -> bool {
        let (action, source, now) = (request.action, request.source, request.now);
        let Some(node) = scene.interactive_at_path(&target.path).filter(|node| {
            self.is_text_editor(node, target)
                && scene.row_key_at(&target.path) == target.row_key
                && target.document_revision == node.text_document_revision()
        }) else {
            return false;
        };
        if node.text_read_only() && action.changes_text() {
            return false;
        }

        let active = self.focused.as_ref() == Some(target);
        if active && action.changes_text() {
            self.set_touch_selection_handles(false);
        }
        let explicit = matches!(action, EditAction::ReplaceRange { .. });
        let mut inactive = (!active).then(|| {
            self.displayed_editor(node, &target.path)
                .cloned()
                .unwrap_or_else(|| TextEdit::at_end(text_input_value(node)))
        });
        let draft = self
            .table_edit
            .as_mut()
            .filter(|edit| &edit.target == target);
        let text = draft
            .as_ref()
            .map_or_else(|| text_input_value(node), |edit| &edit.draft);
        let editor = inactive
            .as_mut()
            .unwrap_or_else(|| self.editor.get_or_insert_with(|| TextEdit::at_end(text)));
        editor.password_echo = None;
        let previous = editor.clone();
        let before = editor.selection_state(text);
        let mask = node.text("input-mask").filter(|mask| !mask.is_empty());
        let overwrite = node.boolean("overwrite-mode", false)
            && matches!(source, EditSource::Keyboard | EditSource::Ime)
            && matches!(action, EditAction::Insert(_))
            && before.collapsed();
        let Some(mut edit) = editor.apply_mode(
            text,
            action,
            is_multiline_text_input(node.kind),
            overwrite && mask.is_none(),
        ) else {
            if explicit {
                *editor = previous;
            } else if active {
                self.break_text_edit_group();
            }
            return false;
        };
        if let Some(mask) = mask {
            let delete = match action {
                EditAction::Backspace | EditAction::BackspaceWord if before.collapsed() => {
                    Some(xrack_runtime::MaskDelete::Backward)
                }
                EditAction::Delete | EditAction::DeleteWord if before.collapsed() => {
                    Some(xrack_runtime::MaskDelete::Forward)
                }
                _ => None,
            };
            let range = edit.start..edit.start + edit.removed.len();
            let Some(formatted) = xrack_runtime::InputMask::parse(mask).and_then(|mask| {
                if overwrite {
                    mask.overwrite(text, range.start, &edit.inserted)
                } else {
                    mask.edit(text, range, &edit.inserted, delete)
                }
            }) else {
                *editor = previous;
                if !explicit {
                    editor.set_preedit(String::new(), None);
                }
                return false;
            };
            editor.place_caret(
                &formatted.text,
                TextPosition {
                    offset: formatted.caret,
                    trailing: !edit.inserted.is_empty(),
                },
                false,
            );
            edit = edit.replace_text(text, formatted.text);
        }
        if source == EditSource::Ime
            && matches!(action, EditAction::ReplaceAll(_))
            && let Some(doc) = crate::editor_styles(node, text)
        {
            edit.refine_native(doc, &previous, editor);
        }
        let document = node.editable_styled_text();
        let updated = match document {
            Some(value) => match request.updated_document(value, &edit, editor) {
                Some(value) => Some(value),
                None => {
                    *editor = previous;
                    return false;
                }
            },
            None => None,
        };
        if edit.text == text && document == updated.as_ref() {
            if explicit {
                *editor = previous;
            } else if active {
                self.break_text_edit_group();
            }
            return false;
        }
        if draft.is_none()
            && (!node.allows_text_edit(&edit.text)
                || !commit(target, edit.text.clone(), updated.as_ref()))
        {
            *editor = previous;
            if !explicit {
                editor.set_preedit(String::new(), None);
            }
            return false;
        }
        let group = Group::for_edit(source, action, &before, &edit);
        let after = editor.selection_state(&edit.text);
        if active
            && !self.editor_window_inactive
            && source == EditSource::Keyboard
            && let EditAction::Insert(typed) = action
        {
            editor.password_echo = crate::password::PasswordEcho::new(
                node,
                &edit.text,
                typed,
                editor.caret(&edit.text),
                now,
            );
        }
        let (next, record) = Record::new(edit, before, after);
        if active {
            self.painted_combo_completion = None;
            self.dismissed_combo_draft = None;
            if let Some(source) = &mut self.persistent_editor {
                source.text.clone_from(&next);
                source.document.clone_from(&updated);
            }
            if matches!(item_paint(node), ItemPaint::SearchEntry) {
                self.search_query = (!next.is_empty()).then(|| next.clone());
                Self::clear_choice(&mut self.choice);
            }
        }
        if let Some(draft) = draft {
            draft.history.observe(&draft.draft);
            draft.validation_hint = None;
            draft.draft = next.clone();
            draft.history.push(next, record, group, now);
        } else {
            let history = self.history.entry(EditorKey::new(scene, target));
            history.observe_content(text, document);
            history.push_content(next, record, group, now, updated.as_ref());
        }
        true
    }

    pub fn clear_search(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        path: &[usize],
        now: Instant,
    ) -> bool {
        if self
            .focused
            .as_ref()
            .is_none_or(|target| target.path != path)
            || scene
                .at_path(path)
                .is_none_or(|node| !matches!(item_paint(node), ItemPaint::SearchEntry))
        {
            return false;
        }
        self.apply_text_edit(
            scene,
            EditAction::ReplaceAll(""),
            EditSource::Atomic,
            now,
            |target, _, _| component.control_at(scene, &target.path, ControlAction::ClearSearch),
        )
    }

    pub fn select_search_suggestion(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        index: usize,
        now: Instant,
    ) -> bool {
        let Some(target) = self
            .focused
            .as_ref()
            .filter(|target| scene.row_key_at(&target.path) == target.row_key)
        else {
            return false;
        };
        let Some(node) = scene.interactive_at_path(&target.path) else {
            return false;
        };
        let Some(value) = search_suggestion(node, index) else {
            return false;
        };
        let action = ControlAction::Select(index);
        let changed = if value == text_input_value(node) {
            component.control_at(scene, &target.path, action)
        } else {
            self.apply_text_edit(
                scene,
                EditAction::ReplaceAll(value),
                EditSource::Atomic,
                now,
                |target, _, _| component.control_at(scene, &target.path, action),
            )
        };
        self.dismiss_choice();
        changed
    }

    pub fn replay_text_edit(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        redo: bool,
    ) -> bool {
        if self.editor.as_ref().is_some_and(TextEdit::is_composing) {
            return false;
        }
        let Some(target) = &self.focused else {
            return false;
        };
        let Some(node) = scene.interactive_at_path(&target.path).filter(|node| {
            (self.is_text_editor(node, target) || spin_editable(node))
                && !node.text_read_only()
                && scene.row_key_at(&target.path) == target.row_key
        }) else {
            return false;
        };
        if is_spin_box(node.kind) {
            let Some(draft) = self
                .spin_draft
                .as_mut()
                .filter(|draft| draft.mode.is_current(node))
            else {
                return false;
            };
            let Some((next, selection)) = draft.history.replay(redo) else {
                return false;
            };
            self.editor
                .get_or_insert_with(|| TextEdit::at_end(&draft.text))
                .restore_selection(&next, selection);
            draft.text = next.clone();
            draft.history.commit_replay(next, redo);
            return true;
        }
        if let Some(edit) = self
            .table_edit
            .as_mut()
            .filter(|edit| &edit.target == target)
        {
            let Some((next, selection)) = edit.history.replay(redo) else {
                return false;
            };
            self.editor
                .get_or_insert_with(|| TextEdit::at_end(&edit.draft))
                .restore_selection(&next, selection);
            edit.validation_hint = None;
            edit.draft = next.clone();
            edit.history.commit_replay(next, redo);
            return true;
        }
        let text = text_input_value(node);
        let Some(history) = self.history.get_mut(&EditorKey::new(scene, target)) else {
            return false;
        };
        let document = node.editable_styled_text();
        history.observe_content(text, document);
        let Some((next, selection)) = history.replay(redo) else {
            return false;
        };
        let restored = history.replay_document(&next, redo);
        if !node.allows_text_edit(&next)
            || document.is_some() != restored.is_some()
            || !deliver_edit(component, scene, target, next.clone(), restored.as_ref())
        {
            return false;
        }
        self.editor
            .get_or_insert_with(|| TextEdit::at_end(text))
            .restore_selection(&next, selection);
        if let Some(source) = &mut self.persistent_editor {
            source.text.clone_from(&next);
            source.document.clone_from(&restored);
        }
        if matches!(item_paint(node), ItemPaint::SearchEntry) {
            self.search_query = (!next.is_empty()).then(|| next.clone());
            Self::clear_choice(&mut self.choice);
        }
        history.commit_replay_content(next, redo, restored);
        self.painted_combo_completion = None;
        self.dismissed_combo_draft = None;
        true
    }
}
