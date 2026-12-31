use super::*;

pub(super) fn hit(
    node: &Node,
    layout: &LayoutNode,
    window: Point,
    path: &mut Vec<usize>,
    transitioning_stacks: &BTreeSet<Vec<usize>>,
    purpose: HitPurpose,
) -> Hit {
    if node.scene_texture_only() {
        return Hit::None;
    }
    hit_subtree(node, layout, window, path, transitioning_stacks, purpose)
}

pub(super) fn hit_subtree(
    node: &Node,
    layout: &LayoutNode,
    window: Point,
    path: &mut Vec<usize>,
    transitioning_stacks: &BTreeSet<Vec<usize>>,
    purpose: HitPurpose,
) -> Hit {
    if node.is_control_part() {
        return Hit::None;
    }
    let Some(point) = layout.map_from_window(window) else {
        return Hit::None;
    };
    let item = item(node.kind);
    let behavior = item.hit_behavior(node);
    if behavior == HitBehavior::TabHeader
        && layout
            .tab_header
            .is_some_and(|header| header.contains(point) && layout.contains_clip_point(window))
    {
        return if layout.enabled {
            Hit::Target(Target::from_node(path.clone(), node, true, None))
        } else {
            Hit::Blocked(path.clone())
        };
    }
    if !layout.contains_subtree_point(window) {
        return Hit::None;
    }
    if behavior == HitBehavior::Transparent {
        return Hit::None;
    }
    let placed = ItemRef { node, layout };
    let local = layout.layout_to_local(point);
    if !placed.contains(local) {
        return hit_children(node, layout, window, path, transitioning_stacks, purpose);
    }
    if transitioning_stacks.contains(path) {
        return Hit::StackSlide;
    }
    if layout.enabled
        && let Some(slot) = layout
            .split
            .as_ref()
            .and_then(|split| split.expanded_hit(point))
        && let Some(child) = layout.children.get(slot)
        && let Some(handle) = node.children.get(slot)
        && eligible(handle, child)
        && child.contains_clip_point(window)
    {
        let mut target = path.clone();
        target.push(slot);
        return Hit::Target(Target::from_node(target, handle, true, None));
    }
    match item.event(placed, ItemEvent::HitTest(local)) {
        Some(ItemAction::Control(action)) if layout.enabled => {
            return Hit::ControlPart(Target::from_node(path.clone(), node, true, None), action);
        }
        Some(ItemAction::Target) if layout.enabled => {
            return Hit::Target(Target::from_node(path.clone(), node, true, None));
        }
        Some(ItemAction::Control(_) | ItemAction::Target | ItemAction::BlockHit) => {
            return Hit::Blocked(path.clone());
        }
        Some(ItemAction::SkipHit) => return Hit::None,
        _ => {}
    }
    if let Some(bar) = layout
        .scroll_bars(node)
        .find(|bar| bar.scrollable() && bar.track.contains(point))
    {
        return if layout.enabled {
            Hit::ScrollBar(ScrollTarget {
                path: path.clone(),
                orientation: bar.orientation,
                row_key: None,
                id: ElementId::of(node),
            })
        } else {
            Hit::Blocked(path.clone())
        };
    }
    if behavior == HitBehavior::ScrollBar {
        return Hit::None;
    }
    if layout.table.is_some()
        && let Some(ItemAction::TableRowGrip(slot)) =
            item.event(placed, ItemEvent::HitAfterScroll(local))
    {
        return if layout.enabled {
            Hit::TableRowGrip(Target::from_node(path.clone(), node, true, None), slot)
        } else {
            Hit::Blocked(path.clone())
        };
    }
    if behavior != HitBehavior::SplitHandle {
        let child = hit_children(node, layout, window, path, transitioning_stacks, purpose);
        if !matches!(child, Hit::None) {
            return child;
        }
    }
    if behavior == HitBehavior::SceneTexture
        && matches!(
            purpose,
            HitPurpose::Button(_)
                | HitPurpose::Hover
                | HitPurpose::Gesture(ItemKind::WheelHandler | ItemKind::ScaleRotateGestureHandler)
        )
        && let Some(hit) = crate::scene_texture_input::viewport_hit(node, layout, point)
    {
        return match (layout.enabled, hit) {
            (true, Some(hit)) => Hit::SceneTexture(path.clone(), hit),
            _ => Hit::Blocked(path.clone()),
        };
    }
    if let Some((index, _)) = layout
        .text_link_regions()
        .find(|(_, rect)| rect.contains(point))
        && let Some(target) = Target::for_text_link(node, path, index)
    {
        return if layout.enabled {
            Hit::ControlPart(target, ControlAction::ActivateTextLink(index))
        } else {
            Hit::Blocked(path.clone())
        };
    }
    if behavior == HitBehavior::WindowMove && layout.enabled && node.boolean("enabled", true) {
        return Hit::WindowMove(Target::from_node(path.clone(), node, false, None));
    }
    if purpose == HitPurpose::Gesture(node.kind)
        && (behavior == HitBehavior::WheelHandler
            || node.hover_handle().is_some()
            || node.scale_rotate_handle().is_some()
            || node.swipe_handle().is_some() && has_swipe_directions(node))
        && layout.enabled
        && node.boolean("enabled", true)
    {
        return Hit::Blocked(path.clone());
    }
    if behavior == HitBehavior::BlockBehind {
        return Hit::Blocked(path.clone());
    }
    let focusable = item.focusable(node);
    let targetable =
        focusable || matches!(behavior, HitBehavior::TouchArea | HitBehavior::ProxyTarget);
    if matches!(behavior, HitBehavior::TabHeader | HitBehavior::ChildrenOnly)
        || !targetable
        || behavior == HitBehavior::TouchArea
            && (!node.boolean("enabled", true)
                || matches!(purpose, HitPurpose::Button(button) if !node.accepts_pointer_button(button)))
    {
        return Hit::None;
    }
    if !layout.enabled {
        return Hit::Blocked(path.clone());
    }
    if behavior == HitBehavior::TouchArea
        && !node.accepts_pointer_point(xrack_runtime::Point2D::new(
            xrack_runtime::Length(f64::from(local.x)),
            xrack_runtime::Length(f64::from(local.y)),
        ))
    {
        return Hit::None;
    }
    let target = Target::from_node(path.clone(), node, focusable, None);
    if let Some(ItemAction::Control(action)) = item.event(placed, ItemEvent::HitTarget(local)) {
        return Hit::ControlPart(target, action);
    }
    Hit::Target(target)
}

