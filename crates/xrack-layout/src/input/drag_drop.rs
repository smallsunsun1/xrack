use super::*;

impl Interaction {
    pub fn arm_drag(&mut self, scene: &Node, layout: &LayoutNode, point: Point) {
        self.arm_drag_at(scene, layout, point, None);
    }

    #[doc(hidden)]
    pub fn arm_touch_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
    ) {
        self.arm_drag_at(scene, layout, point, Some(now));
    }

    fn arm_drag_at(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        touch_started: Option<Instant>,
    ) {
        if self.table_resize.is_some()
            || self.table_row_resize.is_some()
            || self.table_column_move.is_some()
            || self.table_row_move.is_some()
            || self.table_drag_selection_claimed()
        {
            self.drag = None;
            return;
        }
        let competing = match self.hit_at(scene, layout, point) {
            Hit::Target(target) => scene
                .at_path(&target.path)
                .is_some_and(|node| item(node.kind).reserves_pointer_drag(node)),
            Hit::None => false,
            _ => true,
        };
        self.drag = if competing {
            None
        } else {
            crate::drag::DragSession::arm(
                self.drag_context(scene, layout, point),
                point,
                touch_started,
            )
        };
    }

    pub fn drag_motion(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        requested: Option<xrack_runtime::DragAction>,
    ) -> crate::DragUpdate {
        self.drag_motion_at(scene, layout, point, requested, Instant::now())
    }

    #[doc(hidden)]
    pub fn drag_motion_at(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        requested: Option<xrack_runtime::DragAction>,
        now: Instant,
    ) -> crate::DragUpdate {
        let Some(mut drag) = self.drag.take() else {
            return crate::DragUpdate::default();
        };
        let active = drag.active();
        let (update, keep) = drag.motion(
            self.drag_context(scene, layout, point),
            point,
            requested,
            now,
        );
        self.drag = keep.then_some(drag);
        if update.captured && !active {
            self.cancel_press();
            self.pointer_leave();
        }
        update
    }

    pub fn finish_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        requested: Option<xrack_runtime::DragAction>,
    ) -> crate::DragUpdate {
        self.drag
            .take()
            .map_or_else(crate::DragUpdate::default, |drag| {
                drag.finish(self.drag_context(scene, layout, point), point, requested)
            })
    }

    pub fn cancel_drag(&mut self) -> crate::DragUpdate {
        self.drag
            .take()
            .map_or_else(crate::DragUpdate::default, |mut drag| drag.cancel())
    }

    pub fn reconcile_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        requested: Option<xrack_runtime::DragAction>,
    ) -> crate::DragUpdate {
        let Some(mut drag) = self.drag.take() else {
            return crate::DragUpdate::default();
        };
        let point = drag.point;
        let (update, keep) =
            drag.reconcile(self.drag_context(scene, layout, point), point, requested);
        self.drag = keep.then_some(drag);
        update
    }

    pub fn drag_position(&self) -> Option<Point> {
        self.drag.as_ref().map(|drag| drag.point)
    }

    #[doc(hidden)]
    pub fn drag_scroll_deadline(&self, scene: &Node, layout: &LayoutNode) -> Option<Instant> {
        let drag = self.drag.as_ref()?;
        drag.auto_scroll_offset(self.drag_context(scene, layout, drag.point))?;
        drag.scroll_deadline()
    }

    #[doc(hidden)]
    pub fn advance_drag_scroll(&mut self, scene: &Node, layout: &LayoutNode, now: Instant) -> bool {
        let Some(drag) = self.drag.as_ref() else {
            return false;
        };
        if drag.scroll_deadline().is_none_or(|deadline| now < deadline) {
            return false;
        }
        let Some((path, offset)) =
            drag.auto_scroll_offset(self.drag_context(scene, layout, drag.point))
        else {
            return false;
        };
        let path = path.to_vec();
        let scrolled = self.scroll_to_user_offset(layout, &path, Orientation::Vertical, offset);
        if let Some(drag) = &mut self.drag {
            drag.advance_scroll_deadline(now, scrolled);
        }
        scrolled
    }

    pub fn drag_action(&self) -> Option<xrack_runtime::DragAction> {
        self.drag
            .as_ref()
            .and_then(crate::drag::DragSession::action)
    }

    pub fn is_drop_target(&self, node: &Node, path: &[usize]) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.over(node, path))
            || self.file_drag.over(node, path)
    }

    pub fn file_drop_scope(&self, layout: &LayoutNode) -> crate::FileDropScope {
        crate::FileDropScope {
            modal: self.active_dialog(layout).map(<[usize]>::to_vec),
            popups: self.popups(layout).map(<[usize]>::to_vec).collect(),
            transitions: self.transitioning_stacks.clone(),
            blocked: self.menu_open() || self.choice_open() || self.drag_action().is_some(),
            text_composing: self.editor.as_ref().is_some_and(TextEdit::is_composing),
            swiping: self
                .swipe_page_motion
                .as_ref()
                .map(|motion| motion.page.target.path.clone()),
        }
    }

    pub fn file_drag_event(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        input: crate::FileDragInput,
    ) -> crate::DragUpdate {
        let scope = self.file_drop_scope(layout);
        self.file_drag.update(&scope, scene, layout, input)
    }

    pub fn reconcile_file_drag(&mut self, scene: &Node, layout: &LayoutNode) -> crate::DragUpdate {
        if !self.file_drag.has_hover() {
            return crate::DragUpdate::default();
        }
        let scope = self.file_drop_scope(layout);
        self.file_drag.reconcile(&scope, scene, layout)
    }

    pub fn clear_file_drag(&mut self) {
        self.file_drag = crate::file_drop::FileDrag::default();
    }
}
