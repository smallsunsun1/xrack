use super::*;

impl TableEdit {
    pub(super) fn current_cell<'a>(&self, scene: &'a Node) -> Option<&'a Node> {
        scene
            .table_cell_commit_target(&self.target.path, &self.original)
            .filter(|cell| {
                cell.cell_view().editor == self.editor_kind
                    && self.target.matches_node(cell)
                    && scene.row_key_at(&self.target.path) == self.target.row_key
            })
    }
}

impl Interaction {
    pub fn table_cell_edit_invalid(&self, node: &Node, path: &[usize]) -> bool {
        self.table_cell_validation_hint(node, path).is_some()
    }

    /// Return the expected format without disclosing any of the user's draft.
    pub fn table_cell_validation_hint(&self, node: &Node, path: &[usize]) -> Option<&'static str> {
        use xrack_runtime::TableCellEditor::*;
        let edit = self.table_edit.as_ref()?;
        let kind = node.cell_view().editor?;
        if edit.target.path != path
            || !edit.target.matches_node(node)
            || edit.editor_kind != Some(kind)
            || kind.accepts(&edit.draft)
        {
            return None;
        }
        Some(match kind {
            String => return None,
            Int => "Enter a whole number.",
            Float => "Enter a finite number.",
            Bool => "Enter true, false, 1 or 0.",
            Date => "Enter a valid date (YYYY-MM-DD).",
            Time => "Enter a valid time (HH:MM:SS).",
        })
    }

    /// Validation follows the visible cell, not a saved screen position. It
    /// does not take focus or consume Escape like a separate popup.
    pub fn table_validation_popup(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<crate::TooltipPopup<'_>> {
        let edit = self.table_edit.as_ref()?;
        let hint = edit.validation_hint.as_ref()?;
        if self.menu_open()
            || self.choice_open()
            || self.editor_window_inactive
            || self.text_composition_active()
            || self.focused.as_ref() != Some(&edit.target)
            || !self.allows_popup(layout, &edit.target.path)
            || edit.current_cell(scene).is_none()
        {
            return None;
        }
        crate::TooltipPopup::anchored(hint, layout.at_path(&edit.target.path)?)
    }

    pub fn is_text_editor(&self, node: &Node, target: &Target) -> bool {
        is_text_input(node.kind)
            || combo_editable(node)
            || node.selectable_styled_text()
            || editable_table_cell(node)
                && self
                    .table_edit
                    .as_ref()
                    .is_some_and(|edit| &edit.target == target)
    }

    pub fn table_cell_click(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Option<&Target>,
        now: Instant,
    ) -> bool {
        let previous = self.last_table_click.take();
        let Some(target) =
            target.filter(|target| scene.at_path(&target.path).is_some_and(editable_table_cell))
        else {
            return false;
        };
        let double_click = previous.is_some_and(|(prior, when)| {
            prior == *target && now.saturating_duration_since(when) <= Duration::from_millis(450)
        });
        let table = table_cell_row(scene, &target.path)
            .and_then(|(path, slot)| scene.at_path(path).map(|table| (table, slot)));
        let double_enabled =
            table.is_none_or(|(table, _)| table.boolean("edit-on-double-click", true));
        let start = double_enabled && double_click
            || table.is_some_and(|(table, slot)| {
                table.boolean("edit-on-click", false)
                    || table.boolean("edit-on-selected-click", false)
                        && table
                            .children
                            .get(slot)
                            .and_then(|row| row.row_key)
                            .is_some_and(|key| {
                                let column = target.path.last().copied().unwrap_or_default();
                                table.list_view().selection.as_ref().map_or_else(
                                    || current_list_slot(table) == Some(slot),
                                    |selection| selection.contains_cell(key, column),
                                )
                            })
            });
        if start {
            return self.begin_cell_edit(scene, layout, target.clone(), self.focus_reason);
        }
        if double_enabled {
            self.last_table_click = Some((target.clone(), now));
        }
        false
    }

    pub fn begin_table_edit(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        self.begin_focused_cell_edit(scene, layout, "edit-on-key", true)
    }

    /// Start editing the addressed accessible cell using its current row identity.
    pub fn begin_accessible_table_edit(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
    ) -> bool {
        self.table_edit.is_none()
            && self
                .accessibility_target(scene, layout, &target.path)
                .as_ref()
                == Some(&target)
            && self.begin_cell_edit(
                scene,
                layout,
                target,
                xrack_runtime::FocusReason::Accessibility,
            )
    }

    pub fn begin_table_typing(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        self.begin_focused_cell_edit(scene, layout, "edit-on-typing", false)
    }

    fn begin_focused_cell_edit(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        property: &str,
        default: bool,
    ) -> bool {
        let Some(target) = self.focused_edit_target(scene, layout) else {
            return false;
        };
        let enabled = table_cell_row(scene, &target.path)
            .and_then(|(path, _)| scene.at_path(path))
            .map_or(default, |table| table.boolean(property, default));
        enabled
            && self.begin_cell_edit(
                scene,
                layout,
                target,
                xrack_runtime::FocusReason::KeyboardNavigation,
            )
    }

    fn focused_edit_target(&self, scene: &Node, layout: &LayoutNode) -> Option<Target> {
        let focused = self.focused.as_ref()?;
        let node = scene.interactive_at_path(&focused.path)?;
        if matches!(node.kind, ItemKind::TableView | ItemKind::TreeView) {
            let slot = current_list_slot(node)?;
            let row = node.children.get(slot)?.children.first()?;
            let mut path = focused.path.clone();
            path.extend([slot, 0]);
            let cell = if crate::item::layout(node) == ItemLayout::Rows(RowLayout::Tree) {
                layout
                    .at_path(&path)
                    .and_then(|item| first_editable_tree_cell(row, item, &mut path))
            } else {
                let current_column = node
                    .list_view()
                    .selection
                    .as_ref()
                    .and_then(|view| view.current_column());
                let column_index = path.len();
                path.push(0);
                row.materialized_children().find_map(|(column, cell)| {
                    path[column_index] = column;
                    (current_column.is_none_or(|current| current == column)
                        && editable_table_cell(cell)
                        && layout
                            .at_path(&path)
                            .is_some_and(|item| eligible(cell, item)))
                    .then_some(cell)
                })
            };
            let cell = cell?;
            let row_key = scene.row_key_at(&path);
            return Some(Target::from_node(path, cell, focusable(cell), row_key));
        }
        Some(focused.clone())
    }

    pub(super) fn begin_cell_edit(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        reason: xrack_runtime::FocusReason,
    ) -> bool {
        if self
            .table_edit
            .as_ref()
            .is_some_and(|edit| edit.target == target)
        {
            return false;
        }
        let Some(cell) = scene.interactive_at_path(&target.path).filter(|cell| {
            target.row_key.is_some() && editable_table_cell(cell) && valid(&target, scene, layout)
        }) else {
            return false;
        };
        let original = cell.text("text").unwrap_or("").to_owned();
        self.set_focus_with_reason(Some(target.clone()), reason);
        let mut editor = TextEdit::at_end(&original);
        editor.apply(&original, EditAction::SelectAll);
        self.editor = Some(editor);
        self.table_edit = Some(TableEdit {
            target,
            editor_kind: cell.cell_view().editor,
            validation_hint: None,
            draft: original.clone(),
            original,
            history: TextHistory::default(),
        });
        true
    }

    pub fn cancel_table_edit(&mut self) -> bool {
        if self.table_edit.take().is_none() {
            return false;
        }
        self.editor = None;
        self.last_table_click = None;
        true
    }

    pub fn commit_table_edit(&mut self, component: &mut impl Component, scene: &Node) -> bool {
        self.finish_table_edit(component, scene) == TableEditCommit::Changed
    }

    pub fn finish_table_edit(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
    ) -> TableEditCommit {
        let Some(edit) = self.table_edit.as_ref() else {
            return TableEditCommit::Rejected;
        };
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.is_composing())
        {
            return TableEditCommit::Kept;
        }
        let Some(cell) = edit.current_cell(scene) else {
            self.cancel_table_edit();
            return TableEditCommit::Rejected;
        };
        let mut unchanged = edit.draft == edit.original;
        if !unchanged
            && let Some(editor) = cell.cell_view().editor
            && editor != xrack_runtime::TableCellEditor::String
        {
            let Some(draft) = editor.parse(&edit.draft) else {
                if edit.validation_hint.is_none()
                    && let Some(text) = self.table_cell_validation_hint(cell, &edit.target.path)
                    && let Some(edit) = &mut self.table_edit
                {
                    let mut hint = Node::new(ItemKind::Tooltip, None);
                    hint.set_property("text", text.to_owned().into());
                    edit.validation_hint = Some(hint);
                }
                return TableEditCommit::Kept;
            };
            unchanged = editor.parse(&edit.original) == Some(draft);
        }
        let Some(edit) = self.table_edit.take() else {
            return TableEditCommit::Rejected;
        };
        self.editor = None;
        self.last_table_click = None;
        if unchanged {
            TableEditCommit::Unchanged
        } else if component.commit_table_cell(scene, &edit.target.path, &edit.original, edit.draft)
        {
            TableEditCommit::Changed
        } else {
            TableEditCommit::Rejected
        }
    }

    pub fn tab_edit_origin(&self, scene: &Node) -> Option<TableEditTarget> {
        let edit = self.table_edit.as_ref()?;
        let (table, slot) = table_cell_row(scene, &edit.target.path)?;
        let view = scene.interactive_at_path(table)?;
        if !view.boolean("edit-on-tab", false) || self.focused.as_ref() != Some(&edit.target) {
            return None;
        }
        Some(TableEditTarget {
            table: table.to_vec(),
            viewport: view.viewport_handle()?,
            position: TableEditPosition {
                row: view.row_for_slot(slot)?,
                column: *edit.target.path.last()?,
                key: view.children.get(slot)?.row_key?,
            },
        })
    }

    pub fn next_table_edit_target(
        &self,
        component: &impl Component,
        scene: &Node,
        layout: &LayoutNode,
        origin: &TableEditTarget,
        backward: bool,
    ) -> Option<TableEditTarget> {
        let view = scene.interactive_at_path(&origin.table)?;
        if view.viewport_handle().as_ref() != Some(&origin.viewport)
            || !self.allows_popup(layout, &origin.table)
        {
            return None;
        }
        let geometry = layout.at_path(&origin.table)?.table.as_ref()?;
        let columns: Vec<_> = geometry
            .visual_columns()
            .filter(|column| geometry.columns[*column].width > 0.0)
            .collect();
        let position = component.next_table_edit_cell(
            scene,
            &origin.table,
            origin.position,
            &columns,
            backward,
        )?;
        Some(TableEditTarget {
            table: origin.table.clone(),
            viewport: origin.viewport.clone(),
            position,
        })
    }

    pub fn begin_table_edit_target(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &TableEditTarget,
    ) -> bool {
        let Some(view) = scene.interactive_at_path(&target.table) else {
            return false;
        };
        if view.viewport_handle().as_ref() != Some(&target.viewport)
            || !view.boolean("edit-on-tab", false)
            || !self.allows_popup(layout, &target.table)
        {
            return false;
        }
        let position = target.position;
        if view
            .slot_for_row(position.row)
            .and_then(|slot| view.children.get(slot))
            .and_then(|row| row.row_key)
            != Some(position.key)
        {
            return false;
        }
        let cell = table_cell_target(scene, layout, &target.table, position.row, position.column);
        cell.is_some_and(|cell| {
            self.begin_cell_edit(
                scene,
                layout,
                cell,
                xrack_runtime::FocusReason::KeyboardNavigation,
            )
        })
    }
}
