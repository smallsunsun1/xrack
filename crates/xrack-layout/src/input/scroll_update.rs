use super::*;

impl Interaction {
    pub(super) fn scroll_captured(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        route: &ScrollRoute,
        delta: Point,
        flicking: bool,
        host_axes: [bool; 2],
    ) -> ([AxisMotion; 2], MotionOwners) {
        let mut owners = MotionOwners::new();
        if !self.scroll_route_is_current(scene, layout, route) {
            return ([AxisMotion::default(); 2], owners);
        }
        let moved = std::array::from_fn(|index| {
            let Some(target) = &route.axes[index] else {
                return AxisMotion::default();
            };
            if flicking && self.overscroll.owns_axis(target.orientation) {
                return AxisMotion::default();
            }
            let Some((_, item)) = target.resolve(scene, layout) else {
                return AxisMotion::default();
            };
            let Some(delta) = item.map_delta_from_window(delta) else {
                return AxisMotion::default();
            };
            let movement = [delta.x, delta.y][index];
            if movement == 0.0 {
                return AxisMotion::default();
            }
            let path = &target.path;
            let host_scale = host_axes[index]
                .then(|| item.world_transform().axis_scales())
                .flatten()
                .map(|scales| scales[index]);
            let mut result = self.consume_scroll(
                layout,
                path,
                route.input_scope().len(),
                movement,
                target.orientation,
                ScrollInput::Pan {
                    device: route.pan_device,
                    owners: &mut owners,
                    flicking,
                    yields_to_host: host_scale.is_some(),
                    touch_scene: (!flicking
                        && route.pan_device == PanDevice::Touch
                        && movement.abs() >= [delta.y, delta.x][index].abs())
                    .then_some(scene),
                },
            );
            if let Some(scale) = host_scale {
                let unconsumed = result.remaining * scale;
                let total = movement * scale;
                result.host_scroll = Some((total - unconsumed, unconsumed));
            }
            result
        });
        (moved, owners)
    }

    pub(super) fn take_drag_overscroll(
        &mut self,
        layout: &LayoutNode,
        axes: &[Option<ScrollTarget>; 2],
        scope_len: usize,
        device: PanDevice,
    ) -> Overscroll {
        let mut overscroll = std::mem::take(&mut self.overscroll);
        overscroll.clear_refresh();
        overscroll.resume_drag(|axis, handle| {
            let Some(target) = &axes[usize::from(axis == Orientation::Vertical)] else {
                return false;
            };
            (scope_len..=target.path.len()).rev().any(|depth| {
                layout.at_path(&target.path[..depth]).is_some_and(|item| {
                    item.visible
                        && item.enabled
                        && item.accepts_pan(axis, device)
                        && item.viewport_handle().as_ref() == Some(handle)
                        && item
                            .elastic_options()
                            .is_some_and(|options| options.behavior.allows_overshoot(false))
                })
            })
        });
        overscroll
    }

