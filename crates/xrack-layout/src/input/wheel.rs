use super::*;

impl Interaction {
    pub fn reset_wheel_adjustment(&mut self) {
        self.wheel_steps = None;
    }

    pub fn wheel_adjustment(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        event: xrack_runtime::WheelEvent,
        now: Instant,
    ) -> Option<WheelAdjustment> {
        let previous = self.wheel_steps.take();
        let modifiers = event.modifiers;
        if modifiers.shift
            || modifiers.control
            || modifiers.alt
            || modifiers.meta
            || self.menu_open()
            || self.choice_open()
            || self.pressed.is_some()
            || !event.delta_x.0.is_finite()
            || !event.delta_y.0.is_finite()
        {
            return None;
        }
        let physical = self.pointer?;
        let (hit, projected) = self.hit_at_for_position(scene, layout, physical, HitPurpose::Hover);
        let target = match hit {
            Hit::Target(target) | Hit::ControlPart(target, _) | Hit::TableRowGrip(target, _) => {
                target
            }
            _ => return None,
        };
        let point = projected.as_ref().map_or(physical, |route| route.point);
        let texture = projected.map(|route| route.capture);
        let (path, node) = slider_target(&target, scene, layout).or_else(|| {
            let node = scene.interactive_at_path(&target.path)?;
            valid(&target, scene, layout).then_some((target.path.as_slice(), node))
        })?;
        if !node.boolean("wheel-enabled", false) {
            return None;
        }
        let horizontal = event.delta_x.0.abs() > event.delta_y.0.abs();
        let units = match (horizontal, event.is_line) {
            (true, true) => event.lines_x,
            (false, true) => -event.lines_y,
            (true, false) => event.delta_x.0 / 28.0,
            (false, false) => -event.delta_y.0 / 28.0,
        };
        if !units.is_finite() || units == 0.0 {
            return None;
        }
        let interval = (matches!(item_paint(node), ItemPaint::RangeSlider))
            .then(|| SliderInterval::from_node(node));
        let handle = if let Some(interval) = interval {
            if target.path.len() > path.len() {
                Some(*target.path.last()?)
            } else {
                let item = layout.at_path(path)?;
                let geometry =
                    SliderGeometry::with_layout_direction(item.bounds, node, item.layout_direction);
                let point = item.map_from_window(point)?;
                Some(geometry.interval_handle_at(point, geometry.fraction_at(point)?, interval))
            }
        } else {
            None
        };
        let action_for = |steps| {
            if is_spin_box(node.kind) {
                let action = self.resolve_spin_action(scene, path, SpinAction::Step(steps))?;
                if node.kind == ItemKind::DoubleSpinBox {
                    xrack_runtime::decimal_spin_value_after(node, action)?;
                } else {
                    xrack_runtime::spin_value_after(node, action)?;
                }
                return Some(WheelAdjustment::Spin(ControlInput {
                    path: path.to_vec(),
                    action: ControlAction::Spin(action),
                }));
            }
            let action = RangeAction::Step(steps);
            let mut path = path.to_vec();
            if let Some((interval, handle)) = interval.zip(handle) {
                interval.apply(handle, action)?;
                path.push(handle);
            } else if matches!(node.kind, ItemKind::Slider | ItemKind::Dial) {
                SliderRange::from_node(node).apply(action)?;
            } else {
                return None;
            }
            Some(WheelAdjustment::Range(RangeInput { path, action }))
        };
        // At a boundary the viewport should receive even a sub-step delta.
        action_for(units.signum() as i64)?;
        let row = scene.row_key_at(path);
        let mut total = units;
        if let Some(previous) = previous
            && previous.texture == texture
            && previous.path == path
            && previous.row == row
            && previous.handle == handle
            && previous.horizontal == horizontal
            && previous.is_line == event.is_line
            && previous.remainder.signum() == units.signum()
            && now.saturating_duration_since(previous.time) <= Duration::from_millis(300)
        {
            total += previous.remainder;
        }
        let steps = total.trunc() as i64;
        let adjustment = if steps == 0 {
            WheelAdjustment::Pending
        } else {
            action_for(steps).unwrap_or(WheelAdjustment::Pending)
        };
        let remainder = total.fract();
        self.wheel_steps = (remainder != 0.0).then(|| WheelSteps {
            texture,
            path: path.to_vec(),
            row,
            handle,
            horizontal,
            is_line: event.is_line,
            remainder,
            time: now,
        });
        Some(adjustment)
    }

