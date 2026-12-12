use super::*;

impl Interaction {
    pub fn scroll_y(&mut self, layout: &LayoutNode, delta: f32) -> bool {
        self.scroll_axis(layout, delta, Orientation::Vertical)
            .unwrap_or(false)
    }

    pub fn scroll_x(&mut self, layout: &LayoutNode, delta: f32) -> bool {
        self.scroll_axis(layout, delta, Orientation::Horizontal)
            .unwrap_or(false)
    }

    pub fn scroll_wheel(&mut self, layout: &LayoutNode, delta: Point, shift: bool) -> bool {
        if shift
            && delta.x == 0.0
            && let Some(moved) = self.scroll_axis(layout, delta.y, Orientation::Horizontal)
        {
            return moved;
        }
        let x = self.scroll_x(layout, delta.x);
        let y = self.scroll_y(layout, delta.y);
        x || y
    }

    /// Apply wheel input in scene coordinates, including a material surface's 2D source.
    pub fn scroll_wheel_in_scene(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        delta: Point,
        shift: bool,
    ) -> bool {
        if self.pointer_on_stack_slide || !delta.x.is_finite() || !delta.y.is_finite() {
            return false;
        }
        let Some(window) = self.pointer else {
            return false;
        };
        let Some(source) = self
            .hit_at_for_position(scene, layout, window, HitPurpose::Hover)
            .1
        else {
            return self.scroll_wheel(layout, delta, shift);
        };
        let scope_depth = self.pointer_scope(layout, window).len();
        if shift
            && delta.x == 0.0
            && let Some(changed) = self.scroll_texture_axis(
                layout,
                &source,
                scope_depth,
                delta.y,
                Orientation::Horizontal,
            )
        {
            return changed;
        }
        let x = self
            .scroll_texture_axis(
                layout,
                &source,
                scope_depth,
                delta.x,
                Orientation::Horizontal,
            )
            .unwrap_or(false);
        let y = self
            .scroll_texture_axis(layout, &source, scope_depth, delta.y, Orientation::Vertical)
            .unwrap_or(false);
        x || y
    }

    fn scroll_texture_axis(
        &mut self,
        layout: &LayoutNode,
        source: &crate::scene_texture_input::Projection,
        scope_depth: usize,
        delta: f32,
        orientation: Orientation,
    ) -> Option<bool> {
        if delta == 0.0 {
            return None;
        }
        let source_path = source.capture.source_path();
        let scrollable = |item: &LayoutNode| {
            item.scroll_on(orientation)
                .is_some_and(|scroll| scroll.max_offset > 0.0)
        };
        let projected = Self::scroll_path(layout, source.point, source_path, |_, item| {
            scrollable(item)
        });
        let result = projected.as_ref().map_or_else(
            || AxisMotion {
                remaining: delta,
                ..AxisMotion::default()
            },
            |path| {
                self.consume_scroll(
                    layout,
                    path,
                    source_path.len(),
                    delta,
                    orientation,
                    ScrollInput::Wheel,
                )
            },
        );
        // Any overflow belongs to the physical view's enclosing scroll
        // containers. A donor's unrelated 2D parents are outside this route.
        let viewport = source.capture.view_path();
        let physical = (scope_depth..viewport.len())
            .rev()
            .find(|&depth| layout.at_path(&viewport[..depth]).is_some_and(scrollable));
        let bubbled = physical.is_some_and(|depth| {
            result.remaining != 0.0
                && self
                    .consume_scroll(
                        layout,
                        &viewport[..depth],
                        scope_depth,
                        result.remaining,
                        orientation,
                        ScrollInput::Wheel,
                    )
                    .changed()
        });
        (projected.is_some() || physical.is_some()).then_some(result.changed() || bubbled)
    }

    /// Scroll only the named container, without pointer hit testing or ancestor bubbling.
    pub fn accessibility_scroll_to(
        &mut self,
        layout: &LayoutNode,
        path: &[usize],
        orientation: Orientation,
        offset: f32,
    ) -> bool {
        self.scroll_to_user_offset(layout, path, orientation, offset)
    }

    /// Return the primary vertical viewport in the active layer to its start.
    pub fn scroll_to_top(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        self.primary_scroll_path(scene, layout).is_some_and(|path| {
            self.scroll_to_user_offset(layout, &path, Orientation::Vertical, 0.0)
        })
    }

    pub(crate) fn primary_scroll_path(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<Vec<usize>> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        let (node, item) = scene.at_path(scope).zip(layout.at_path(scope))?;
        if self
            .transitioning_stacks
            .iter()
            .any(|path| scope.starts_with(path))
        {
            return None;
        }
        let mut primary = None;
        primary_vertical_viewport(
            node,
            item,
            &mut scope.to_vec(),
            &self.transitioning_stacks,
            &mut primary,
        );
        primary.map(|(_, path)| path)
    }

