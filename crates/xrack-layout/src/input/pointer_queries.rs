use super::*;

impl Interaction {
    pub fn cancel_pointer_activation(&mut self, target: &Target) {
        if self.pressed.as_ref() == Some(target) {
            self.pressed = None;
            self.press_origin = None;
        }
        if let Some(gesture) = &mut self.scroll_gesture {
            gesture
                .grab
                .remove_observers(|observer| matches!(observer, Hit::Target(tap) if tap == target));
        }
    }

    pub(crate) fn hover_entries(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Vec<HoverEntry> {
        if self.menu_open() || self.choice_open() {
            return Vec::new();
        }
        let Some((path, scope_depth)) =
            self.gesture_hit_path(scene, layout, point, ItemKind::HoverHandler)
        else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for depth in (scope_depth..=path.len()).rev() {
            let path = &path[..depth];
            let Some((node, item)) = scene.at_path(path).zip(layout.at_path(path)) else {
                continue;
            };
            if !node.boolean("enabled", true) {
                continue;
            }
            let Some((handle, position)) =
                node.hover_handle().zip(local_handler_position(item, point))
            else {
                continue;
            };
            entries.push(HoverEntry {
                path: path.to_vec(),
                row_key: scene.row_key_at(path),
                handle,
                position,
                cursor_shape: node.cursor_shape(),
            });
            if node.boolean("blocking", false) {
                break;
            }
        }
        entries
    }

    pub fn wheel_route(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        event: xrack_runtime::WheelEvent,
    ) -> Option<WheelRoute> {
        if self.menu_open()
            || self.choice_open()
            || !(event.delta_x.0.is_finite() && event.delta_y.0.is_finite())
            || event.delta_x.0 == 0.0 && event.delta_y.0 == 0.0
        {
            return None;
        }
        let point = self.pointer?;
        let scope = self.pointer_scope(layout, point);
        let (hit, projected) = self.hit_at_for_position(
            scene,
            layout,
            point,
            HitPurpose::Gesture(ItemKind::WheelHandler),
        );
        let (point, scope) = projected.as_ref().map_or((point, scope), |projection| {
            (projection.point, projection.capture.source_path())
        });
        let path = match hit {
            Hit::Target(target) | Hit::ControlPart(target, _) => target.path,
            Hit::Blocked(path) => path,
            Hit::ScrollBar(target) if projected.is_some() => target.path,
            Hit::None if projected.is_some() => scope.to_vec(),
            _ => return None,
        };
        let scope_depth = scope.len();
        let mut deliveries = Vec::new();
        for depth in (scope_depth..=path.len()).rev() {
            let path = &path[..depth];
            let node = scene.at_path(path)?;
            let item = layout.at_path(path)?;
            if !node.handles_wheel() || !item.enabled || !node.boolean("enabled", true) {
                continue;
            }
            let handles_axis = match node.properties.get("orientation") {
                Some(xrack_runtime::PropertyRef::Orientation(Orientation::Horizontal)) => {
                    event.delta_x.0 != 0.0
                }
                Some(xrack_runtime::PropertyRef::Orientation(Orientation::Vertical)) => {
                    event.delta_y.0 != 0.0
                }
                _ => true,
            };
            if !handles_axis {
                continue;
            }
            if let Some((x, y)) = local_handler_position(item, point) {
                deliveries.push((path.to_vec(), xrack_runtime::WheelEvent { x, y, ..event }));
            }
        }
        (!deliveries.is_empty()).then_some(WheelRoute { deliveries })
    }

    pub fn update_tooltip(&mut self, scene: &Node, layout: &LayoutNode, now: Instant) -> bool {
        let scope = self.active_dialog(layout).unwrap_or_default();
        let key = match self.tooltip.source {
            TooltipSource::Pointer => self.pointer.and_then(|point| {
                tooltip::hovered(
                    scene,
                    layout,
                    self.pointer_scope(layout, point),
                    point,
                    TooltipSource::Pointer,
                )
            }),
            TooltipSource::Focus => self
                .focused
                .as_ref()
                .filter(|target| valid(target, scene, layout))
                .and_then(|target| tooltip::focused(scene, &target.path, scope)),
            TooltipSource::Touch => self.tooltip.touch_key(layout, scope),
        };
        let blocked = self.menu_open()
            || self.choice_open()
            || self.pressed.is_some()
            || self.table_drag_selection_claimed()
            || self.dialog_backdrop.is_some();
        self.tooltip.advance(scene, key, self.pointer, blocked, now)
    }

    pub fn tooltip_deadline(&self) -> Option<Instant> {
        self.tooltip.deadline()
    }

    pub fn dismiss_tooltip(&mut self) -> bool {
        self.tooltip.dismiss()
    }

    #[doc(hidden)]
    pub fn touch_tooltip_at(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
    ) -> Option<(TouchTooltip, Instant)> {
        if self.menu_open() || self.choice_open() || self.dialog_backdrop.is_some() {
            return None;
        }
        TouchTooltip::at(scene, layout, self.pointer_scope(layout, point), point, now)
    }

    #[doc(hidden)]
    pub fn show_touch_tooltip(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        candidate: TouchTooltip,
        point: Point,
        now: Instant,
    ) -> bool {
        if !self
            .touch_tooltip_at(scene, layout, point, now)
            .is_some_and(|(current, _)| current == candidate)
        {
            return false;
        }
        self.tooltip.show_touch(candidate, now);
        true
    }

    pub fn tooltip_popup<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
    ) -> Option<crate::TooltipPopup<'a>> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        self.tooltip.popup(
            scene,
            layout,
            self.active_dialog(layout).unwrap_or_default(),
        )
    }

    pub fn overlay_layers<'a>(
        &'a self,
        layout: &'a LayoutNode,
    ) -> impl DoubleEndedIterator<Item = &'a [usize]> + 'a {
        self.dialogs
            .iter()
            .filter(move |dialog| layout.overlay_paths().contains(&dialog.path))
            .map(|dialog| dialog.path.as_slice())
            .chain(
                layout
                    .overlay_paths()
                    .iter()
                    .filter(move |path| !self.dialogs.iter().any(|dialog| &dialog.path == *path))
                    .map(Vec::as_slice),
            )
    }

    pub fn dialog_layers<'a>(
        &'a self,
        layout: &'a LayoutNode,
    ) -> impl DoubleEndedIterator<Item = &'a [usize]> + 'a {
        self.overlay_layers(layout)
            .filter(move |path| is_modal_path(layout, path))
    }

    pub(super) fn active_dialog<'a>(&'a self, layout: &'a LayoutNode) -> Option<&'a [usize]> {
        self.dialog_layers(layout).next_back()
    }

    pub fn allows_popup(&self, layout: &LayoutNode, path: &[usize]) -> bool {
        self.active_dialog(layout)
            .is_none_or(|modal| path.starts_with(modal))
    }

    pub(super) fn popups<'a>(
        &'a self,
        layout: &'a LayoutNode,
    ) -> impl Iterator<Item = &'a [usize]> + 'a {
        self.overlay_layers(layout)
            .rev()
            .filter(move |path| !is_modal_path(layout, path) && self.allows_popup(layout, path))
    }

    pub(super) fn popup_at<'a>(
        &'a self,
        layout: &'a LayoutNode,
        point: Point,
    ) -> Option<&'a [usize]> {
        self.popups(layout).find(|path| {
            layout
                .at_path(path)
                .is_some_and(|item| item.bounds_contain_window_point(point))
        })
    }

    pub(super) fn focused_popup<'a>(&'a self, layout: &'a LayoutNode) -> Option<&'a [usize]> {
        let target = self.focused.as_ref()?;
        self.popups(layout)
            .find(|path| target.path.starts_with(path))
    }

    pub(super) fn pointer_scope<'a>(&'a self, layout: &'a LayoutNode, point: Point) -> &'a [usize] {
        self.popup_at(layout, point)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default()
    }

    pub(super) fn drag_context<'a>(
        &'a self,
        scene: &'a Node,
        layout: &'a LayoutNode,
        point: Point,
    ) -> crate::drag::Context<'a> {
        crate::drag::Context {
            scene,
            layout,
            scope: self.pointer_scope(layout, point),
            modal: self.active_dialog(layout),
            transitions: &self.transitioning_stacks,
            blocked: self.menu_open() || self.choice_open(),
        }
    }

    pub fn scroll_offsets(&self) -> &BTreeMap<Vec<usize>, f32> {
        &self.scroll_offsets
    }

    pub(crate) fn tree_root_changed(
        &self,
        path: &[usize],
        node: &Node,
        scene: Option<&Node>,
    ) -> bool {
        node.tree_view().snapshot.as_ref().is_some_and(|tree| {
            let Some(path) = self.scroll_source_path(path, node, scene) else {
                return false;
            };
            self.tree_scroll_roots
                .get(path)
                .is_some_and(|root| *root != tree.root_identity())
        })
    }

    pub fn horizontal_scroll_offsets(&self) -> &BTreeMap<Vec<usize>, f32> {
        &self.horizontal_scroll_offsets
    }

    pub(crate) fn scroll_selection_changed(
        &self,
        node: &Node,
        path: &[usize],
        scene: Option<&Node>,
        columns: usize,
        direction: LayoutDirection,
        text_scale: f32,
    ) -> bool {
        let Some(path) = self.scroll_source_path(path, node, scene) else {
            return false;
        };
        self.scroll_selections.get(path).is_some_and(|previous| {
            *previous != ScrollSelection::new(node, columns, direction, text_scale)
        })
    }

    #[doc(hidden)]
    pub fn texture_pointer_active(&self) -> bool {
        self.scene_texture_pointer.is_some()
    }

    #[doc(hidden)]
    pub fn control_pointer(&self, path: &[usize], physical: Point) -> Option<Point> {
        if self.pointer == Some(physical)
            && let Some(projection) = &self.scene_texture_pointer
            && path.starts_with(projection.capture.source_path())
        {
            return Some(projection.point);
        }
        if self
            .pressed_scene_texture
            .as_ref()
            .is_some_and(|capture| path.starts_with(capture.source_path()))
        {
            return None;
        }
        Some(physical)
    }

    pub fn pointer_position(&self) -> Option<Point> {
        self.pointer
    }

    /// Return the click count for the live editor that owns the primary press.
    #[doc(hidden)]
    pub fn editor_mouse_press(
        &mut self,
        target: &Target,
        point: Point,
        now: Instant,
        selecting: bool,
    ) -> u8 {
        let previous = self.last_editor_click.take();
        self.editor_press = None;
        if selecting
            || self.pressed.as_ref() != Some(target)
            || self.focused.as_ref() != Some(target)
        {
            return 0;
        }
        let sample = (point, now);
        let count = previous
            .filter(|click| {
                click.count < 3
                    && click.target == *target
                    && crate::pointer_click_follows(click.sample, sample)
            })
            .map_or(1, |click| click.count + 1);
        self.editor_press = Some(EditorClick {
            target: target.clone(),
            count,
            sample,
        });
        count
    }

    #[doc(hidden)]
    pub fn clear_editor_click(&mut self) {
        self.editor_press = None;
        self.last_editor_click = None;
    }

    pub fn pointer_press_origin(&self) -> Option<Point> {
        self.press_origin
    }

    #[doc(hidden)]
    pub fn schedule_text_selection_scroll(
        &mut self,
        target: &Target,
        point: Option<Point>,
        touch_origin: Option<Point>,
        now: Instant,
    ) {
        self.text_selection_scroll = point
            .filter(|_| self.text_selection_scroll_active(target, touch_origin.is_some()))
            .map(|point| TextSelectionScroll {
                target: target.clone(),
                point,
                touch_origin,
                due: self
                    .text_selection_scroll
                    .as_ref()
                    .filter(|scroll| {
                        &scroll.target == target && scroll.touch_origin == touch_origin
                    })
                    .map_or(now + SCROLL_FRAME_INTERVAL, |scroll| scroll.due),
            });
    }

    fn text_selection_scroll_active(&self, target: &Target, touch: bool) -> bool {
        let owner = if touch {
            self.touch_selection_target()
        } else {
            self.pressed.as_ref()
        };
        owner == Some(target) && self.editor_active(&target.path)
    }

    #[doc(hidden)]
    pub fn finish_touch_selection_scroll(&mut self) {
        self.touch_drag_selecting = None;
        if self
            .text_selection_scroll
            .as_ref()
            .is_some_and(|scroll| scroll.touch_origin.is_some())
        {
            self.text_selection_scroll = None;
        }
    }

    #[doc(hidden)]
    pub fn text_selection_scroll_deadline(&self) -> Option<Instant> {
        let scroll = self.text_selection_scroll.as_ref()?;
        self.text_selection_scroll_active(&scroll.target, scroll.touch_origin.is_some())
            .then_some(scroll.due)
    }

    #[doc(hidden)]
    pub fn take_text_selection_scroll(
        &mut self,
        now: Instant,
    ) -> Option<(Point, Duration, Option<Point>)> {
        let Some(due) = self.text_selection_scroll_deadline() else {
            self.text_selection_scroll = None;
            return None;
        };
        let elapsed = now.checked_duration_since(due)? + SCROLL_FRAME_INTERVAL;
        let scroll = self.text_selection_scroll.take()?;
        Some((
            scroll.point,
            elapsed.min(3 * SCROLL_FRAME_INTERVAL),
            scroll.touch_origin,
        ))
    }

    pub fn text_scroll(&self, path: &[usize]) -> Point {
        self.text_offsets
            .get(path)
            .map_or(Point::default(), |(_, offset)| *offset)
    }

    pub fn set_text_scroll(&mut self, target: &Target, offset: Point) {
        if offset == Point::default() {
            self.text_offsets.remove(&target.path);
        } else {
            self.text_offsets
                .insert(target.path.clone(), (target.row_key, offset));
        }
    }
}