    pub fn move_scroll_gesture(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
    ) -> bool {
        self.scroll_keyboard_dismissal = false;
        if !point.x.is_finite() || !point.y.is_finite() {
            return false;
        }
        let claimed = self.advance_table_touch_hold(scene, layout, now);
        let wake = self
            .table_row_move
            .as_mut()
            .filter(|drag| drag.touch)
            .map(|drag| &mut drag.scroll_wake)
            .or_else(|| {
                self.table_drag_selection
                    .as_mut()
                    .filter(|drag| drag.scroll_capture)
                    .map(|drag| &mut drag.scroll_wake)
            });
        if let Some(wake) = wake {
            if self.pointer == Some(point) {
                return claimed;
            }
            self.pointer = Some(point);
            wake.get_or_insert(now + SCROLL_FRAME_INTERVAL);
            return true;
        }
        let Some(mut gesture) = self.scroll_gesture.take() else {
            return false;
        };
        gesture.host_scroll = [0.0; 4];
        if gesture.touch_point.is_some() {
            gesture.touch_point = Some(point);
        }
        let window = point;
        let routed = gesture
            .route
            .surface
            .as_deref()
            .map_or(Some(window), |surface| {
                self.sample_scene_texture(
                    surface,
                    scene,
                    layout,
                    window,
                    xrack_runtime::PointerButton::Primary,
                )
            });
        let Some(point) = routed.filter(|_| {
            self.scroll_route_is_current(scene, layout, &gesture.route)
                && gesture.popup == (self.menu_open(), self.choice_open())
        }) else {
            self.viewport_motion.clear();
            let cleared = self.overscroll.clear() | self.swipe_page_motion.take().is_some();
            self.swipe_events
                .extend(gesture.swipe.take().and_then(SwipeRoute::cancel));
            self.cancel_touch_delay();
            self.cancel_touch_button_hold();
            let canceled_contact = self.finish_button_contact(ButtonContactSource::Gesture, false);
            let tumbler_cleared = gesture.tumbler.is_some_and(|mut drag| drag.cancel());
            return cleared
                || canceled_contact
                || (gesture.motion.dragging && gesture.route.surface.is_some())
                || tumbler_cleared
                || (gesture.motion.dragging && gesture.tab_move.is_some())
                || gesture.switch.is_some_and(|drag| drag.position.is_some())
                || gesture
                    .swipe_delegate
                    .is_some_and(|drag| drag.has_preview());
        };
        if gesture.delay_touch
            && let Some(hold) = &mut self.delay_hold
            && matches!(hold.source, DelaySource::Touch(_))
        {
            hold.source = DelaySource::Touch(window);
            if !layout
                .at_path(&hold.target.path)
                .is_some_and(|item| item.contains_subtree_point(point))
            {
                self.cancel_delay();
            }
        }
        if let Some(repeat) = &mut self.button_hold
            && matches!(repeat.source, DelaySource::Touch(_))
        {
            repeat.source = DelaySource::Touch(window);
            if repeat.moved_too_far(window)
                || !layout
                    .at_path(&repeat.target.path)
                    .is_some_and(|item| item.contains_subtree_point(point))
            {
                self.cancel_touch_button_hold();
            }
        }
        let was_dragging = gesture.motion.dragging;
        if gesture.route.mouse_viewport && !was_dragging {
            let delta = gesture.motion.delta_to(point);
            let [x, y] = gesture.route.axes.each_ref().map(|target| {
                let Some(target) = target else {
                    return 0.0;
                };
                let Some((_, item)) = target.resolve(scene, layout) else {
                    return 0.0;
                };
                if !item.accepts_pan(target.orientation, PanDevice::LeftMouse) {
                    return 0.0;
                }
                item.map_delta_from_window(delta)
                    .map_or(0.0, |local| match target.orientation {
                        Orientation::Horizontal => local.x,
                        Orientation::Vertical => local.y,
                    })
            });
            if x.hypot(y) < DRAG_THRESHOLD {
                self.scroll_gesture = Some(gesture);
                return false;
            }
        }
        let elastic_frame = self.overscroll.frame();
        let window_distance = gesture.route.surface.as_ref().map(|_| {
            (gesture.window_origin.x - window.x).hypot(gesture.window_origin.y - window.y)
        });
        let movement = gesture.motion.update(point, now, window_distance);
        if gesture.motion.dragging && gesture.grab.exclusive.is_none() {
            let (observers, _) = gesture.grab.claim(());
            if !observers.is_empty() {
                self.finish_button_contact(ButtonContactSource::Gesture, false);
            }
        }
        let scrolled = movement.is_some_and(|delta| {
            if let Some(pan) = &mut gesture.menu_pan {
                return self
                    .menu
                    .as_mut()
                    .is_some_and(|menu| pan.advance(menu, scene, layout, delta.y));
            }
            if let Some(pan) = &mut gesture.choice_pan {
                return self
                    .choice
                    .as_mut()
                    .is_some_and(|popup| pan.advance(popup, scene, layout, delta.y));
            }
            let table_gesture = gesture.table_gesture.take();
            self.finish_button_contact(ButtonContactSource::Gesture, false);
            self.cancel_touch_button_hold();
            if let Some(hold) = table_gesture.filter(|hold| hold.deadline.is_none())
                && let PendingTableAction::Select(mut drag) = hold.drag
            {
                drag.claimed = true;
                drag.touch = true;
                drag.scroll_capture = true;
                if self.table_drag_route(scene, layout, &drag, point).is_some() {
                    self.cancel_touch_delay();
                    self.overscroll.clear();
                    self.viewport_motion.clear();
                    self.capture_table_selection(drag);
                    self.pointer = Some(point);
                    return self.move_table_drag_selection(layout, now);
                }
            }
            if gesture.route.mouse_viewport && !was_dragging {
                let overscroll = self.take_drag_overscroll(
                    layout,
                    &gesture.route.axes,
                    gesture.route.scope.len(),
                    gesture.route.pan_device,
                );
                self.cancel_press();
                self.overscroll = overscroll;
                self.pointer_leave();
            }
            if gesture.delay_touch {
                self.cancel_touch_delay();
            }
            if let Some(drag) = &mut gesture.tab_move {
                if was_dragging || drag.accepts_direction(scene, layout, point) {
                    return drag.update(scene, layout, point, now);
                }
                gesture.tab_move = None;
            }
            if let Some(drag) = &mut gesture.tumbler {
                if let Some(local) = layout
                    .at_path(&drag.target.path)
                    .and_then(|item| item.map_from_window(point))
                    && (was_dragging || drag.accepts_direction(local))
                {
                    return drag.update(scene, layout, local);
                }
                gesture.tumbler = None;
            }
            if let Some(drag) = &mut gesture.switch {
                if was_dragging || drag.accepts_direction(layout, point) {
                    return drag.move_thumb(scene, layout, point);
                }
                gesture.switch = None;
            }
            if !was_dragging && let Some(swipe) = &gesture.drawer {
                let (distance, across) = swipe.movement(point);
                if distance <= across {
                    gesture.drawer = None;
                }
            }
            if let Some(swipe) = &mut gesture.drawer {
                gesture.swipe_delegate = None;
                if swipe
                    .current(scene, layout, self.active_dialog(layout))
                    .is_some()
                {
                    return swipe.update(point);
                }
                return gesture
                    .drawer
                    .take()
                    .is_some_and(|swipe| swipe.reveal.is_some());
            }
            if !was_dragging
                && gesture.swipe_delegate.as_ref().is_some_and(|swipe| {
                    layout
                        .at_path(&swipe.target.path)
                        .and_then(|item| item.map_from_window(point))
                        .is_none_or(|local| !swipe.accepts_direction(local))
                })
            {
                gesture.swipe_delegate = None;
            }
            if let Some(swipe) = &mut gesture.swipe_delegate {
                return layout
                    .at_path(&swipe.target.path)
                    .and_then(|item| item.map_from_window(point))
                    .is_some_and(|local| swipe.update(scene, layout, local));
            }
            if self.move_custom_swipe(scene, layout, &mut gesture.swipe, point) {
                return false;
            }
            if !was_dragging {
                let selected = gesture.pages.iter().position(|page| {
                    let Some(local) = layout
                        .at_path(&page.target.path)
                        .and_then(|item| item.map_from_window(point))
                    else {
                        return false;
                    };
                    let (distance, across) = page.movement(local);
                    let forward = distance > 0.0;
                    distance.abs() > across
                        && page.destination(forward).is_some()
                        && !self.page_scroll_can_move(scene, layout, &gesture.route, page, forward)
                });
                if let Some(index) = selected {
                    gesture.pages.swap(0, index);
                    gesture.pages.truncate(1);
                } else {
                    gesture.pages.clear();
                }
            }
            if let Some(page) = gesture.pages.first() {
                return self.update_swipe_page_motion(page, scene, layout, point);
            }
            let (moved, owners) = self.scroll_captured(
                scene,
                layout,
                &gesture.route,
                delta,
                false,
                gesture.host_axes,
            );
            for (index, axis) in moved.iter().enumerate() {
                if let Some((consumed, unconsumed)) = axis.host_scroll {
                    gesture.host_scroll[index] = consumed;
                    gesture.host_scroll[index + 2] = unconsumed;
                    gesture.host_boundary[index] = unconsumed.abs() > 0.001;
                }
            }
            self.scroll_keyboard_dismissal = moved.iter().any(|axis| axis.dismiss_keyboard);
            if moved.into_iter().any(AxisMotion::changed) {
                self.viewport_motion
                    .update(owners, ViewportMotion::Dragging);
                true
            } else {
                false
            }
        });
        if !self.scroll_table_selection_claimed() {
            self.scroll_gesture = Some(gesture);
        }
        scrolled || elastic_frame != self.overscroll.frame()
    }

