use super::*;

impl Interaction {
    pub(super) fn scroll_bar_for_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &ScrollTarget,
    ) -> Option<ScrollBarGeometry> {
        let path = &target.path;
        if !path.starts_with(self.active_dialog(layout).unwrap_or_default()) {
            return None;
        }
        let item = layout.at_path(path)?;
        let node = scene.interactive_at_path(path)?;
        if !item.visible
            || !item.enabled
            || !target.matches_node(node)
            || scene.row_key_at(path) != target.row_key
        {
            return None;
        }
        if matches!(
            item_paint(node),
            ItemPaint::ScrollBar {
                interactive: Some(_)
            }
        ) && !node.boolean("interactive", true)
        {
            return None;
        }
        if let Some(bar) = item.attached_scroll_bar()
            && !self.allows_popup(layout, &bar.target)
        {
            return None;
        }
        item.scroll_bars(node)
            .find(|bar| bar.orientation == target.orientation && bar.scrollable())
    }

    /// Returns Some when the scroll bar captures the press.
    pub fn scroll_bar_press(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ScrollBarUpdate> {
        let target = self.hovered_scroll_bar.clone()?;
        self.press_scroll_bar(scene, layout, target, self.pointer?, false)
    }

    fn press_scroll_bar(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: ScrollTarget,
        point: Point,
        touch: bool,
    ) -> Option<ScrollBarUpdate> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        let item = layout.at_path(&target.path)?;
        let start = point;
        let point = item.map_from_window(point)?;
        let bar = self.scroll_bar_for_target(scene, layout, &target)?;
        if !bar.track.contains(point) {
            return None;
        }
        self.cancel_scroll_gesture();
        self.cancel_press();
        self.tooltip.dismiss();
        let node = scene.at_path(&target.path)?;
        if matches!(
            item_paint(node),
            ItemPaint::ScrollBar {
                interactive: Some(_)
            }
        ) {
            self.set_focus_with_reason(
                Some(Target::from_node(
                    target.path.clone(),
                    node,
                    true,
                    target.row_key,
                )),
                xrack_runtime::FocusReason::PointerClick,
            );
            self.remember_focus_scope(scene, layout);
        }
        let grab = bar.grab(point);
        let update = if grab.is_none() {
            self.move_scroll_bar(node, layout, &target.path, bar, bar.page_toward(point))
        } else {
            ScrollBarUpdate::Unchanged
        };
        self.scroll_bar_press = Some(ScrollBarPress {
            target,
            source: node.kind,
            viewport: node.scroll_target(),
            reversed: bar.reversed(),
            grab,
            touch,
            cancelled: false,
            start,
            last: start,
            dragged: false,
        });
        Some(update)
    }

    /// Continue handling movement after the cursor leaves a captured thumb's track.
    pub fn scroll_bar_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ScrollBarUpdate> {
        self.update_scroll_bar_capture(scene, layout, self.pointer, false)
    }

    pub fn release_scroll_bar(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ScrollBarUpdate> {
        let point = self
            .pointer
            .or_else(|| self.scroll_bar_press.as_ref().map(|press| press.last));
        self.update_scroll_bar_capture(scene, layout, point, true)
    }

    fn update_scroll_bar_capture(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Option<Point>,
        released: bool,
    ) -> Option<ScrollBarUpdate> {
        let mut press = self.scroll_bar_press.take()?;
        let update = point.map_or(ScrollBarUpdate::Unchanged, |point| {
            self.update_scroll_bar_drag(scene, layout, &mut press, point, released)
        });
        if !released {
            self.scroll_bar_press = Some(press);
        }
        Some(update)
    }

    fn update_scroll_bar_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        press: &mut ScrollBarPress,
        point: Point,
        released: bool,
    ) -> ScrollBarUpdate {
        let Some(grab) = press.grab.filter(|_| !press.cancelled) else {
            return ScrollBarUpdate::Unchanged;
        };
        let target = &press.target;
        let Some(node) = press.node(scene) else {
            press.cancelled = true;
            return ScrollBarUpdate::Unchanged;
        };
        let Some(bar) = self
            .scroll_bar_for_target(scene, layout, target)
            .filter(|bar| bar.reversed() == press.reversed)
        else {
            press.cancelled = true;
            return ScrollBarUpdate::Unchanged;
        };
        let mode = match node.properties.get("snap-mode") {
            Some(xrack_runtime::PropertyRef::ScrollSnapMode(mode)) => *mode,
            _ => ScrollSnapMode::None,
        };
        if released && mode == ScrollSnapMode::None {
            return ScrollBarUpdate::Unchanged;
        }
        let Some(item) = layout.at_path(&target.path) else {
            return ScrollBarUpdate::Unchanged;
        };
        let window_point = point;
        let (Some(point), Some(start)) = (
            item.map_from_window(point),
            item.map_from_window(press.start),
        ) else {
            return ScrollBarUpdate::Unchanged;
        };
        let mut fraction = bar.drag_fraction(point, grab);
        if !fraction.is_finite() {
            return ScrollBarUpdate::Unchanged;
        }
        press.last = window_point;
        press.dragged |= fraction != bar.drag_fraction(start, grab);
        if !press.dragged {
            return ScrollBarUpdate::Unchanged;
        }
        if mode == ScrollSnapMode::Always || released && mode == ScrollSnapMode::OnRelease {
            fraction = snap_fraction(fraction, node.number("step-size").unwrap_or(0.0));
        }
        self.move_scroll_bar_fraction(node, layout, &target.path, bar, fraction)
    }

    pub fn scroll_bar_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ScrollBarUpdate> {
        let target = self.focused.as_ref()?;
        let node = scene.interactive_at_path(&target.path)?;
        if !valid(target, scene, layout) || !self.allows_popup(layout, &target.path) {
            return None;
        }
        let item = ItemRef {
            node,
            layout: layout.at_path(&target.path)?,
        };
        let ItemAction::ScrollBar { geometry, offset } = item.event(ItemEvent::Navigate(key))?
        else {
            return None;
        };
        let path = target.path.clone();
        Some(self.move_scroll_bar(node, layout, &path, geometry, offset))
    }

    fn move_scroll_bar(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        bar: ScrollBarGeometry,
        offset: f32,
    ) -> ScrollBarUpdate {
        if !bar.scrollable() {
            return ScrollBarUpdate::Unchanged;
        }
        let fraction =
            f64::from(offset.clamp(0.0, bar.scroll.max_offset)) / f64::from(bar.scroll.max_offset);
        self.move_scroll_bar_fraction(node, layout, path, bar, fraction)
    }

    fn move_scroll_bar_fraction(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        bar: ScrollBarGeometry,
        fraction: f64,
    ) -> ScrollBarUpdate {
        if matches!(
            item_paint(node),
            ItemPaint::ScrollBar {
                interactive: Some(_)
            }
        ) && node.scroll_target().is_none()
        {
            let action = RangeAction::SetFraction(fraction);
            if ScrollBarRange::from_node(node).apply(action).is_some() {
                return ScrollBarUpdate::Range(RangeInput {
                    path: path.to_vec(),
                    action,
                });
            }
        } else if self.scroll_to_user_offset(
            layout,
            path,
            bar.orientation,
            (fraction * f64::from(bar.scroll.max_offset)) as f32,
        ) {
            return ScrollBarUpdate::ViewportMoved;
        }
        ScrollBarUpdate::Unchanged
    }

    pub fn finish_scroll_bar(&mut self) -> bool {
        self.scroll_bar_press.take().is_some()
    }

    pub fn scroll_bar_captured(&self) -> bool {
        self.scroll_bar_press.is_some()
    }

    pub fn touch_scroll_bar_press(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<ScrollBarUpdate> {
        let Hit::ScrollBar(target) = self.hit_at(scene, layout, point) else {
            return None;
        };
        let moved = self.press_scroll_bar(scene, layout, target.clone(), point, true)?;
        self.pointer = Some(point);
        self.hovered_scroll_bar = Some(target);
        Some(moved)
    }

    pub fn touch_scroll_bar_drag(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> ScrollBarUpdate {
        self.pointer = Some(point);
        self.scroll_bar_drag(scene, layout)
            .unwrap_or(ScrollBarUpdate::Unchanged)
    }

    pub fn finish_touch_scroll_bar(&mut self) -> bool {
        if !self.finish_scroll_bar() {
            return false;
        }
        self.hovered_scroll_bar = None;
        self.pointer = None;
        true
    }

    pub fn release_touch_scroll_bar(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<ScrollBarUpdate> {
        let update = self.update_scroll_bar_capture(scene, layout, Some(point), true)?;
        self.hovered_scroll_bar = None;
        self.pointer = None;
        Some(update)
    }

    pub(crate) fn scroll_bar_interaction(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
        axis: Orientation,
    ) -> (bool, bool) {
        let matches = |target: &ScrollTarget| target.path == path && target.orientation == axis;
        let pressed = self.scroll_bar_press.as_ref().is_some_and(|press| {
            !press.cancelled
                && matches(&press.target)
                && press.node(scene).is_some()
                && self
                    .scroll_bar_for_target(scene, layout, &press.target)
                    .is_some_and(|bar| bar.reversed() == press.reversed)
        });
        let hovered = !self
            .scroll_bar_press
            .as_ref()
            .is_some_and(|press| press.touch)
            && self.hovered_scroll_bar.as_ref().is_some_and(|target| {
                matches(target) && self.scroll_bar_for_target(scene, layout, target).is_some()
            });
        (pressed, hovered)
    }

    pub fn scroll_bar_highlighted(&self, path: &[usize], orientation: Orientation) -> bool {
        let matches =
            |target: &ScrollTarget| target.path == path && target.orientation == orientation;
        self.hovered_scroll_bar.as_ref().is_some_and(matches)
            || self.scroll_bar_press.as_ref().is_some_and(|press| {
                !press.cancelled && press.grab.is_some() && matches(&press.target)
            })
    }
}
