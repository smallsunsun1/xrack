use super::*;

impl Interaction {
    /// Press a table cell only if it can arm a drag selection.
    pub fn press_table_drag_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        additive: bool,
    ) -> bool {
        if self.drag.is_some()
            || self.hovered_table_row_grip.is_some()
            || self.hovered_table_grip.is_some()
            || self.menu_open()
            || self.choice_open()
        {
            return false;
        }
        let Some(drag) = self
            .hovered
            .as_ref()
            .zip(self.pointer)
            .and_then(|(target, point)| {
                self.table_selection_at(scene, layout, target, point, additive)
                    .filter(|drag| !drag.gesture.uses_hold(false))
            })
        else {
            return false;
        };
        self.pointer_press_in_scene(scene, layout);
        self.table_drag_selection = Some(drag);
        true
    }

    pub(super) fn table_selection_at(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        point: Point,
        additive: bool,
    ) -> Option<crate::table_drag_selection::TableDragSelection> {
        if self.is_text_editor(scene.at_path(&target.path)?, target) {
            return None;
        }
        let (path, slot) = table_hit_row(scene, &target.path)?;
        let table = scene.at_path(path)?;
        let item = layout.at_path(path)?;
        let column = item
            .table
            .as_ref()?
            .body_column_at(item.map_from_window(point)?)?;
        crate::table_drag_selection::TableDragSelection::new(
            path.to_vec(),
            table,
            (table.row_for_slot(slot)?, column),
            point,
            additive,
            scene.row_key_at(path),
            item.scroll_axis_reversed(Orientation::Horizontal),
        )
    }

    pub(super) fn table_gesture_at(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        point: Point,
        touch: bool,
        now: Instant,
        additive: bool,
    ) -> Option<PendingTableGesture> {
        if touch && let Some(drag) = Self::table_row_move_at(scene, layout, target, point) {
            return Some(PendingTableGesture {
                drag: PendingTableAction::Move(drag),
                deadline: Some(now + Duration::from_millis(500)),
            });
        }
        let select = self.table_selection_at(scene, layout, target, point, additive)?;
        let hold = select.gesture.uses_hold(touch);
        if !touch && !hold {
            return None;
        }
        // The explicit modes still leave embedded editors and controls in charge
        // of their own gestures. Table cells or their row backgrounds can select.
        if select.gesture != xrack_runtime::SelectionGesture::Auto
            && !matches!(
                scene.at_path(&target.path)?.kind,
                ItemKind::TableCell | ItemKind::TableRow | ItemKind::ListRow
            )
        {
            return None;
        }
        let deadline = hold.then(|| now + Duration::from_millis(select.hold_interval));
        Some(PendingTableGesture {
            drag: PendingTableAction::Select(select),
            deadline,
        })
    }

    /// Claim an undragged press when the table's hold deadline expires.
    pub fn advance_table_touch_hold(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let Some(gesture) = &mut self.scroll_gesture else {
            return false;
        };
        let Some(hold) = gesture
            .table_gesture
            .take_if(|hold| hold.deadline.is_some_and(|deadline| now >= deadline))
        else {
            return false;
        };
        let touch = gesture.touch_point.is_some();
        if self.drag.is_some() || self.menu_open() || self.choice_open() {
            return false;
        }
        match hold.drag {
            PendingTableAction::Select(mut drag) => {
                drag.claimed = true;
                drag.touch = touch;
                drag.scroll_capture = true;
                if self
                    .table_drag_route(scene, layout, &drag, drag.start)
                    .is_none()
                {
                    return false;
                }
                self.cancel_scroll_gesture();
                self.capture_table_selection(drag);
            }
            PendingTableAction::Move(mut drag) => {
                let Hit::Target(target) = self.hit_at(scene, layout, drag.start) else {
                    return false;
                };
                if Self::table_row_move_at(scene, layout, &target, drag.start).is_none_or(
                    |current| {
                        current.table != drag.table
                            || current.row != drag.row
                            || current.stamp != drag.stamp
                    },
                ) {
                    return false;
                }
                drag.claimed = true;
                drag.touch = true;
                self.cancel_scroll_gesture();
                self.pointer = Some(drag.start);
                self.claim_table_selection(drag.table.clone());
                self.table_row_move = Some(drag);
            }
        }
        true
    }

    pub fn table_touch_hold_deadline(&self) -> Option<Instant> {
        self.scroll_gesture
            .as_ref()?
            .table_gesture
            .as_ref()?
            .deadline
    }

    pub(super) fn capture_table_selection(
        &mut self,
        mut drag: crate::table_drag_selection::TableDragSelection,
    ) {
        drag.begin_presentation();
        self.pointer = Some(drag.start);
        let focus = drag.focus_target();
        self.table_drag_selection = Some(drag);
        self.claim_table_selection(focus);
    }

    fn table_selection_handle_geometry(
        &self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
    ) -> Option<[Option<crate::table_drag_selection::TableSelectionHandle>; 2]> {
        if !self.is_focused(path)
            || self.menu_open()
            || self.choice_open()
            || self.table_edit.is_some()
            || self.table_drag_selection_claimed()
        {
            return None;
        }
        crate::table_drag_selection::selection_handles(node, item)
    }

    /// The hit bounds of the visible handles, in the table's layout coordinates.
    pub fn table_selection_handles(
        &self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
    ) -> impl Iterator<Item = Rect> {
        self.table_selection_handle_parts(path, node, item)
            .map(|(_, bounds)| bounds)
    }

    /// Keep the start/end slot identity even when one corner is clipped.
    pub fn table_selection_handle_parts(
        &self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
    ) -> impl Iterator<Item = (usize, Rect)> {
        let custom =
            node.table_selection_part(0).is_some() || node.table_selection_part(1).is_some();
        let preview = if custom {
            self.table_drag_selection
                .as_ref()
                .filter(|drag| drag.path == path && drag.valid(node, item))
                .zip(self.pointer)
                .and_then(|(drag, point)| drag.preview_handles(node, item, point))
        } else {
            None
        };
        preview
            .or_else(|| self.table_selection_handle_geometry(path, node, item))
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, handle)| Some((index, handle?.bounds)))
    }

    pub fn press_table_selection_handle(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        self.pointer.is_some_and(|point| {
            self.start_table_selection_handle(scene, layout, point, false, false)
        })
    }

    pub(super) fn start_table_selection_handle(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        touch: bool,
        scroll_capture: bool,
    ) -> bool {
        let drag = (|| {
            let focus = self.focused.as_ref()?;
            let node = scene.interactive_at_path(&focus.path)?;
            let item = layout.at_path(&focus.path)?;
            let local = item.map_from_window(point)?;
            let handle = self
                .table_selection_handle_geometry(&focus.path, node, item)?
                .into_iter()
                .flatten()
                .find(|handle| handle.bounds.contains(local))?;
            match self.hit_at(scene, layout, point) {
                Hit::Target(target)
                | Hit::ControlPart(target, _)
                | Hit::TableRowGrip(target, _)
                    if target.path.starts_with(&focus.path) => {}
                _ => return None,
            }
            let mut drag = crate::table_drag_selection::TableDragSelection::new(
                focus.path.clone(),
                node,
                handle.opposite,
                point,
                false,
                focus.row_key,
                item.scroll_axis_reversed(Orientation::Horizontal),
            )?;
            drag.adjust_range(node.list_view().selection.as_ref()?.drag_range()?);
            drag.touch = touch;
            drag.scroll_capture = scroll_capture;
            self.table_drag_route(scene, layout, &drag, point)?;
            Some(drag)
        })();
        let Some(drag) = drag else { return false };
        self.cancel_press();
        if touch {
            self.pointer_leave();
        }
        self.capture_table_selection(drag);
        true
    }

    pub fn touch_table_selection_claimed(&self) -> bool {
        self.table_drag_selection
            .as_ref()
            .is_some_and(|drag| drag.claimed && drag.touch)
    }

    pub fn touch_table_drag_claimed(&self) -> bool {
        self.touch_table_selection_claimed()
            || self.table_row_move.as_ref().is_some_and(|drag| drag.touch)
    }

    pub(super) fn scroll_table_selection_claimed(&self) -> bool {
        self.table_drag_selection
            .as_ref()
            .is_some_and(|drag| drag.claimed && drag.scroll_capture)
    }

    pub fn scroll_table_drag_claimed(&self) -> bool {
        self.scroll_table_selection_claimed()
            || self.table_row_move.as_ref().is_some_and(|drag| drag.touch)
    }

    pub fn cancel_scroll_table_drag(&mut self) -> bool {
        if self.scroll_table_selection_claimed() {
            self.cancel_table_drag_selection()
        } else {
            self.cancel_table_touch_drag()
        }
    }

    pub fn cancel_table_touch_drag(&mut self) -> bool {
        if self.touch_table_selection_claimed() {
            self.cancel_table_drag_selection()
        } else if self.touch_table_drag_claimed() {
            self.cancel_table_row_move()
        } else {
            false
        }
    }

    pub fn table_drag_selection_armed(&self) -> bool {
        self.table_drag_selection.is_some()
    }

    pub fn move_table_drag_selection(&mut self, layout: &LayoutNode, now: Instant) -> bool {
        let Some(drag) = &mut self.table_drag_selection else {
            return false;
        };
        if !drag.claimed
            && let Some(point) = self.pointer
            && let Some(item) = layout.at_path(&drag.path)
            && let Some(delta) = item.map_delta_from_window(Point {
                x: point.x - drag.start.x,
                y: point.y - drag.start.y,
            })
            && delta.x.hypot(delta.y) >= DRAG_THRESHOLD
        {
            drag.claimed = true;
            drag.begin_presentation();
            drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
            let focus = drag.focus_target();
            self.claim_table_selection(focus);
            return true;
        }
        if drag.claimed && self.pointer.is_some_and(|point| point != drag.start) {
            drag.scroll_wake.get_or_insert(now + SCROLL_FRAME_INTERVAL);
        }
        drag.claimed
    }

    fn claim_table_selection(&mut self, focus: Target) {
        self.last_table_click = None;
        self.pressed = None;
        self.set_focus_with_reason(Some(focus), xrack_runtime::FocusReason::PointerClick);
    }

    pub fn table_drag_selection_claimed(&self) -> bool {
        self.table_drag_selection
            .as_ref()
            .is_some_and(|drag| drag.claimed)
    }

    pub fn cancel_table_drag_selection(&mut self) -> bool {
        if let Some(drag) = self.table_drag_selection.take().filter(|drag| drag.claimed) {
            if drag.touch {
                self.pointer = None;
            }
            self.cancel_press();
            true
        } else {
            false
        }
    }

    pub fn finish_table_drag_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let drag = self.table_drag_selection.take()?;
        let point = self.pointer;
        self.cancel_press();
        let (node, item, point) = self.table_drag_route(scene, layout, &drag, point?)?;
        Some(ControlInput {
            action: ControlAction::TableSelection(drag.action(node, item, point)?),
            path: drag.path,
        })
    }

    pub(super) fn table_drag_route<'a>(
        &self,
        scene: &'a Node,
        layout: &'a LayoutNode,
        drag: &crate::table_drag_selection::TableDragSelection,
        point: Point,
    ) -> Option<(&'a Node, &'a LayoutNode, Point)> {
        if self.menu_open()
            || self.choice_open()
            || !drag.path.starts_with(self.pointer_scope(layout, point))
            || scene.row_key_at(&drag.path) != drag.parent_row
        {
            return None;
        }
        let node = scene.interactive_at_path(&drag.path)?;
        let item = layout.at_path(&drag.path)?;
        drag.valid(node, item).then_some((node, item, point))
    }

    pub fn table_drag_preview(
        &self,
        path: &[usize],
        node: &Node,
        layout: &LayoutNode,
    ) -> Vec<Rect> {
        match (&self.table_drag_selection, self.pointer) {
            (Some(drag), Some(point)) if drag.path == path && drag.valid(node, layout) => {
                drag.preview(node, layout, point)
            }
            _ => Vec::new(),
        }
    }

    fn table_drag_scroll_delta(&self, scene: &Node, layout: &LayoutNode) -> Option<Point> {
        let drag = self.table_drag_selection.as_ref()?;
        let (node, item, point) = self.table_drag_route(scene, layout, drag, self.pointer?)?;
        let delta = drag.scroll_delta(node, item, point);
        (delta != Point::default()).then_some(delta)
    }

    pub fn table_drag_selection_deadline(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<Instant> {
        self.table_drag_scroll_delta(scene, layout)?;
        self.table_drag_selection.as_ref()?.scroll_wake
    }

    pub fn advance_table_drag_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let Some(delta) = self.table_drag_scroll_delta(scene, layout) else {
            return false;
        };
        let Some(drag) = self
            .table_drag_selection
            .as_mut()
            .filter(|drag| drag.scroll_wake.is_some_and(|wake| now >= wake))
        else {
            return false;
        };
        drag.scroll_wake = Some(now + SCROLL_FRAME_INTERVAL);
        let path = drag.path.clone();
        let Some(item) = layout.at_path(&path) else {
            return false;
        };
        let mut moved = false;
        for (axis, delta) in [
            (Orientation::Horizontal, delta.x),
            (Orientation::Vertical, delta.y),
        ] {
            if delta != 0.0
                && let Some(scroll) = item.scroll_on(axis)
            {
                moved |= self.scroll_to_user_offset(layout, &path, axis, scroll.offset + delta);
            }
        }
        moved
    }
}
