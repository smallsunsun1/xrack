use super::*;

impl Interaction {
    pub(super) fn advance_flick(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let Some(mut fling) = self.scroll_fling.take() else {
            return false;
        };
        if !self.scroll_route_is_current(scene, layout, &fling.route)
            || self.menu_open()
            || self.choice_open()
        {
            self.viewport_motion.clear();
            return false;
        }
        let interval = self.scroll_frame_interval();
        let Some(delta) = fling.motion.step(now, interval) else {
            self.viewport_motion.clear();
            return false;
        };
        if delta == Point::default() {
            self.scroll_fling = Some(fling);
            return false;
        }
        let (moved, mut owners) =
            self.scroll_captured(scene, layout, &fling.route, delta, true, fling.host_axes);
        let remaining = moved.map(|axis| axis.host_scroll.map_or(0.0, |(_, remaining)| remaining));
        let handed_off = remaining.map(|delta| delta.abs() > 0.001);
        if handed_off.contains(&true) {
            let velocity = fling.motion.velocity();
            let output = self.host_fling_handoff.get_or_insert([0.0; 4]);
            for index in 0..2 {
                if handed_off[index] {
                    output[index] = remaining[index];
                    output[index + 2] = velocity[index];
                }
            }
        }
        self.overscroll.return_to_bounds(now, None, interval);
        let continuing =
            std::array::from_fn(|i| moved[i].bounded && !moved[i].elastic && !handed_off[i]);
        let axes = if fling.transformed {
            [continuing.contains(&true) && !moved.iter().any(|axis| axis.elastic); 2]
        } else {
            continuing
        };
        if fling
            .motion
            .finish_step(std::array::from_fn(|i| axes[i] && !handed_off[i]))
        {
            for (enabled, velocity) in fling.host_axes.iter_mut().zip(fling.motion.velocity()) {
                *enabled &= velocity != 0.0;
            }
            self.scroll_fling = Some(fling);
            owners.retain_mut(|(_, owner_axes)| {
                for (owned, active) in owner_axes.iter_mut().zip(continuing) {
                    *owned &= active;
                }
                owner_axes.contains(&true)
            });
            self.viewport_motion
                .update(owners, ViewportMotion::Flicking);
        } else {
            self.viewport_motion.clear();
        }
        moved.into_iter().any(AxisMotion::changed)
    }

    pub(super) fn interrupt_tumbler_flick(&mut self) -> bool {
        self.tumbler_flick
            .as_mut()
            .is_some_and(TumblerFlick::interrupt)
    }

    pub(super) fn tumbler_flick_is_current(
        &self,
        flick: &TumblerFlick,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        !self.menu_open()
            && !self.choice_open()
            && self
                .active_dialog(layout)
                .is_none_or(|scope| flick.drag.target.path.starts_with(scope))
            && flick.drag.is_current(scene, layout)
    }

    pub(super) fn time_picker_flick(
        &self,
        flick: &TumblerFlick,
        scene: &Node,
        layout: &LayoutNode,
        dialog: &[usize],
    ) -> bool {
        flick.active()
            && self.active_dialog(layout) == Some(dialog)
            && flick.drag.target.path.starts_with(dialog)
            && scene
                .at_path(dialog)
                .and_then(Node::picker_session_id)
                .is_some_and(|session| flick.drag.picker_session == Some(session))
            && self.tumbler_flick_is_current(flick, scene, layout)
    }

    /// Commit the visible row before the host confirms the same picker session.
    #[doc(hidden)]
    pub fn settle_time_picker_wheel(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        dialog: &[usize],
    ) -> Option<ControlInput> {
        if !self
            .tumbler_flick
            .as_ref()
            .is_some_and(|flick| self.time_picker_flick(flick, scene, layout, dialog))
        {
            return None;
        }
        self.tumbler_flick.take()?.drag.finish(scene, layout)
    }