    pub(super) fn scroll_to_user_offset(
        &mut self,
        layout: &LayoutNode,
        path: &[usize],
        orientation: Orientation,
        offset: f32,
    ) -> bool {
        if !offset.is_finite()
            || self
                .active_dialog(layout)
                .is_some_and(|scope| !path.starts_with(scope))
        {
            return false;
        }
        let Some(mut item) = layout
            .at_path(path)
            .filter(|item| scroll_target_visible(item))
        else {
            return false;
        };
        let mut path = path;
        if let Some(bar) = item.attached_scroll_bar() {
            if bar.geometry.orientation != orientation || !self.allows_popup(layout, &bar.target) {
                return false;
            }
            path = &bar.target;
            let Some(viewport) = layout
                .at_path(path)
                .filter(|viewport| viewport.visible && viewport.enabled)
            else {
                return false;
            };
            item = viewport;
        }
        let Some(scroll) = item.scroll_on(orientation) else {
            return false;
        };
        if !self.set_viewport_offset(path, item, orientation, f64::from(offset)) {
            return false;
        }
        UserScrollChange::record(
            &mut self.user_scroll_changes,
            item,
            orientation,
            scroll.offset,
        );
        true
    }

    pub(crate) fn scroll_viewport_by(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        axis: Orientation,
        delta: f64,
    ) -> bool {
        delta.is_finite()
            && delta != 0.0
            && self.update_viewport_offset(path, item, axis, |previous| f64::from(previous) + delta)
    }

    pub(crate) fn set_viewport_offset(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        axis: Orientation,
        offset: f64,
    ) -> bool {
        offset.is_finite() && self.update_viewport_offset(path, item, axis, |_| offset)
    }

    pub(crate) fn current_viewport_offset(
        &self,
        path: &[usize],
        item: &LayoutNode,
        axis: Orientation,
    ) -> Option<f32> {
        let scroll = item.scroll_on(axis)?;
        let offsets = match axis {
            Orientation::Horizontal => &self.horizontal_scroll_offsets,
            Orientation::Vertical => &self.scroll_offsets,
        };
        Some(
            item.bound_offset(axis)
                .or_else(|| pending_scroll_offset(item, offsets, path, axis))
                .unwrap_or(scroll.offset)
                .clamp(0.0, scroll.max_offset),
        )
    }

    fn update_viewport_offset(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        axis: Orientation,
        next: impl FnOnce(f32) -> f64,
    ) -> bool {
        let Some(scroll) = item.scroll_on(axis) else {
            return false;
        };
        let had_overscroll = self.overscroll.has_offset();
        self.cancel_scroll_gesture();
        let previous = self
            .current_viewport_offset(path, item, axis)
            .unwrap_or(scroll.offset);
        let offsets = match axis {
            Orientation::Horizontal => &mut self.horizontal_scroll_offsets,
            Orientation::Vertical => &mut self.scroll_offsets,
        };
        let next = next(previous).clamp(0.0, f64::from(scroll.max_offset)) as f32;
        if next == previous {
            return had_overscroll;
        }
        store_scroll_offset(item, offsets, path, axis, next);
        item.write_bound_offset(axis, next);
        true
    }

    fn scroll_axis(
        &mut self,
        layout: &LayoutNode,
        delta: f32,
        orientation: Orientation,
    ) -> Option<bool> {
        if self.pointer_on_stack_slide || !delta.is_finite() || delta == 0.0 {
            return None;
        }
        let point = self.pointer?;
        let scope = self.pointer_scope(layout, point);
        let scope_len = scope.len();
        let path = Self::scroll_path(layout, point, scope, |_, item| {
            item.scroll_on(orientation)
                .is_some_and(|scroll| scroll.max_offset > 0.0)
        })?;
        Some(
            self.consume_scroll(
                layout,
                &path,
                scope_len,
                delta,
                orientation,
                ScrollInput::Wheel,
            )
            .changed(),
        )
    }

    pub(super) fn scroll_path(
        layout: &LayoutNode,
        point: Point,
        scope: &[usize],
        accepts: impl Fn(&[usize], &LayoutNode) -> bool,
    ) -> Option<Vec<usize>> {
        fn target(
            layout: &LayoutNode,
            point: Point,
            path: &mut Vec<usize>,
            accepts: &impl Fn(&[usize], &LayoutNode) -> bool,
        ) -> bool {
            if !layout.enabled || !layout.contains_subtree_point(point) {
                return false;
            }
            for (index, child) in layout
                .paint_paths()
                .rev()
                .filter_map(|path| layout.at_path(path.as_slice()).map(|child| (path, child)))
            {
                if child.is_texture_only() {
                    continue;
                }
                let depth = path.len();
                path.extend_from_slice(index.as_slice());
                if target(child, point, path, accepts) {
                    return true;
                }
                path.truncate(depth);
            }
            layout
                .map_from_window(point)
                .is_some_and(|local| layout.tab_viewport().contains(local))
                && accepts(path, layout)
        }

        let mut path = scope.to_vec();
        target(layout.at_path(scope)?, point, &mut path, &accepts).then_some(path)
    }

