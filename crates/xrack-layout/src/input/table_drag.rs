use super::*;

impl Interaction {
    pub fn table_column_move_drag(&mut self, layout: &LayoutNode, now: Instant) -> bool {
        let Some(drag) = &mut self.table_column_move else {
            return false;
        };
        if !drag.claimed
            && let Some(point) = self.pointer
            && let Some(item) = layout.at_path(&drag.target.path)
            && let Some(delta) = item.map_delta_from_window(Point {
                x: point.x - drag.start.x,
                y: point.y - drag.start.y,
            })
        {
            drag.claimed = delta.x.abs() >= 8.0 && delta.x.abs() >= delta.y.abs();
            if drag.claimed {
                drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
            }
        }
        drag.claimed
    }

    pub fn table_row_move_drag(&mut self, layout: &LayoutNode, now: Instant) -> bool {
        let Some(drag) = &mut self.table_row_move else {
            return false;
        };
        if !drag.claimed
            && let Some(point) = self.pointer
            && let Some(item) = layout.at_path(&drag.table.path)
            && let Some(delta) = item.map_delta_from_window(Point {
                x: point.x - drag.start.x,
                y: point.y - drag.start.y,
            })
            && delta.y.abs() >= DRAG_THRESHOLD
            && delta.y.abs() >= delta.x.abs()
        {
            drag.claimed = true;
            drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
        }
        drag.claimed
    }

    pub fn table_row_move_claimed(&self) -> bool {
        self.table_row_move
            .as_ref()
            .is_some_and(|drag| drag.claimed)
    }

    pub fn cancel_table_row_move(&mut self) -> bool {
        if let Some(drag) = self.table_row_move.take().filter(|drag| drag.claimed) {
            if drag.touch {
                self.pointer = None;
            }
            self.cancel_press();
            true
        } else {
            false
        }
    }