    pub fn advance_tumbler_motion(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> ScrollGestureEnd {
        let Some(mut flick) = self.tumbler_flick.take() else {
            return ScrollGestureEnd::default();
        };
        if !flick.active() || !self.tumbler_flick_is_current(&flick, scene, layout) {
            flick.interrupt();
            return ScrollGestureEnd {
                scrolled: true,
                ..ScrollGestureEnd::default()
            };
        }
        let interval = self.scroll_frame_interval();
        if !self.reduce_motion && !scroll_sample_due(now, flick.wake, interval) {
            self.tumbler_flick = Some(flick);
            return ScrollGestureEnd::default();
        }
        // A preference change settles the last displayed offset immediately.
        let control = if self.reduce_motion || flick.advance(now, interval) {
            flick.drag.finish(scene, layout)
        } else {
            self.tumbler_flick = Some(flick);
            None
        };
        ScrollGestureEnd {
            scrolled: true,
            control,
            tap: false,
        }
    }

    /// Sample kinetic scrolling and settling at the host's display refreshes.
    #[doc(hidden)]
    pub fn set_display_synchronized_scroll(&mut self, enabled: bool) {
        self.display_synchronized_scroll = enabled;
    }

    pub(super) fn scroll_frame_interval(&self) -> Duration {
        if self.display_synchronized_scroll {
            Duration::ZERO
        } else {
            SCROLL_FRAME_INTERVAL
        }
    }

    pub fn scroll_motion_active(&self) -> bool {
        self.scroll_fling.is_some()
            || self.overscroll.deadline().is_some()
            || self
                .swipe_page_motion
                .as_ref()
                .is_some_and(|motion| motion.wake.is_some())
            || self
                .tumbler_flick
                .as_ref()
                .is_some_and(TumblerFlick::active)
    }

    pub fn scroll_motion_deadline(&self) -> Option<Instant> {
        self.scroll_fling
            .as_ref()
            .map(|fling| fling.motion.deadline(self.scroll_frame_interval()))
            .into_iter()
            .chain(self.overscroll.deadline())
            .chain(
                self.swipe_page_motion
                    .as_ref()
                    .and_then(|motion| motion.wake),
            )
            .chain(self.tumbler_flick.as_ref().map(|flick| flick.wake))
            .chain(
                self.scroll_gesture
                    .as_ref()
                    .and_then(|gesture| gesture.tab_move.as_ref()?.wake),
            )
            .min()
    }

    fn tumbler_drag(&self) -> Option<&TumblerDrag> {
        self.scroll_gesture
            .as_ref()
            .and_then(|gesture| gesture.tumbler.as_ref())
            .or_else(|| {
                self.tumbler_flick
                    .as_ref()
                    .filter(|flick| flick.active())
                    .map(|flick| &flick.drag)
            })
    }

    pub fn tumbler_preview(&self) -> Option<(&[usize], f32)> {
        let drag = self.tumbler_drag()?;
        (drag.offset != 0.0).then_some((&drag.target.path, drag.offset))
    }

    fn switch_drags(&self) -> impl Iterator<Item = &SwitchDrag> {
        self.scroll_gesture
            .as_ref()
            .and_then(|gesture| gesture.switch.as_ref())
            .into_iter()
            .chain(
                self.scene_controls
                    .iter()
                    .filter_map(|control| Some(&control.switch.as_ref()?.drag)),
            )
    }

    pub(crate) fn switch_previews(&self) -> impl Iterator<Item = (&[usize], Option<RowKey>, f32)> {
        self.switch_drags().filter_map(|drag| {
            Some((
                drag.target.path.as_slice(),
                drag.target.row_key,
                drag.position?,
            ))
        })
    }

    #[doc(hidden)]
    pub fn switch_preview(&self) -> Option<(&[usize], Option<RowKey>, f32)> {
        self.switch_previews().next()
    }

    pub fn has_switch_preview(&self) -> bool {
        self.switch_preview().is_some()
    }

    pub(crate) fn contains_switch_preview(&self, path: &[usize]) -> bool {
        self.switch_previews()
            .any(|(target, _, _)| target.starts_with(path))
    }

    pub(crate) fn switch_position(
        &self,
        node: &Node,
        bounds: Rect,
        direction: LayoutDirection,
        path: &[usize],
        row: Option<RowKey>,
    ) -> Option<f32> {
        self.switch_drags().find_map(|drag| {
            drag.position
                .filter(|_| drag.target.path == path && drag.matches(node, bounds, direction, row))
        })
    }

    pub fn has_swipe_preview(&self) -> bool {
        self.swipe_preview().is_some()
    }

    #[doc(hidden)]
    pub fn drawer_preview(&self) -> Option<(&[usize], f32)> {
        let drawer = self.scroll_gesture.as_ref()?.drawer.as_ref()?;
        Some((&drawer.path, drawer.reveal?))
    }

    pub(crate) fn closing_drawer_reveal(
        &self,
        node: &Node,
        path: &[usize],
        row: Option<RowKey>,
        viewport: Rect,
        panel: Rect,
    ) -> Option<f32> {
        let drawer = self.scroll_gesture.as_ref()?.drawer.as_ref()?;
        if drawer.open && drawer.path == path && drawer.matches(node, row, viewport, panel) {
            drawer.reveal
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn opening_drawer_preview<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
    ) -> Option<(&'a Node, Rect, f32)> {
        let drawer = self.scroll_gesture.as_ref()?.drawer.as_ref()?;
        let reveal = drawer
            .reveal
            .filter(|reveal| *reveal > 0.0 && !drawer.open)?;
        let node = drawer.current(scene, layout, self.active_dialog(layout))?;
        Some((node, drawer.viewport, reveal))
    }

    #[doc(hidden)]
    pub fn closing_drawer_scrim(&self, scene: &Node, layout: &LayoutNode, path: &[usize]) -> f32 {
        self.scroll_gesture
            .as_ref()
            .and_then(|gesture| gesture.drawer.as_ref())
            .filter(|drawer| drawer.open && drawer.path == path)
            .filter(|drawer| {
                drawer
                    .current(scene, layout, self.active_dialog(layout))
                    .is_some()
            })
            .and_then(|drawer| drawer.reveal)
            .unwrap_or(1.0)
    }

    pub(super) fn drawer_retains_focus(
        &self,
        target: &Target,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        let Some(drawer) = self
            .scroll_gesture
            .as_ref()
            .and_then(|gesture| gesture.drawer.as_ref())
        else {
            return false;
        };
        drawer.open
            && drawer.reveal.is_some()
            && target.path.starts_with(&drawer.path)
            && drawer
                .current(scene, layout, self.active_dialog(layout))
                .is_some()
            && target
                .node_in(scene)
                .zip(layout.at_path(&target.path))
                .is_some_and(|(node, item)| {
                    target.focusable == focusable(node) && focus_hitbox(node, item).is_some()
                })
    }

    pub fn swipe_preview(&self) -> Option<(&[usize], Option<RowKey>, f32)> {
        self.scroll_gesture
            .as_ref()
            .and_then(|gesture| gesture.swipe_delegate.as_ref())
            .and_then(SwipeDrag::preview_state)
    }

    pub(crate) fn swipe_preview_offset(
        &self,
        path: &[usize],
        node: &Node,
        geometry: &crate::SwipeDelegateGeometry,
        row: Option<RowKey>,
    ) -> Option<f32> {
        self.scroll_gesture
            .as_ref()?
            .swipe_delegate
            .as_ref()?
            .preview(path, node, geometry, row)
    }

    pub(crate) fn tumbler_offset(&self, wheel: &Tumbler, path: &[usize]) -> f32 {
        self.tumbler_drag()
            .map_or(0.0, |drag| drag.offset_for(wheel, path))
    }

    pub fn tumbler_scroll(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        delta: f32,
        lines: bool,
    ) -> TumblerScroll {
        let target = self.pointer_hover_target(scene, layout);
        if let Some(target) = target
            && let Some(node) = scene.at_path(&target.path).filter(|node| {
                matches!(
                    node.kind.behavior(),
                    xrack_runtime::ControlBehavior::WheelSelection
                )
            })
            && let Some(wheel) = layout
                .at_path(&target.path)
                .and_then(|item| item.tumbler.as_ref())
        {
            if delta.is_finite() && delta != 0.0 {
                self.interrupt_tumbler_flick();
            }
            return crate::tumbler::scroll(
                &mut self.tumbler_wheel,
                &target,
                &Tumbler::from_node(node),
                wheel.step_size(),
                delta,
                lines,
            );
        }
        self.tumbler_wheel = None;
        TumblerScroll::Unhandled
    }
}