    /// Whether the last direct scroll movement reached an opt-in viewport.
    #[doc(hidden)]
    pub fn take_scroll_keyboard_dismissal(&mut self) -> bool {
        std::mem::take(&mut self.scroll_keyboard_dismissal)
    }

    /// Axes eligible to share with a native scroll parent. An empty axis set
    /// means the current touch is observing a tap and the parent can intercept.
    #[doc(hidden)]
    pub fn touch_scroll_axes(&self, scene: &Node, layout: &LayoutNode) -> Option<[bool; 2]> {
        let gesture = self.scroll_gesture.as_ref()?;
        let route = &gesture.route;
        if self.button_hold.is_some()
            || gesture.touch_point.is_none()
            || !route.scope.is_empty()
            || route.surface.is_some()
            || gesture.popup != (false, false)
            || gesture.drawer.is_some()
            || !gesture.pages.is_empty()
            || gesture.tumbler.is_some()
            || gesture.tab_move.is_some()
            || gesture.switch.is_some()
            || gesture.swipe_delegate.is_some()
            || gesture.swipe.is_some()
            || gesture.delay_touch
            || gesture.table_gesture.is_some()
            || !matches!(
                gesture.grab.first_observer(),
                Some(Hit::None | Hit::Target(_))
            )
        {
            return None;
        }
        let axes = route.axes.each_ref().map(|axis| {
            axis.as_ref()
                .and_then(|target| target.resolve(scene, layout))
                .is_some_and(|(_, item)| item.world_transform().axis_scales().is_some())
        });
        (axes.contains(&true) || route.axes.iter().all(Option::is_none)).then_some(axes)
    }