    pub(super) fn consume_scroll(
        &mut self,
        layout: &LayoutNode,
        path: &[usize],
        scope_len: usize,
        delta: f32,
        orientation: Orientation,
        mut input: ScrollInput<'_>,
    ) -> AxisMotion {
        let mut result = AxisMotion::default();
        let mut delta = f64::from(delta);
        if let ScrollInput::Pan {
            owners,
            flicking: false,
            ..
        } = &mut input
        {
            let (remaining, owner) = self.overscroll.unwind(orientation, delta);
            delta = remaining;
            if let Some(owner) = owner {
                record_motion_owner(owners, &owner, orientation);
                result.elastic = true;
            }
        }
        let offsets = match orientation {
            Orientation::Horizontal => &mut self.horizontal_scroll_offsets,
            Orientation::Vertical => &mut self.scroll_offsets,
        };
        let mut elastic_owner = None;
        let mut refresh_owner = None;
        // Only the portion the inner viewport could not consume reaches its ancestors.
        let last_depth = path.len();
        for depth in (scope_len..=last_depth).rev() {
            let path = &path[..depth];
            let Some(item) = layout.at_path(path) else {
                continue;
            };
            if item.tab_strip().is_some() && depth != last_depth {
                continue;
            }
            if let ScrollInput::Pan { device, .. } = &input
                && (!item.visible || !item.enabled || !item.accepts_pan(orientation, *device))
            {
                continue;
            }
            let Some(scroll) = item.scroll_on(orientation) else {
                continue;
            };
            if delta != 0.0
                && let ScrollInput::Pan {
                    touch_scene: Some(scene),
                    ..
                } = &input
                && let Some(node) = scene.at_path(path)
            {
                result.dismiss_keyboard |= node.boolean("dismiss-keyboard-on-drag", false);
            }
            let current = pending_scroll_offset(item, offsets, path, orientation)
                .unwrap_or(scroll.offset)
                .clamp(0.0, scroll.max_offset);
            let sign = if item.scroll_axis_reversed(orientation) {
                -1.0
            } else {
                1.0
            };
            let wanted = f64::from(current) + delta * sign;
            let bounded = wanted.clamp(0.0, f64::from(scroll.max_offset));
            // Bubble any residual in the original physical direction.
            delta = (wanted - bounded) * sign;
            if orientation == Orientation::Vertical
                && delta < 0.0
                && refresh_owner.is_none()
                && let ScrollInput::Pan {
                    touch_scene: Some(scene),
                    ..
                } = &input
                && scene.at_path(path).is_some_and(Node::can_pull_to_refresh)
                && item.viewport_handle().is_some()
            {
                refresh_owner = Some(item);
            }
            if let ScrollInput::Pan {
                flicking,
                yields_to_host: false,
                ..
            } = &input
                && delta != 0.0
                && scroll.max_offset > 0.0
                && item.viewport_handle().is_some()
                && item
                    .elastic_options()
                    .is_some_and(|options| options.behavior.allows_overshoot(*flicking))
            {
                elastic_owner = Some(item);
            }
            let next = bounded as f32;
            if next != current {
                store_scroll_offset(item, offsets, path, orientation, next);
                UserScrollChange::commit(
                    &mut self.user_scroll_changes,
                    item,
                    orientation,
                    scroll.offset,
                    next,
                );
                if let ScrollInput::Pan { owners, .. } = &mut input {
                    record_motion(owners, item, orientation);
                }
                result.bounded = true;
            }
            if delta == 0.0 {
                break;
            }
        }
        if let Some(item) = refresh_owner
            && delta < 0.0
            && !self.overscroll.is_rebounding(orientation)
            && self
                .overscroll
                .pull_to_refresh(item, delta, self.reduce_motion)
        {
            result.elastic = true;
            delta = 0.0;
            if let ScrollInput::Pan { owners, .. } = &mut input {
                record_motion(owners, item, orientation);
            }
        } else if let Some(item) = elastic_owner
            && !self.overscroll.is_rebounding(orientation)
            && self.overscroll.pull(item, orientation, delta)
        {
            result.elastic = true;
            if let ScrollInput::Pan {
                owners,
                flicking: false,
                ..
            } = &mut input
            {
                record_motion(owners, item, orientation);
            }
        }
        result.remaining = delta as f32;
        result
    }
}
