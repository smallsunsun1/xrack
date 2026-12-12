use super::*;

impl Interaction {
    pub fn table_row_header_selection(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        let (path, slot) = Self::visible_table_row_header(scene, layout, target)?;
        let table = scene.at_path(path)?;
        let index = table.list?.first_row.checked_add(slot)?;
        let action =
            table
                .table_selection
                .as_ref()
                .map_or(ControlAction::Select(index), |selection| {
                    ControlAction::TableSelection(selection.row_header_action(index, operation))
                });
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    fn visible_table_row_header<'a>(
        scene: &Node,
        layout: &LayoutNode,
        target: &'a Target,
    ) -> Option<(&'a [usize], usize)> {
        if scene.at_path(&target.path)?.kind != ItemKind::ListRow || !valid(target, scene, layout) {
            return None;
        }
        let (path, slot) = table_hit_row(scene, &target.path)?;
        let item = layout.at_path(path)?;
        let table = item.table.as_ref()?;
        let row = table
            .row_header_cell(item.children.get(slot)?.bounds)
            .intersect(table.row_header);
        let visible = item.clip_rect(row);
        (visible.width > 0.0 && visible.height > 0.0).then_some((path, slot))
    }

    pub(super) fn table_column_move_at(
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        start: Point,
    ) -> Option<TableColumnMove> {
        let node = target.node_in(scene)?;
        if !node.boolean("movable-columns", false) {
            return None;
        }
        let item = layout.at_path(&target.path)?;
        let table = item.table.as_ref()?;
        let column = table.column_at(item.map_from_window(start)?)?;
        Some(TableColumnMove {
            target: target.clone(),
            column,
            start,
            order: node.table_column_order.clone(),
            mirrored: table.mirrored(),
            claimed: false,
            scroll_wake: None,
        })
    }

    /// Resolve a physical move from a visible header to the adjacent displayed column.
    #[doc(hidden)]
    pub fn table_column_header_move(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        column: usize,
        direction: NavigationKey,
    ) -> Option<ControlInput> {
        let (node, table) = self.visible_table_column_header(scene, layout, target, column)?;
        if !node.boolean("movable-columns", false) {
            return None;
        }
        let toward_left = match direction {
            NavigationKey::Left => true,
            NavigationKey::Right => false,
            _ => return None,
        };
        let visible = table.visible_columns();
        let adjacent = if toward_left != table.mirrored() {
            visible.rev().skip_while(|&index| index != column).nth(1)
        } else {
            visible.skip_while(|&index| index != column).nth(1)
        }?;
        Some(ControlInput {
            path: target.path.clone(),
            action: ControlAction::MoveColumn {
                from: table.visual_index(column)?,
                to: table.visual_index(adjacent)?,
            },
        })
    }

    fn visible_table_column_header<'a, 'b>(
        &self,
        scene: &'a Node,
        layout: &'b LayoutNode,
        target: &Target,
        column: usize,
    ) -> Option<(&'a Node, &'b crate::TableGeometry)> {
        if self.menu_open()
            || self.choice_open()
            || !self.allows_popup(layout, &target.path)
            || !valid(target, scene, layout)
        {
            return None;
        }
        let item = layout.at_path(&target.path)?;
        let table = item.table.as_ref()?;
        table.header_cell_bounds(column, item.clip_rect(table.header))?;
        Some((target.node_in(scene)?, table))
    }

    /// Resize a visible column by one accessibility step.
    #[doc(hidden)]
    pub fn table_column_header_resize(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        column: usize,
        increase: bool,
    ) -> Option<ControlInput> {
        let (node, table) = self.visible_table_column_header(scene, layout, target, column)?;
        let definition = resizable_table_column(node, column)?;
        let current = table.columns[column].width;
        let (min, max) = crate::table::column_limits(definition, table.header.width);
        let desired = if increase {
            current + 8.0
        } else {
            current - 8.0
        };
        // Stored widths are integral. The layout clamps them to any fractional limits.
        let desired = desired.clamp(min, max);
        let width = if increase {
            desired.ceil()
        } else {
            desired.floor()
        } as u32;
        let next = (width as f32).clamp(min, max);
        (next != current).then_some(ControlInput {
            path: target.path.clone(),
            action: ControlAction::ResizeColumn { column, width },
        })
    }

    /// Start the ordinary press route only on a movable table header.
    pub fn press_table_reorder(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        if self.menu_open()
            || self.choice_open()
            || self.hovered_table_grip.is_some()
            || self.hovered_table_row_grip.is_some()
        {
            return false;
        }
        let Some((target, point)) = self.hovered.as_ref().zip(self.pointer) else {
            return false;
        };
        if Self::table_column_move_at(scene, layout, target, point).is_none()
            && Self::table_row_move_at(scene, layout, target, point).is_none()
        {
            return false;
        }
        self.pointer_press_in_scene(scene, layout);
        self.table_row_move.is_some() || self.table_column_move.is_some()
    }

