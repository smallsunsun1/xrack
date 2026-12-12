use super::*;

impl Interaction {
    /// Resolve a selection shortcut in the current focus scope.
    pub fn selection_key_action(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: &str,
        modifiers: xrack_runtime::KeyModifiers,
    ) -> Option<ControlInput> {
        let additive = modifiers.control || modifiers.meta;
        let key = match key {
            " " | "Space" => TableSelectionKey::Toggle,
            "Escape" => TableSelectionKey::Clear,
            key if key.eq_ignore_ascii_case("a")
                && additive
                && !modifiers.alt
                && !modifiers.shift =>
            {
                TableSelectionKey::All
            }
            _ => return None,
        };
        self.table_selection_key(scene, key).or_else(|| {
            if key == TableSelectionKey::Toggle && !additive {
                return None;
            }
            self.tree_selection_key(scene, layout, key)
                .or_else(|| self.list_selection_key(scene, layout, key))
        })
    }

    fn list_selection_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: TableSelectionKey,
    ) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        if self.editor.is_some()
            || self.menu_open()
            || self.choice_open()
            || !valid(focused, scene, layout)
        {
            return None;
        }
        let path = list_item_delegate_row(scene, &focused.path)
            .map_or(focused.path.as_slice(), |(view, _)| view);
        let node = scene.interactive_at_path(path)?;
        let item = ItemRef {
            node,
            layout: layout.at_path(path)?,
        };
        let ItemAction::Control(action @ ControlAction::TableSelection(_)) =
            item.event(ItemEvent::SelectRows(key))?
        else {
            return None;
        };
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    pub fn tree_selection_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: TableSelectionKey,
    ) -> Option<ControlInput> {
        let path = self.focused_tree(scene, layout)?;
        let node = scene.at_path(path)?;
        let item = ItemRef {
            node,
            layout: layout.at_path(path)?,
        };
        let ItemAction::Control(action) = item.event(ItemEvent::SelectRows(key))? else {
            return None;
        };
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    pub fn table_selection_key(
        &self,
        scene: &Node,
        key: TableSelectionKey,
    ) -> Option<ControlInput> {
        if self.editor.is_some() {
            return None;
        }
        let target = self.focused.as_ref()?;
        if key == TableSelectionKey::Toggle
            && scene
                .at_path(&target.path)
                .is_some_and(|node| node.boolean("table-editor", false) && is_toggle(node.kind))
        {
            return None;
        }
        if scene.row_key_at(&target.path) != target.row_key {
            return None;
        }
        let cell_row = table_cell_row(scene, &target.path);
        let path = cell_row.map_or(target.path.as_slice(), |(path, _)| path);
        let node = scene.interactive_at_path(path)?;
        let selection = node.table_selection.as_ref()?;
        node.table_header.as_ref()?;
        let list = node.list?;
        let action = match key {
            TableSelectionKey::All
                if selection.multiple()
                    && (list.row_count > 0 || selection.target() == SelectionTarget::Columns) =>
            {
                TableSelectionAction::All
            }
            TableSelectionKey::Clear if !selection.is_empty() => TableSelectionAction::Clear,
            TableSelectionKey::Toggle => {
                let operation = RowSelection::Toggle;
                let header = node.table_header.as_ref()?;
                let visible =
                    |&column: &usize| header.columns.get(column).is_some_and(Node::is_visible);
                let column = cell_row
                    .and_then(|_| target.path.last().copied())
                    .or(selection.current_column())
                    .filter(visible)
                    .or_else(|| {
                        node.table_column_order
                            .iter(header.columns.len())
                            .find(visible)
                    });
                if selection.target() == SelectionTarget::Columns {
                    TableSelectionAction::Column {
                        column: column?,
                        operation,
                    }
                } else {
                    let row = if let Some((_, slot)) = cell_row {
                        list.first_row.checked_add(slot)?
                    } else {
                        usize::try_from(node.int("current-row")?).ok()?
                    };
                    if row >= list.row_count {
                        return None;
                    }
                    if selection.target() == SelectionTarget::Cells {
                        TableSelectionAction::Cell {
                            row,
                            column: column?,
                            operation,
                        }
                    } else {
                        TableSelectionAction::Row {
                            index: row,
                            operation,
                        }
                    }
                }
            }
            _ => return None,
        };
        Some(ControlInput {
            path: path.to_vec(),
            action: ControlAction::TableSelection(action),
        })
    }

    fn focused_clipboard_table<'a>(
        &'a self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<&'a [usize]> {
        let focused = self.focused.as_ref()?;
        if self.editor.is_some()
            || self.menu_open()
            || self.choice_open()
            || !valid(focused, scene, layout)
        {
            return None;
        }
        let path = (0..=focused.path.len())
            .rev()
            .map(|depth| &focused.path[..depth])
            .find(|path| {
                scene
                    .at_path(path)
                    .is_some_and(|node| matches!(item_paint(node), ItemPaint::TableView))
            })?;
        scene.interactive_at_path(path)?;
        self.allows_popup(layout, path).then_some(path)
    }

    fn table_clipboard_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        let path = self.focused_clipboard_table(scene, layout)?;
        let geometry = layout.at_path(path)?.table.as_ref()?;
        let columns = geometry.visible_columns().collect();
        Some((path.to_vec(), columns))
    }

    pub fn table_edit_history_target<'a>(
        &'a self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<&'a [usize]> {
        let path = self.focused_clipboard_table(scene, layout)?;
        scene
            .at_path(path)?
            .table_edit_history_enabled()
            .then_some(path)
    }

    #[doc(hidden)]
    pub fn table_paste_history_target<'a>(
        &'a self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<&'a [usize]> {
        self.table_edit_history_target(scene, layout)
    }

    pub fn table_copy_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        let (path, columns) = self.table_clipboard_target(scene, layout)?;
        scene
            .at_path(&path)?
            .boolean("copyable", false)
            .then_some((path, columns))
    }

    pub fn table_paste_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<TablePasteDestination> {
        let (path, mut columns) = self.table_clipboard_target(scene, layout)?;
        let table = scene.at_path(&path)?;
        let row = usize::try_from(table.int("current-row")?).ok()?;
        if !table.boolean("pasteable", false) || row >= table.list?.row_count || columns.is_empty()
        {
            return None;
        }
        if let Some(column) = table.table_selection.as_ref().and_then(|selection| {
            (selection.target() != SelectionTarget::Rows)
                .then(|| selection.current_column())
                .flatten()
        }) {
            let start = columns.iter().position(|&candidate| candidate == column)?;
            columns.drain(..start);
        }
        Some(TablePasteDestination {
            path,
            row,
            columns,
            focus: self.focused.clone()?,
        })
    }

    pub fn list_key_with_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        if let Some(input) = self.table_grid_key(scene, layout, key, operation) {
            return Some(input);
        }
        Some(
            self.list_key(scene, layout, key)?
                .with_row_selection(scene, operation),
        )
    }

    fn table_grid_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        let cell = table_cell_row(scene, &focused.path);
        let path = cell
            .map_or(focused.path.as_slice(), |(path, _)| path)
            .to_vec();
        let node = scene.interactive_at_path(&path)?;
        let view = node.table_selection.as_ref()?;
        if view.target() == SelectionTarget::Rows {
            return None;
        }
        let item = layout.at_path(&path)?;
        let table = item.table.as_ref()?;
        let placed = ItemRef { node, layout: item };
        let ItemAction::TableColumnNavigation {
            next,
            current_visible,
        } = placed.event(ItemEvent::NavigateColumn {
            key,
            focused_column: cell.and_then(|_| focused.path.last().copied()),
        })?
        else {
            return None;
        };
        let action = if let Some(column) = next {
            if view.target() == SelectionTarget::Columns {
                TableSelectionAction::Column { column, operation }
            } else {
                let list = node.list?;
                if list.row_count == 0 {
                    return None;
                }
                let row = ListMetrics::selection(node)
                    .and_then(|value| usize::try_from(value).ok())
                    .filter(|&row| row < list.row_count)
                    .unwrap_or(list.first_row);
                self.reveal_row(&path, node, item, row);
                TableSelectionAction::Cell {
                    row,
                    column,
                    operation,
                }
            }
        } else {
            let input = self.list_key(scene, layout, key)?;
            let ControlAction::Select(row) = input.action else {
                return None;
            };
            if view.target() == SelectionTarget::Columns {
                return Some(ControlInput {
                    path,
                    action: ControlAction::TableSelection(TableSelectionAction::Row {
                        index: row,
                        operation: RowSelection::Move,
                    }),
                });
            }
            let column = current_visible.or_else(|| table.visible_columns().next())?;
            TableSelectionAction::Cell {
                row,
                column,
                operation,
            }
        };
        let column = match action {
            TableSelectionAction::Cell { column, .. }
            | TableSelectionAction::Column { column, .. } => column,
            _ => unreachable!(),
        };
        self.reveal_table_column(&path, item, column);
        self.set_focus(Some(Target::from_node(
            path.clone(),
            node,
            true,
            scene.row_key_at(&path),
        )));
        Some(ControlInput {
            path,
            action: ControlAction::TableSelection(action),
        })
    }

    #[doc(hidden)]
    pub fn reveal_table_column(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        column: usize,
    ) -> bool {
        let Some(table) = &item.table else {
            return false;
        };
        let offset = table.reveal_column(column);
        if offset == table.horizontal.offset {
            return false;
        }
        store_scroll_offset(
            item,
            &mut self.horizontal_scroll_offsets,
            path,
            Orientation::Horizontal,
            offset,
        );
        UserScrollChange::commit(
            &mut self.user_scroll_changes,
            item,
            Orientation::Horizontal,
            table.horizontal.offset,
            offset,
        );
        true
    }

    pub(super) fn reveal_row(
        &mut self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
        row: usize,
    ) {
        let Some(scroll) = item.scroll else {
            return;
        };
        let viewport = item.table.as_ref().map_or(item.bounds, |table| table.body);
        let cells = ViewCells::new(node, viewport.width);
        let offset = cells.reveal(scroll, row, viewport.height).offset;
        if offset != scroll.offset {
            store_scroll_offset(
                item,
                &mut self.scroll_offsets,
                path,
                Orientation::Vertical,
                offset,
            );
            UserScrollChange::commit(
                &mut self.user_scroll_changes,
                item,
                Orientation::Vertical,
                scroll.offset,
                offset,
            );
        }
    }
}