    fn row_move_position(
        drag: &TableRowMove,
        node: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<(Rect, Point)> {
        if !drag.claimed
            || !drag.table.matches_node(node)
            || node.model_stamp() != Some(drag.stamp)
            || !node.boolean("movable-rows", false)
            || !layout.visible
            || !layout.enabled
            || !layout.contains_clip_point(point)
        {
            return None;
        }
        let table = layout.table.as_ref()?;
        let local = layout.map_from_window(point)?;
        let visible = table.rows_area().intersect(layout.clip);
        (table.row_header.width > 0.0 && visible.contains(local)).then_some((visible, local))
    }

    fn row_drop(
        drag: &TableRowMove,
        node: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<(usize, Rect)> {
        let (visible, point) = Self::row_move_position(drag, node, layout, point)?;
        let list = node.list_view().metrics?;
        let rows = node
            .children
            .iter()
            .zip(&layout.children)
            .enumerate()
            .filter(|(_, (row, item))| {
                matches!(item_paint(row), ItemPaint::ListRow)
                    && item.visible
                    && item.bounds.intersect(visible).height > 0.0
            });
        let mut edge = None;
        for (slot, (_, item)) in rows {
            let row = item.clip_rect(item.bounds);
            if row.height <= 0. {
                continue;
            }
            let index = node.row_for_slot(slot)?;
            if point.y < row.y + row.height * 0.5 {
                edge = Some((index, row.y));
                break;
            }
            edge = Some((index + 1, row.y + row.height));
        }
        let (insertion, y) = edge?;
        let to = insertion.saturating_sub(usize::from(insertion > drag.from));
        (to != drag.from && to < list.row_count).then(|| {
            let y = y.clamp(
                visible.y + 1.0_f32.min(visible.height * 0.5),
                visible.y + visible.height - 1.0_f32.min(visible.height * 0.5),
            );
            (
                to,
                Rect::new(visible.x, y - 1.0, visible.width, 2.0).intersect(visible),
            )
        })
    }

    pub fn table_row_move_marker(
        &self,
        path: &[usize],
        node: &Node,
        layout: &LayoutNode,
    ) -> Option<Rect> {
        let drag = self
            .table_row_move
            .as_ref()
            .filter(|drag| drag.table.path == path)?;
        Self::row_drop(drag, node, layout, self.pointer?).map(|(_, marker)| marker)
    }

    pub fn table_row_move_source(&self, path: &[usize], node: &Node) -> Option<RowKey> {
        let drag = self.table_row_move.as_ref()?;
        (drag.claimed
            && drag.table.path == path
            && node.boolean("movable-rows", false)
            && node.model_stamp() == Some(drag.stamp))
        .then_some(drag.row)
    }

    fn table_row_move_scroll_delta(&self, scene: &Node, layout: &LayoutNode) -> Option<f32> {
        let drag = self.table_row_move.as_ref()?;
        let point = self.pointer?;
        let path = &drag.table.path;
        if !path.starts_with(self.pointer_scope(layout, point))
            || scene.row_key_at(path) != drag.table.row_key
        {
            return None;
        }
        let item = layout.at_path(path)?;
        let (visible, point) = Self::row_move_position(drag, scene.at_path(path)?, item, point)?;
        let delta = crate::table_drag_selection::row_edge_delta(
            scene.at_path(path)?,
            item,
            visible,
            point.y,
        );
        let scroll = item.scroll?;
        ((scroll.offset + delta).clamp(0.0, scroll.max_offset) != scroll.offset).then_some(delta)
    }

    pub fn table_row_move_deadline(&self, scene: &Node, layout: &LayoutNode) -> Option<Instant> {
        self.table_row_move_scroll_delta(scene, layout)?;
        self.table_row_move.as_ref()?.scroll_wake
    }

    pub fn advance_table_row_move(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let Some(delta) = self.table_row_move_scroll_delta(scene, layout) else {
            return false;
        };
        let Some(drag) = self
            .table_row_move
            .as_mut()
            .filter(|drag| drag.scroll_wake.is_some_and(|wake| now >= wake))
        else {
            return false;
        };
        drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
        let path = drag.table.path.clone();
        let Some(scroll) = layout.at_path(&path).and_then(|item| item.scroll) else {
            return false;
        };
        self.scroll_to_user_offset(layout, &path, Orientation::Vertical, scroll.offset + delta)
    }

    pub fn finish_table_row_move(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let drag = self.table_row_move.take()?;
        let point = self.pointer;
        self.cancel_press();
        let point = point?;
        let path = &drag.table.path;
        if !valid(&drag.table, scene, layout)
            || !path.starts_with(self.pointer_scope(layout, point))
        {
            return None;
        }
        let (to, _) = Self::row_drop(&drag, scene.at_path(path)?, layout.at_path(path)?, point)?;
        Some(ControlInput {
            path: drag.table.path,
            action: ControlAction::MoveRow {
                from: drag.from,
                to,
                row: drag.row,
                stamp: drag.stamp,
            },
        })
    }

    pub fn table_column_move_claimed(&self) -> bool {
        self.table_column_move
            .as_ref()
            .is_some_and(|drag| drag.claimed)
    }

    fn column_drop(
        drag: &TableColumnMove,
        node: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<(usize, usize, f32)> {
        let (table, point) = Self::column_move_position(drag, node, layout, point)?;
        let from = table.visual_index(drag.column)?;
        let (to, marker) = table.column_drop(from, point)?;
        Some((from, to, marker))
    }

    fn column_move_position<'a>(
        drag: &TableColumnMove,
        node: &Node,
        layout: &'a LayoutNode,
        point: Point,
    ) -> Option<(&'a crate::TableGeometry, Point)> {
        if !drag.claimed
            || !drag.target.matches_node(node)
            || !layout.visible
            || !layout.enabled
            || !node.boolean("movable-columns", false)
            || drag.order != node.table_columns().order
            || !layout.contains_clip_point(point)
        {
            return None;
        }
        let table = layout.table.as_ref()?;
        if !table.is_column_visible(drag.column) || drag.mirrored != table.mirrored() {
            return None;
        }
        let local = layout.map_from_window(point)?;
        table.header.contains(local).then_some((table, local))
    }

    fn table_column_move_scroll_delta(&self, scene: &Node, layout: &LayoutNode) -> Option<f32> {
        let drag = self.table_column_move.as_ref()?;
        let point = self.pointer?;
        let path = &drag.target.path;
        if !path.starts_with(self.pointer_scope(layout, point)) {
            return None;
        }
        let item = layout.at_path(path)?;
        let (table, point) =
            Self::column_move_position(drag, drag.target.node_in(scene)?, item, point)?;
        let visible = table.scrollable_header().intersect(item.clip);
        if !visible.contains(point) {
            return None;
        }
        let edge = (visible.width * 0.25).min(20.0);
        if edge <= 0.0 {
            return None;
        }
        let left = (visible.x + edge - point.x).clamp(0.0, edge);
        let right = (point.x - (visible.x + visible.width - edge)).clamp(0.0, edge);
        let delta = table.logical_delta((right - left) / edge * 18.0);
        let scroll = table.horizontal;
        ((scroll.offset + delta).clamp(0.0, scroll.max_offset) != scroll.offset).then_some(delta)
    }

    pub fn table_column_move_deadline(&self, scene: &Node, layout: &LayoutNode) -> Option<Instant> {
        self.table_column_move_scroll_delta(scene, layout)?;
        self.table_column_move.as_ref()?.scroll_wake
    }

    pub fn advance_table_column_move(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let Some(delta) = self.table_column_move_scroll_delta(scene, layout) else {
            return false;
        };
        let Some(drag) = self
            .table_column_move
            .as_mut()
            .filter(|drag| drag.scroll_wake.is_some_and(|wake| now >= wake))
        else {
            return false;
        };
        drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
        let path = drag.target.path.clone();
        let Some(item) = layout.at_path(&path) else {
            return false;
        };
        let Some(scroll) = item.scroll_on(Orientation::Horizontal) else {
            return false;
        };
        if !self.set_viewport_offset(
            &path,
            item,
            Orientation::Horizontal,
            f64::from(scroll.offset + delta),
        ) {
            return false;
        }
        UserScrollChange::record(
            &mut self.user_scroll_changes,
            item,
            Orientation::Horizontal,
            scroll.offset,
        );
        true
    }

    pub fn table_column_move_marker(
        &self,
        path: &[usize],
        node: &Node,
        layout: &LayoutNode,
    ) -> Option<f32> {
        let drag = self
            .table_column_move
            .as_ref()
            .filter(|drag| drag.target.path == path)?;
        Self::column_drop(drag, node, layout, self.pointer?).map(|(_, _, marker)| marker)
    }

    pub fn finish_table_column_move(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let drag = self.table_column_move.take()?;
        let point = self.pointer;
        self.cancel_press();
        let point = point?;
        if !valid(&drag.target, scene, layout)
            || !drag
                .target
                .path
                .starts_with(self.pointer_scope(layout, point))
        {
            return None;
        }
        let node = scene.at_path(&drag.target.path)?;
        let item = layout.at_path(&drag.target.path)?;
        let (from, to, _) = Self::column_drop(&drag, node, item, point)?;
        Some(ControlInput {
            path: drag.target.path,
            action: ControlAction::MoveColumn { from, to },
        })
    }

    pub fn table_resize_drag(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let drag = self.table_resize.as_ref()?;
        if !valid(&drag.target, scene, layout) {
            return None;
        }
        let node = scene.at_path(&drag.target.path)?;
        let column = resizable_table_column(node, drag.column)?;
        let item = layout.at_path(&drag.target.path)?;
        let table = item.table.as_ref()?;
        if !table.is_column_visible(drag.column) || drag.mirrored != table.mirrored() {
            return None;
        }
        let bounds = table.columns[drag.column];
        let (min, max) = crate::table::column_limits(column, table.header.width);
        let point = item.map_from_window(self.pointer?)?;
        let width = drag.width + table.logical_delta(point.x - drag.pointer_x);
        if !width.is_finite() || (width.clamp(min, max) - bounds.width).abs() < 0.5 {
            return None;
        }
        Some(ControlInput {
            path: drag.target.path.clone(),
            action: ControlAction::ResizeColumn {
                column: drag.column,
                width: width.clamp(min, max).round() as u32,
            },
        })
    }

    pub fn finish_table_resize(&mut self) -> bool {
        let resizing = self.table_resize.is_some() || self.table_row_resize.is_some();
        if resizing {
            self.pointer_release_target();
        }
        resizing
    }

    pub fn table_resize_cursor(&self) -> bool {
        self.table_resize.is_some() || self.hovered_table_grip.is_some()
    }

    pub fn table_row_resize_cursor(&self) -> bool {
        self.table_row_resize.is_some() || self.hovered_table_row_grip.is_some()
    }

    pub fn table_resize_row(&self, path: &[usize]) -> Option<RowKey> {
        if let Some(drag) = &self.table_row_resize {
            (drag.target.path == path).then_some(drag.key)
        } else if self.is_hovered(path) {
            self.hovered_table_row_grip.map(|(key, _)| key)
        } else {
            None
        }
    }

    pub fn table_row_resize_drag(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let drag = self.table_row_resize.as_ref()?;
        if !valid(&drag.target, scene, layout) {
            return None;
        }
        let node = scene.interactive_at_path(&drag.target.path)?;
        if !node.boolean("resizable-rows", false) || !self.allows_popup(layout, &drag.target.path) {
            return None;
        }
        let item = layout.at_path(&drag.target.path)?;
        let slot = node
            .children
            .iter()
            .position(|row| row.row_key == Some(drag.key))?;
        let row = node.row_for_slot(slot)?;
        let point = item.map_from_window(self.pointer?)?;
        let height = drag.height + point.y - drag.pointer_y;
        if !height.is_finite() {
            return None;
        }
        let height = ListMetrics::clamp_row_height(height).round();
        if (height - item.children.get(slot)?.bounds.height).abs() < 0.5 {
            return None;
        }
        Some(ControlInput {
            path: drag.target.path.clone(),
            action: ControlAction::ResizeRow {
                row,
                key: drag.key,
                height: height as u32,
            },
        })
    }

    pub fn table_resize_column(&self, path: &[usize]) -> Option<usize> {
        if let Some(drag) = &self.table_resize {
            (drag.target.path == path).then_some(drag.column)
        } else if self.is_hovered(path) {
            self.hovered_table_grip.map(|(column, _, _)| column)
        } else {
            None
        }
    }
}