fn hit_children(
    node: &Node,
    layout: &LayoutNode,
    point: Point,
    path: &mut Vec<usize>,
    transitioning_stacks: &BTreeSet<Vec<usize>>,
    purpose: HitPurpose,
) -> Hit {
    for (i, child, child_layout) in layout.paint_entries(node).rev() {
        if is_window_overlay(child.kind) {
            continue;
        }
        let depth = path.len();
        path.extend_from_slice(i.as_slice());
        let found = hit(
            child,
            child_layout,
            point,
            path,
            transitioning_stacks,
            purpose,
        );
        path.truncate(depth);
        if !matches!(found, Hit::None) {
            return found;
        }
    }
    Hit::None
}

fn inspect_at(node: &Node, layout: &LayoutNode, point: Point, path: &mut Vec<usize>) -> bool {
    if node.is_control_part() || node.scene_texture_only() || !layout.contains_subtree_point(point)
    {
        return false;
    }
    // Virtual rows are not individual instances in the inspected tree.
    if node.list_view().metrics.is_none() {
        for (index, child, item) in layout.paint_entries(node).rev() {
            if is_window_overlay(child.kind) {
                continue;
            }
            let depth = path.len();
            path.extend_from_slice(index.as_slice());
            if inspect_at(child, item, point, path) {
                return true;
            }
            path.truncate(depth);
        }
    }
    layout
        .map_from_window(point)
        .is_some_and(|point| layout.bounds.contains(point))
}

impl Interaction {
    #[doc(hidden)]
    pub fn target_at(&self, scene: &Node, layout: &LayoutNode, point: Point) -> Option<Target> {
        self.target_at_for(
            scene,
            layout,
            point,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        )
    }

    pub fn pointer_hover_target(&self, scene: &Node, layout: &LayoutNode) -> Option<Target> {
        self.target_at_for(scene, layout, self.pointer?, HitPurpose::Hover)
    }

    pub(super) fn target_at_for(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        purpose: HitPurpose,
    ) -> Option<Target> {
        match self.hit_at_for(scene, layout, point, purpose) {
            Hit::Target(target) | Hit::ControlPart(target, _) | Hit::TableRowGrip(target, _) => {
                Some(target)
            }
            _ => None,
        }
    }

    pub(super) fn hit_at(&self, scene: &Node, layout: &LayoutNode, point: Point) -> Hit {
        self.hit_at_for(
            scene,
            layout,
            point,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        )
    }

