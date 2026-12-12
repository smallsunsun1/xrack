use super::*;

impl Interaction {
    pub fn end_scroll_gesture(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
    ) -> ScrollGestureEnd {
        self.end_scroll_gesture_sample(scene, layout, point, now, now)
    }

    /// Measure the release against the last input sample. Animations start when
    /// the host processes the release, after any delay in its input queue.
    pub fn end_scroll_gesture_sample(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        sampled_at: Instant,
        now: Instant,
    ) -> ScrollGestureEnd {
        self.cancel_touch_button_hold();
        if !point.x.is_finite() || !point.y.is_finite() {
            self.cancel_scroll_gesture();
            self.cancel_scroll_table_drag();
            return ScrollGestureEnd::default();
        }
        let scrolled = self.move_scroll_gesture(scene, layout, point, sampled_at);
        if self.scroll_table_drag_claimed() {
            let touch = self.touch_table_drag_claimed();
            let control = if self.scroll_table_selection_claimed() {
                self.finish_table_drag_selection(scene, layout)
            } else {
                self.finish_table_row_move(scene, layout)
            };
            if touch {
                self.pointer_leave();
            }
            return ScrollGestureEnd {
                control,
                ..ScrollGestureEnd::default()
            };
        }
        let Some(mut gesture) = self.scroll_gesture.take() else {
            return ScrollGestureEnd {
                scrolled,
                ..ScrollGestureEnd::default()
            };
        };
        let inside = !gesture.motion.dragging
            && gesture.grab.take_tap().is_some_and(|hit| {
                let (next, projected) = self.hit_at_for_position(
                    scene,
                    layout,
                    point,
                    HitPurpose::Button(xrack_runtime::PointerButton::Primary),
                );
                hit == next
                    && gesture.route.surface.as_deref()
                        == projected.as_ref().map(|projection| &projection.capture)
            });
        self.finish_button_contact(ButtonContactSource::Gesture, inside);
        let tap = inside && !gesture.delay_touch;
        match gesture.swipe {
            Some(SwipeRoute::Captured(target)) => {
                self.swipe_events.push(target.delivery(SwipePhase::Swiped));
                return ScrollGestureEnd::default();
            }
            Some(SwipeRoute::Cancelled) => return ScrollGestureEnd::default(),
            _ => {}
        }
        if gesture.delay_touch && !gesture.motion.dragging {
            self.cancel_touch_delay();
            return ScrollGestureEnd {
                tap: false,
                scrolled,
                control: None,
            };
        }
        if let Some(drag) = gesture.tab_move {
            let control = gesture
                .motion
                .dragging
                .then(|| drag.finish(scene, layout))
                .flatten();
            return ScrollGestureEnd {
                tap,
                scrolled: scrolled || gesture.motion.dragging,
                control,
            };
        }
        if let Some(mut drag) = gesture.tumbler {
            if !gesture.motion.dragging {
                return ScrollGestureEnd {
                    tap,
                    scrolled,
                    control: None,
                };
            }
            let target = drag.target.clone();
            if !self.reduce_motion {
                let velocity = gesture.motion.measured_release_velocity(sampled_at);
                match drag.settle(scene, layout, velocity, now, self.scroll_frame_interval()) {
                    Ok(flick) => {
                        self.set_focus(Some(target));
                        self.tumbler_flick = Some(flick);
                        return ScrollGestureEnd {
                            scrolled: true,
                            ..ScrollGestureEnd::default()
                        };
                    }
                    Err(fallback) => drag = fallback,
                }
            }
            let control = drag.finish(scene, layout);
            if control.is_some() {
                self.set_focus(Some(target));
            }
            return ScrollGestureEnd {
                tap,
                scrolled: true,
                control,
            };
        }
        if let Some(drag) = gesture.switch {
            let control = drag.finish(scene, layout);
            if control.is_some() {
                self.set_focus(Some(drag.target));
            }
            return ScrollGestureEnd {
                tap,
                scrolled: scrolled || drag.position.is_some(),
                control,
            };
        }
        if let Some(swipe) = gesture.drawer {
            let had_preview = swipe.reveal.is_some();
            let control = if gesture.motion.dragging
                && swipe
                    .current(scene, layout, self.active_dialog(layout))
                    .is_some()
            {
                swipe.action(point)
            } else {
                None
            };
            return ScrollGestureEnd {
                tap,
                scrolled: scrolled || had_preview,
                control,
            };
        }
        if let Some(swipe) = gesture.swipe_delegate {
            let control = swipe.finish(scene, layout, point);
            if control.is_some() {
                self.set_focus(Some(swipe.target.clone()));
            }
            return ScrollGestureEnd {
                tap,
                scrolled: scrolled || swipe.has_preview(),
                control,
            };
        }
        if gesture.motion.dragging
            && let Some(page) = gesture.pages.into_iter().next()
        {
            let control = page.action(
                scene,
                layout,
                gesture.motion.position(),
                gesture.motion.measured_release_velocities(sampled_at),
            );
            if control.is_some()
                && let Some(motion) = &self.swipe_page_motion
            {
                self.swipe_commit = Some((motion.page.clone(), motion.fraction));
            }
            let cleared = self.settle_swipe_page(now);
            return ScrollGestureEnd {
                tap,
                scrolled: scrolled || cleared,
                control,
            };
        }
        let transformed = gesture.route.axes.iter().flatten().any(|target| {
            layout
                .at_path(&target.path)
                .is_some_and(|item| !item.world_transform().is_identity())
        });
        let mut axes = if transformed {
            [true, true]
        } else {
            gesture.route.axes.each_ref().map(|axis| {
                axis.as_ref()
                    .is_some_and(|target| target.resolve(scene, layout).is_some())
            })
        };
        let elastic_axes = [Orientation::Horizontal, Orientation::Vertical]
            .map(|axis| self.overscroll.owns_axis(axis));
        if gesture.motion.dragging
            && gesture.route.pan_device == PanDevice::Touch
            && let Some(owner) = self.overscroll.armed_refresh()
        {
            self.refresh_request = Some(owner.clone());
        }
        if transformed && elastic_axes.contains(&true) {
            axes = [false; 2];
        } else {
            for ((axis, elastic), handed_off) in
                axes.iter_mut().zip(elastic_axes).zip(gesture.host_boundary)
            {
                *axis &= !elastic && !handed_off;
            }
        }
        let interval = self.scroll_frame_interval();
        let rebounded = self.overscroll.return_to_bounds(now, None, interval);
        self.scroll_fling =
            gesture
                .motion
                .finish(sampled_at, now, axes)
                .map(|motion| ScrollFling {
                    route: gesture.route,
                    host_axes: std::array::from_fn(|i| {
                        gesture.host_axes[i] && motion.velocity()[i] != 0.0
                    }),
                    motion,
                    transformed,
                });
        if self.scroll_fling.is_some() {
            if !transformed {
                self.viewport_motion.retain_axes(axes);
            }
            self.viewport_motion.set_phase(ViewportMotion::Flicking);
        } else {
            self.viewport_motion.clear();
        }
        ScrollGestureEnd {
            tap,
            scrolled: scrolled || rebounded,
            control: None,
        }
    }