    #[doc(hidden)]
    pub fn set_host_scroll_axes(&mut self, axes: [bool; 2]) {
        if let Some(gesture) = &mut self.scroll_gesture {
            gesture.host_axes = axes;
            gesture.host_boundary = [false; 2];
            gesture.host_scroll = [0.0; 4];
        }
    }

    #[doc(hidden)]
    pub fn take_host_scroll(&mut self) -> [f32; 4] {
        self.scroll_gesture
            .as_mut()
            .map_or([0.0; 4], |gesture| std::mem::take(&mut gesture.host_scroll))
    }

    #[doc(hidden)]
    pub fn host_scroll_fling(&self, now: Instant) -> [f32; 2] {
        let Some(gesture) = &self.scroll_gesture else {
            return [0.0; 2];
        };
        let Some(velocity) = gesture.motion.measured_release_velocity(now) else {
            return [0.0; 2];
        };
        let [x, y] = gesture.host_boundary;
        [
            if x { velocity.x } else { 0.0 },
            if y { velocity.y } else { 0.0 },
        ]
    }

    /// Whether a host handoff is still possible and the last handoff sample,
    /// containing remaining distance followed by velocity in window coordinates.
    #[doc(hidden)]
    pub fn take_host_fling_handoff(&mut self) -> (bool, Option<[f32; 4]>) {
        let pending = self
            .scroll_fling
            .as_ref()
            .is_some_and(|fling| fling.host_axes.contains(&true));
        (pending, self.host_fling_handoff.take())
    }

    #[doc(hidden)]
    pub fn cancel_host_fling_handoff(&mut self) {
        self.host_fling_handoff = None;
        if let Some(fling) = &mut self.scroll_fling {
            fling.host_axes = [false; 2];
        }
    }