    /// Find the frontmost inspectable element, including disabled and static elements.
    #[doc(hidden)]
    pub fn inspection_path(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<Vec<usize>> {
        let scope = self.pointer_scope(layout, point);
        let (node, item) = scene.at_path(scope).zip(layout.at_path(scope))?;
        let mut path = scope.to_vec();
        inspect_at(node, item, point, &mut path).then_some(path)
    }

    fn hit_at_for(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        purpose: HitPurpose,
    ) -> Hit {
        self.hit_at_for_position(scene, layout, point, purpose).0
    }

    pub(super) fn hit_at_for_position(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        purpose: HitPurpose,
    ) -> (Hit, Option<crate::scene_texture_input::Projection>) {
        let scope = self.pointer_scope(layout, point);
        let Some((node, item)) = scene.at_path(scope).zip(layout.at_path(scope)) else {
            return (Hit::None, None);
        };
        let mut result = hit(
            node,
            item,
            point,
            &mut scope.to_vec(),
            &self.transitioning_stacks,
            purpose,
        );
        let mut projected = None;
        if let Hit::SceneTexture(path, surface) = result {
            projected =
                crate::scene_texture_input::project(scene, layout, path.clone(), surface, scope)
                    .filter(|projection| {
                        self.pressed_scene_texture
                            .as_ref()
                            .is_none_or(|capture| capture == &projection.capture)
                    });
            result = projected
                .as_ref()
                .and_then(|projection| {
                    let source = projection.capture.source_path();
                    let (node, layout) = scene.at_path(source).zip(layout.at_path(source))?;
                    Some(hit_subtree(
                        node,
                        layout,
                        projection.point,
                        &mut source.to_vec(),
                        &self.transitioning_stacks,
                        purpose,
                    ))
                })
                .unwrap_or(Hit::Blocked(path));
        } else if self.pressed_scene_texture.is_some() {
            result = Hit::None;
        }
        let routed_point = projected
            .as_ref()
            .map_or(point, |projection| projection.point);
        // Resolve editor links only after the ordinary pointer path has
        // accounted for overlays, clipping and offscreen projections.
        if matches!(
            purpose,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary) | HitPurpose::Hover
        ) && let Hit::Target(target) = &result
            && matches!(
                target.source_kind,
                Some(ItemKind::TextArea | ItemKind::TextEdit)
            )
            && let Some(item) = layout.at_path(&target.path)
            && item.enabled
            && item.editor_links().is_some()
            && let Some(node) = scene.at_path(&target.path)
            && let Some(local) = item.map_from_window(routed_point)
            && let Some((index, _)) = self
                .visible_text_links(node, item, &target.path)
                .find(|(_, rect)| rect.contains(local))
            && let Some(link) = Target::for_text_link(node, &target.path, index)
        {
            result = Hit::ControlPart(link, ControlAction::ActivateTextLink(index));
        }
        if let Some(motion) = &self.swipe_page_motion {
            let moving = &motion.page.target.path;
            let hit_path = match &result {
                Hit::Target(target)
                | Hit::ControlPart(target, _)
                | Hit::TableRowGrip(target, _) => Some(target.path.as_slice()),
                Hit::ScrollBar(target) => Some(target.path.as_slice()),
                Hit::Blocked(path) => Some(path.as_slice()),
                _ => None,
            };
            if hit_path.is_some_and(|path| path.starts_with(moving)) {
                return (Hit::StackSlide, None);
            }
        }
        if matches!(result, Hit::None)
            && node.kind == ItemKind::PopupWindow
            && item.bounds.contains(point)
        {
            result = Hit::Blocked(scope.to_vec());
        }
        match &mut result {
            Hit::Target(target) => {
                target.row_key = scene.row_key_at(&target.path);
                target.tab_close = (|| {
                    let item = layout.at_path(&target.path)?;
                    if !item
                        .tab_close?
                        .contains(item.map_from_window(routed_point)?)
                    {
                        return None;
                    }
                    tab_close_identity(scene, &target.path)
                })();
            }
            Hit::ControlPart(target, _)
            | Hit::TableRowGrip(target, _)
            | Hit::WindowMove(target) => target.row_key = scene.row_key_at(&target.path),
            Hit::ScrollBar(target) => target.row_key = scene.row_key_at(&target.path),
            _ => {}
        }
        (result, projected)
    }