    pub fn advance_scroll_motion(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        let interval = self.scroll_frame_interval();
        let rebounded = self.overscroll.advance(now, interval);
        let tab_scroll = self.advance_tab_drag_scroll(scene, layout, now);
        let swipe_scroll = self
            .swipe_page_motion
            .as_mut()
            .is_some_and(|motion| motion.advance(now, interval));
        if swipe_scroll
            && self
                .swipe_page_motion
                .as_ref()
                .is_some_and(|motion| motion.wake.is_none())
        {
            self.swipe_page_motion = None;
            self.swipe_commit = None;
        }
        self.advance_flick(scene, layout, now) || rebounded || tab_scroll || swipe_scroll
    }

    fn advance_tab_drag_scroll(&mut self, scene: &Node, layout: &LayoutNode, now: Instant) -> bool {
        let Some(drag) = self
            .scroll_gesture
            .as_mut()
            .and_then(|gesture| gesture.tab_move.as_mut())
        else {
            return false;
        };
        if !drag.wake.is_some_and(|deadline| deadline <= now) {
            return false;
        }
        let Some((axis, offset)) = drag.scroll_target(scene, layout) else {
            drag.wake = None;
            return false;
        };
        drag.wake = Some(now + SCROLL_FRAME_INTERVAL);
        let offsets = match axis {
            Orientation::Horizontal => &mut self.horizontal_scroll_offsets,
            Orientation::Vertical => &mut self.scroll_offsets,
        };
        offsets.insert(drag.path().to_vec(), offset);
        true
    }

    pub fn tab_move_active(&self) -> bool {
        self.scroll_gesture
            .as_ref()
            .is_some_and(|gesture| gesture.motion.dragging && gesture.tab_move.is_some())
    }

    pub fn tab_move_marker(&self, bar: &Node, item: &LayoutNode, path: &[usize]) -> Option<Rect> {
        let gesture = self.scroll_gesture.as_ref()?;
        let drag = gesture.tab_move.as_ref()?;
        (gesture.motion.dragging && drag.path() == path).then_some(())?;
        drag.marker(bar, item)
    }
}