    pub(super) fn table_row_move_at(
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        start: Point,
    ) -> Option<TableRowMove> {
        let (path, slot) = Self::visible_table_row_header(scene, layout, target)?;
        let node = scene.at_path(path)?;
        let item = layout.at_path(path)?;
        if !node.boolean("movable-rows", false)
            || !item
                .table
                .as_ref()?
                .row_header
                .contains(item.map_from_window(start)?)
        {
            return None;
        }
        Some(TableRowMove {
            table: Target::from_node(path.to_vec(), node, true, scene.row_key_at(path)),
            from: node.list?.first_row.checked_add(slot)?,
            row: node.children.get(slot)?.row_key?,
            stamp: node.standard_list_stamp?,
            start,
            claimed: false,
            touch: false,
            scroll_wake: None,
        })
    }

    /// A row header's accessible action can move its record without a pointer.
    pub fn table_row_header_move(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        direction: NavigationKey,
    ) -> Option<ControlInput> {
        let (path, slot) = Self::visible_table_row_header(scene, layout, target)?;
        let node = scene.interactive_at_path(path)?;
        let from = node.list?.first_row.checked_add(slot)?;
        let row = node.children.get(slot)?.row_key?;
        self.adjacent_table_row_move(layout, node, path, from, row, direction)
    }

    /// Resize the same model row represented by the visible row header.
    #[doc(hidden)]
    pub fn table_row_header_resize(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        increase: bool,
    ) -> Option<ControlInput> {
        let (path, slot) = Self::visible_table_row_header(scene, layout, target)?;
        let node = scene.interactive_at_path(path)?;
        if !node.boolean("resizable-rows", false)
            || self.menu_open()
            || self.choice_open()
            || !self.allows_popup(layout, path)
        {
            return None;
        }
        let current = layout.at_path(path)?.children.get(slot)?.bounds.height;
        let desired = if increase {
            current + 8.0
        } else {
            current - 8.0
        };
        let height = ListMetrics::clamp_row_height(desired).round();
        (height != current).then_some(ControlInput {
            path: path.to_vec(),
            action: ControlAction::ResizeRow {
                row: node.list?.first_row.checked_add(slot)?,
                key: node.children.get(slot)?.row_key?,
                height: height as u32,
            },
        })
    }

    pub fn table_row_move_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        direction: NavigationKey,
    ) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        let focus_node = scene.at_path(&focused.path)?;
        if !valid(focused, scene, layout)
            || self.is_text_editor(focus_node, focused)
            || spin_editable(focus_node)
            || self.table_edit.is_some()
        {
            return None;
        }
        let path =
            table_cell_row(scene, &focused.path).map_or(focused.path.as_slice(), |(path, _)| path);
        let node = scene.interactive_at_path(path)?;
        let list = node.list?;
        let from = usize::try_from(node.int("current-row")?).ok()?;
        let row = from
            .checked_sub(list.first_row)
            .and_then(|slot| node.children.get(slot)?.row_key)
            .or_else(|| node.row_locator().as_ref()?.key_at(from))?;
        self.adjacent_table_row_move(layout, node, path, from, row, direction)
    }

    fn adjacent_table_row_move(
        &self,
        layout: &LayoutNode,
        node: &Node,
        path: &[usize],
        from: usize,
        row: RowKey,
        direction: NavigationKey,
    ) -> Option<ControlInput> {
        if !matches!(item_paint(node), ItemPaint::TableView)
            || !node.boolean("movable-rows", false)
            || self.menu_open()
            || self.choice_open()
            || self
                .active_dialog(layout)
                .is_some_and(|scope| !path.starts_with(scope))
        {
            return None;
        }
        let to = match direction {
            NavigationKey::Up => from.checked_sub(1)?,
            NavigationKey::Down => from.checked_add(1)?,
            _ => return None,
        };
        let count = node.list?.row_count;
        (from < count && to < count).then_some(ControlInput {
            path: path.to_vec(),
            action: ControlAction::MoveRow {
                from,
                to,
                row,
                stamp: node.standard_list_stamp?,
            },
        })
    }

    /// A cell's component can receive its click after the table updates selection.
    pub fn table_delegate_selection(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        if !valid(target, scene, layout) {
            return None;
        }
        let mut node = scene;
        for (depth, &index) in target.path.iter().enumerate() {
            if matches!(item_paint(node), ItemPaint::TableView) {
                let [slot, 0, column, ..] = &target.path[depth..] else {
                    return None;
                };
                let cell = scene.at_path(&target.path[..depth + 3])?;
                if !cell.boolean("table-delegate-cell", false) {
                    return None;
                }
                let row = node.list?.first_row.checked_add(*slot)?;
                let action = match node.selection_target() {
                    SelectionTarget::Rows => TableSelectionAction::Row {
                        index: row,
                        operation,
                    },
                    SelectionTarget::Cells => TableSelectionAction::Cell {
                        row,
                        column: *column,
                        operation,
                    },
                    SelectionTarget::Columns => TableSelectionAction::Column {
                        column: *column,
                        operation,
                    },
                };
                return Some(ControlInput {
                    path: target.path[..depth].to_vec(),
                    action: ControlAction::TableSelection(action),
                });
            }
            node = node.child_at(index)?;
        }
        None
    }
}