    pub fn scale_rotate_target_at(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<crate::ScaleRotateTarget> {
        if !scene.contains_scene_feature(xrack_runtime::SceneFeature::ScaleRotateGesture)
            || self.menu_open()
            || self.choice_open()
            || self.scroll_bar_captured()
            || self.drag_position().is_some()
            || self
                .scroll_gesture
                .as_ref()
                .is_some_and(|gesture| gesture.motion.dragging)
        {
            return None;
        }
        let scope = self.pointer_scope(layout, point);
        let (hit, projection) = self.hit_at_for_position(
            scene,
            layout,
            point,
            HitPurpose::Gesture(ItemKind::ScaleRotateGestureHandler),
        );
        let path = match hit {
            Hit::Target(target) | Hit::ControlPart(target, _) => target.path,
            Hit::Blocked(path) => path,
            _ => return None,
        };
        let (scope_len, point) = projection
            .as_ref()
            .map_or((scope.len(), point), |projection| {
                (projection.capture.source_path().len(), projection.point)
            });
        let mut target = (scope_len..=path.len()).rev().find_map(|depth| {
            let target = crate::ScaleRotateTarget::new(scene, &path[..depth])?;
            let item = layout.at_path(&target.path)?;
            (item.contains_clip_point(point)
                && item.bounds.contains(item.map_from_window(point)?)
                && target.is_live(scene, layout, self))
            .then_some(target)
        })?;
        target.texture = projection.map(|projection| std::rc::Rc::new(projection.capture));
        Some(target)
    }

    pub(super) fn gesture_hit_path(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        kind: ItemKind,
    ) -> Option<(Vec<usize>, usize)> {
        let scope = self.pointer_scope(layout, point);
        let path = match hit(
            scene.at_path(scope)?,
            layout.at_path(scope)?,
            point,
            &mut scope.to_vec(),
            &self.transitioning_stacks,
            HitPurpose::Gesture(kind),
        ) {
            Hit::Target(target) | Hit::ControlPart(target, _) => target.path,
            Hit::Blocked(path) => path,
            _ => return None,
        };
        Some((path, scope.len()))
    }

    pub fn window_gestures_allowed(&self, scene: &Node, layout: &LayoutNode) -> bool {
        matches!(item_paint(scene), ItemPaint::Window)
            && scene.is_visible()
            && !self.menu_open()
            && !self.choice_open()
            && self.active_dialog(layout).is_none()
            && self.popups(layout).next().is_none()
            && self.drag_position().is_none()
    }

    /// Hit the opt-in client resize border without covering interactive content.
    pub fn window_resize_edge(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<WindowResizeEdge> {
        if !scene.boolean("no-frame", false)
            || !scene.boolean("resizable", true)
            || !self.window_gestures_allowed(scene, layout)
        {
            return None;
        }
        let point = self.pointer?;
        let edge =
            WindowResizeEdge::at(layout.bounds, point, scene.length("resize-border-width")?)?;
        matches!(
            self.hit_at(scene, layout, point),
            Hit::None | Hit::WindowMove(_)
        )
        .then_some(edge)
    }

    pub fn arm_window_move(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let Some(origin) = self
            .pointer
            .filter(|_| self.window_gestures_allowed(scene, layout))
        else {
            return false;
        };
        let Hit::WindowMove(target) = self.hit_at(scene, layout, origin) else {
            return false;
        };
        self.cancel_press();
        self.window_move_press = Some(WindowMovePress { target, origin });
        true
    }

    pub fn take_window_move(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        let Some(press) = &self.window_move_press else {
            return false;
        };
        if !self.window_gestures_allowed(scene, layout)
            || !matches!(self.hit_at(scene, layout, press.origin), Hit::WindowMove(target) if target == press.target)
        {
            self.window_move_press = None;
            return false;
        }
        const THRESHOLD: f32 = 4.0;
        let x = point.x - press.origin.x;
        let y = point.y - press.origin.y;
        if x * x + y * y < THRESHOLD * THRESHOLD {
            return false;
        }
        self.window_move_press = None;
        true
    }

    pub fn cancel_window_move(&mut self) -> bool {
        self.window_move_press.take().is_some()
    }

    /// Synchronize the pointer gate with the presentation state before reconciling input.
    pub fn sync_stack_transitions(&mut self, transitions: &StackTransitions) -> bool {
        self.system_back_release = None;
        if self
            .transitioning_stacks
            .iter()
            .map(Vec::as_slice)
            .eq(transitions.active_paths())
        {
            return false;
        }
        self.transitioning_stacks = transitions.active_paths().map(<[usize]>::to_vec).collect();
        true
    }

    pub fn pointer_on_stack_slide(&self) -> bool {
        self.pointer_on_stack_slide
    }
}