    pub fn tumbler_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        if !valid(target, scene, layout) {
            return None;
        }
        let node = scene
            .at_path(&target.path)
            .filter(|node| matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView))?;
        let wheel = Tumbler::from_node(node);
        let geometry = layout.at_path(&target.path)?.tumbler.as_ref()?;
        let (axis, reversed) = geometry.navigation_axis();
        let index = match key {
            NavigationKey::Left if axis == Orientation::Horizontal => {
                wheel.step(if reversed { 1 } else { -1 })?
            }
            NavigationKey::Right if axis == Orientation::Horizontal => {
                wheel.step(if reversed { -1 } else { 1 })?
            }
            NavigationKey::Up => wheel.step(-1)?,
            NavigationKey::Down => wheel.step(1)?,
            NavigationKey::Home => 0,
            NavigationKey::End => wheel.count().checked_sub(1)?,
            NavigationKey::PageUp => wheel.step(-(geometry.visible as i64))?,
            NavigationKey::PageDown => wheel.step(geometry.visible as i64)?,
            _ => return None,
        };
        let input = ControlInput {
            path: target.path.clone(),
            action: wheel.select(index)?,
        };
        self.interrupt_tumbler_flick();
        Some(input)
    }

    #[doc(hidden)]
    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.reduce_motion = reduced;
        if reduced {
            self.system_back_offset = None;
        }
        if reduced {
            self.system_back_offset = None;
        }
        if reduced
            && self
                .swipe_page_motion
                .as_ref()
                .is_some_and(|motion| motion.settling.is_some())
        {
            self.swipe_page_motion = None;
            self.swipe_commit = None;
        }
    }

    /// Whether the host has requested reduced motion.
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// The pull distance as a fraction of the refresh threshold.
    pub fn pull_to_refresh_progress(&self, node: &Node) -> Option<f32> {
        self.overscroll.refresh_progress(&node.viewport_handle()?)
    }

    pub(super) fn settle_swipe_page(&mut self, now: Instant) -> bool {
        if self.reduce_motion {
            self.swipe_commit = None;
            return self.swipe_page_motion.take().is_some();
        }
        let interval = self.scroll_frame_interval();
        if let Some(motion) = &mut self.swipe_page_motion {
            motion.settle(now, interval);
        }
        false
    }

    pub fn cancel_scroll_gesture(&mut self) {
        self.cancel_scroll_gesture_with_wheel(false);
    }

    /// End scrolling and any retained page preview before hiding the surface.
    #[doc(hidden)]
    pub fn suspend_scroll_motion(&mut self) {
        self.cancel_scroll_gesture();
        self.swipe_page_motion = None;
        self.swipe_commit = None;
    }

    /// End pointer capture while navigating or confirming the active picker.
    #[doc(hidden)]
    pub fn cancel_scroll_gesture_for_picker_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        confirming: bool,
    ) {
        let keep_wheel = self
            .tumbler_flick
            .as_ref()
            .zip(self.active_dialog(layout))
            .is_some_and(|(flick, dialog)| {
                self.time_picker_flick(flick, scene, layout, dialog)
                    && (!confirming
                        || self.focused.as_ref().is_some_and(|target| {
                            self.dialog_button(scene, layout, target)
                                .is_some_and(|input| {
                                    input.action == ControlAction::Dialog(DialogRole::Accept)
                                })
                        }))
            });
        self.cancel_scroll_gesture_with_wheel(keep_wheel);
    }

    fn cancel_scroll_gesture_with_wheel(&mut self, keep_wheel: bool) {
        self.scroll_keyboard_dismissal = false;
        self.settle_swipe_page(Instant::now());
        self.finish_button_contact(ButtonContactSource::Gesture, false);
        if let Some(drag) = self
            .scroll_gesture
            .as_mut()
            .and_then(|gesture| gesture.tumbler.as_mut())
        {
            drag.cancel();
        }
        if !keep_wheel && let Some(mut flick) = self.tumbler_flick.take() {
            flick.interrupt();
        }
        self.swipe_events.extend(
            self.scroll_gesture
                .take()
                .and_then(|gesture| gesture.swipe)
                .and_then(SwipeRoute::cancel),
        );
        self.scroll_fling = None;
        self.host_fling_handoff = None;
        self.viewport_motion.clear();
        self.overscroll.clear();
        self.cancel_touch_delay();
        self.cancel_touch_button_hold();
    }

    pub fn overscroll_frame(&self) -> crate::OverscrollFrame {
        self.overscroll.frame()
    }

    pub fn has_overscroll(&self) -> bool {
        self.overscroll.has_offset()
    }

    pub(crate) fn visual_overscroll(&self, handle: &ViewportHandle, axis: Orientation) -> f32 {
        self.overscroll.visual_offset(handle, axis)
    }

    pub(crate) fn return_viewport_to_bounds(&mut self, target: &ViewportHandle) -> bool {
        let interval = self.scroll_frame_interval();
        self.overscroll
            .return_to_bounds(Instant::now(), Some(target), interval)
    }

    pub(crate) fn cancel_viewport_flick(&mut self, target: &ViewportHandle) -> bool {
        if self.viewport_motion.contains(target) && self.scroll_fling.take().is_some() {
            self.viewport_motion.clear();
            true
        } else {
            false
        }
    }

    pub fn has_pending_swipe_events(&self) -> bool {
        !self.swipe_events.is_empty() || self.scroll_gesture.as_ref().is_some_and(|gesture|
            matches!(&gesture.swipe, Some(SwipeRoute::Captured(target)) if target.cancel_requested()))
    }

    pub fn reconcile_swipe(&mut self, scene: &Node, layout: &LayoutNode) {
        let invalid = self.scroll_gesture.as_ref().is_some_and(|gesture| matches!(&gesture.swipe,
            Some(SwipeRoute::Captured(target)) if target.cancel_requested() || !target.is_live(scene, layout, self)));
        if invalid && let Some(gesture) = &mut self.scroll_gesture {
            self.swipe_events.extend(
                gesture
                    .swipe
                    .replace(SwipeRoute::Cancelled)
                    .and_then(SwipeRoute::cancel),
            );
        }
    }

    pub fn take_swipe_events(&mut self) -> Vec<SwipeDelivery> {
        std::mem::take(&mut self.swipe_events)
    }
}
