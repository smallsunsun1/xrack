use super::*;

impl Interaction {
    #[doc(hidden)]
    pub fn set_floating_keyboard(&mut self, bounds: Option<Rect>) {
        self.floating_keyboard = bounds;
    }

    #[doc(hidden)]
    pub fn floating_keyboard(&self) -> Option<Rect> {
        self.floating_keyboard
    }

    /// Update the temporary reveal offset without writing any scroll bindings.
    #[doc(hidden)]
    pub fn avoid_floating_keyboard(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        keyboard: Option<Rect>,
        multiline_caret: Option<Rect>,
    ) -> bool {
        let next = keyboard.and_then(|keyboard| {
            let target = self.focused_editor_in(scene, layout)?;
            let item = layout.at_path(&target.path)?;
            let node = target.node_in(scene)?;
            let multiline = is_multiline_text_input(node.kind);
            let target_rect = if multiline {
                if node.text_read_only() {
                    return None;
                }
                multiline_caret?
            } else {
                focus_hitbox(node, item)?
            };
            crate::viewport::plan_keyboard_avoidance(
                scene,
                layout,
                &target.path,
                item.window_bounds(target_rect),
                keyboard,
                self.keyboard_avoidance(),
                multiline,
            )
        });
        if match (&self.keyboard_avoidance, &next) {
            (Some((path, shift)), Some((next_path, next_shift))) => {
                path == next_path && (shift - next_shift).abs() < 0.01
            }
            (None, None) => true,
            _ => false,
        } {
            return false;
        }
        self.keyboard_avoidance = next;
        true
    }

    pub(super) fn focused_editor_in(&self, scene: &Node, layout: &LayoutNode) -> Option<&Target> {
        let target = self.focused.as_ref()?;
        let node = target.node_in(scene)?;
        (self.allows_popup(layout, &target.path)
            && (self.is_text_editor(node, target) || spin_editable(node)))
        .then_some(target)
    }

    pub(super) fn native_editor_retains_focus(
        &self,
        target: &Target,
        native_editor: Option<&Target>,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        native_editor == Some(target)
            && self.focused_editor_in(scene, layout) == Some(target)
            && target
                .node_in(scene)
                .is_some_and(|node| !node.text_read_only())
            && layout
                .at_path(&target.path)
                .is_some_and(|item| item.visible && item.enabled)
    }