    fn update_swipe_page_motion(
        &mut self,
        page: &PageSwipe,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> bool {
        let preview = (|| {
            let (view, item) = page.view(scene, layout)?;
            let duration = Duration::from_millis(view.int("transition-duration")?.max(0) as u64);
            if duration.is_zero() {
                return None;
            }
            let handle = view.swipe_preview_handle()?;
            let (distance, _) = page.movement(item.map_from_window(point)?);
            let extent = match page.target.orientation {
                Orientation::Horizontal => item.bounds.width,
                Orientation::Vertical => item.bounds.height,
            };
            if extent <= 0.0 || distance == 0.0 {
                return None;
            }
            let destination = page.live_destination(view, distance > 0.0)?;
            Some((
                handle,
                destination,
                (distance / extent).clamp(-1.0, 1.0),
                duration,
            ))
        })();
        let Some((handle, destination, fraction, duration)) = preview else {
            return self.swipe_page_motion.take().is_some();
        };
        if self
            .swipe_page_motion
            .as_ref()
            .is_some_and(|motion| motion.lease.0 != handle)
        {
            self.swipe_page_motion = None;
        }
        let motion = self
            .swipe_page_motion
            .get_or_insert_with(|| SwipePageMotion {
                page: page.clone(),
                lease: Rc::new(SwipePreviewLease(handle.clone())),
                fraction: 0.0,
                duration,
                settling: None,
                wake: None,
            });
        let changed = motion.fraction != fraction || motion.settling.is_some();
        motion.page = page.clone();
        motion.fraction = fraction;
        motion.duration = duration;
        motion.settling = None;
        motion.wake = None;
        handle.request(
            (page.current.index, page.current.identity.clone()),
            (destination.index, destination.identity.clone()),
        );
        changed
    }

    #[doc(hidden)]
    pub fn swipe_page_motion(&self, path: &[usize]) -> Option<(usize, f32, Orientation)> {
        let motion = self.swipe_page_motion.as_ref()?;
        (motion.page.target.path == path).then_some(())?;
        let to = motion.page.destination(motion.fraction > 0.0)?;
        Some((to.index, motion.fraction, motion.page.target.orientation))
    }

    pub(crate) fn swipe_commit_fraction(&self, path: &[usize], old: &Node, new: &Node) -> f32 {
        let Some((page, fraction)) = &self.swipe_commit else {
            return 0.0;
        };
        let Some((slot, _)) = old
            .stack_view()
            .swipe_preview
            .as_ref()
            .and_then(|preview| preview.page.as_ref())
        else {
            return 0.0;
        };
        if page.target.path != path
            || group_index(old) != Some(page.current.index)
            || !page.current.matches(old)
        {
            return 0.0;
        }
        page.destination(*fraction > 0.0)
            .filter(|to| to.index == *slot && group_index(new) == Some(to.index) && to.matches(new))
            .map_or(0.0, |_| *fraction)
    }

    fn move_custom_swipe(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        swipe: &mut Option<SwipeRoute>,
        point: Point,
    ) -> bool {
        if matches!(swipe, Some(SwipeRoute::Pending(_)))
            && let Some(SwipeRoute::Pending(targets)) = swipe.take()
        {
            // Candidates are collected deepest first. max_by_key keeps the last
            // equal candidate, so visit ancestors first to preserve inner ties.
            *swipe = targets
                .into_iter()
                .rev()
                .filter(|target| target.accepts(scene, layout, self, point))
                .max_by_key(SwipeTarget::priority)
                .map(SwipeRoute::Captured);
        }
        match swipe {
            Some(SwipeRoute::Captured(target))
                if target.is_live(scene, layout, self) && !target.cancel_requested() =>
            {
                self.swipe_events.extend(target.update(point));
                true
            }
            Some(SwipeRoute::Captured(_)) => {
                self.swipe_events.extend(
                    swipe
                        .replace(SwipeRoute::Cancelled)
                        .and_then(SwipeRoute::cancel),
                );
                true
            }
            Some(SwipeRoute::Cancelled) => true,
            _ => false,
        }
    }
}