    pub(super) fn reveal_focus_target(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> bool {
        if target.text_link.is_some() {
            return false;
        }
        let Some(rect) = scene
            .at_path(&target.path)
            .zip(layout.at_path(&target.path))
            .and_then(|(node, item)| focus_hitbox(node, item))
        else {
            return false;
        };
        self.reveal_focus_in_viewports(scene, layout, &target.path, rect)
    }

    pub fn apply_focus_requests(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        requests: impl IntoIterator<Item = xrack_runtime::FocusRequest>,
    ) {
        for request in requests {
            if let Some(command) = self.apply_focus_request(scene, layout, request) {
                self.apply_text_selection(scene, command);
            }
        }
    }

    /// Apply a focus command or resolve a text command against the current editor.
    pub fn apply_focus_request(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        request: xrack_runtime::FocusRequest,
    ) -> Option<TextCommand> {
        self.apply_focus_request_with_scroll(scene, layout, request)
            .0
    }

    #[doc(hidden)]
    pub fn apply_focus_request_with_scroll(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        request: xrack_runtime::FocusRequest,
    ) -> (Option<TextCommand>, bool) {
        let mut scrolled = false;
        let command = (|| {
            let modal = self.active_dialog(layout).unwrap_or_default();
            let reveal = matches!(request.action, xrack_runtime::FocusAction::Focus);
            let target =
                crate::focus_scope::handle_target(scene, layout, modal, &request.target, reveal)?;
            match request.action {
                xrack_runtime::FocusAction::Focus => {
                    scrolled = self.focus_target_with_reason(
                        scene,
                        layout,
                        target,
                        xrack_runtime::FocusReason::Programmatic,
                    );
                }
                xrack_runtime::FocusAction::Clear => {
                    let scope = scene.at_path(&target.path).is_some_and(|node| {
                        matches!(
                            node.kind,
                            ItemKind::FocusScope | ItemKind::Loader | ItemKind::RadioGroup
                        )
                    });
                    if self.focused.as_ref().is_some_and(|focused| {
                        *focused == target || scope && focused.path.starts_with(&target.path)
                    }) {
                        self.remember_focus_scope(scene, layout);
                        self.set_focus_with_reason(None, xrack_runtime::FocusReason::Programmatic);
                    }
                }
                xrack_runtime::FocusAction::OpenChoice => {
                    if scene
                        .at_path(&target.path)
                        .is_some_and(|node| matches!(item_paint(node), ItemPaint::Combo))
                        && !self.choice_is_open_for(&target.path)
                        && self.open_choice(scene, layout, target)
                    {
                        self.dismiss_menu();
                    }
                }
                xrack_runtime::FocusAction::CloseChoice => {
                    if self.choice_is_open_for(&target.path) {
                        self.dismiss_choice();
                    } else if let Some(handle) = target.node_in(scene).and_then(Node::combo_surface)
                    {
                        handle.set_content_open(false);
                    }
                }
                xrack_runtime::FocusAction::Text(command) => {
                    let node = scene.interactive_at_path(&target.path)?;
                    let focused = self.focused.as_ref().is_some_and(|current| {
                        current == &target
                            || node.selectable_styled_text()
                                && current.path == target.path
                                && current.row_key == target.row_key
                    });
                    if !focused
                        || !self.is_text_editor(node, &target)
                        || self.editor.as_ref().is_some_and(TextEdit::is_composing)
                    {
                        return None;
                    }
                    self.sync_editor(scene);
                    return Some(command);
                }
                xrack_runtime::FocusAction::EditTableCell { row, column } => {
                    let row = usize::try_from(row).ok()?;
                    let column = usize::try_from(column).ok()?;
                    let cell = table_cell_target(scene, layout, &target.path, row, column)?;
                    self.begin_cell_edit(
                        scene,
                        layout,
                        cell,
                        xrack_runtime::FocusReason::Programmatic,
                    );
                }
                xrack_runtime::FocusAction::CancelTableEdit => {
                    if self.table_edit.as_ref().is_some_and(|edit| {
                        table_cell_row(scene, &edit.target.path)
                            .is_some_and(|(table, _)| table == target.path)
                    }) {
                        self.cancel_table_edit();
                    }
                }
            }
            None
        })();
        (command, scrolled)
    }

    pub fn apply_text_selection(&mut self, scene: &Node, command: TextCommand) {
        let Some(target) = &self.focused else {
            return;
        };
        let Some(node) = scene.interactive_at_path(&target.path) else {
            return;
        };
        let value = self.editor_value(node);
        let Some(mut editor) = self.editor.clone() else {
            return;
        };
        let (anchor, focus) = match command {
            TextCommand::SelectAll => (
                0,
                TextPosition {
                    offset: value.len(),
                    trailing: false,
                },
            ),
            TextCommand::SelectWord => {
                let word = TextEdit::word_at(&value, editor.position(&value), node.is_password());
                (
                    word.start,
                    TextPosition {
                        offset: word.end,
                        trailing: true,
                    },
                )
            }
            TextCommand::ClearSelection => {
                let caret = editor.position(&value);
                (caret.offset, caret)
            }
            TextCommand::SetSelection { anchor, focus } => {
                let offset = |byte: i64| {
                    usize::try_from(byte.max(0))
                        .unwrap_or(usize::MAX)
                        .min(value.len())
                };
                (
                    offset(anchor),
                    TextPosition {
                        offset: offset(focus),
                        trailing: false,
                    },
                )
            }
            _ => return,
        };
        editor.set_selection(&value, anchor, focus);
        self.editor = Some(editor);
        self.break_text_edit_group();
        self.painted_combo_completion = None;
    }

    pub fn accessibility_focus(&mut self, target: Target) {
        if target.focusable {
            self.tooltip.focus_source();
            self.set_focus_with_reason(Some(target), xrack_runtime::FocusReason::Accessibility);
        }
    }
}
