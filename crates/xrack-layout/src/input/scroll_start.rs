use super::*;

impl Interaction {
    /// Arm a left-button pan after ordinary press handling. The press stays
    /// with its original control until movement crosses the drag threshold.
    pub fn arm_mouse_viewport_pan(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
    ) -> bool {
        if self.press_origin != Some(point)
            || self.drag.is_some()
            || self.split_resize_active()
            || self.scroll_bar_press.is_some()
            || self.table_resize.is_some()
            || self.table_row_resize.is_some()
            || self.table_column_move.is_some()
            || self.table_row_move.is_some()
            || self.pressed_table_column.is_some()
            || self.menu_open()
            || self.choice_open()
        {
            return false;
        }
        let hit = self.hit_at(scene, layout, point);
        let hit_path = match &hit {
            Hit::None => None,
            Hit::Target(target)
                if scene.at_path(&target.path).is_some_and(|node| {
                    matches!(
                        node.kind,
                        ItemKind::Button
                            | ItemKind::ToolButton
                            | ItemKind::RoundButton
                            | ItemKind::TouchArea
                            | ItemKind::ListRow
                            | ItemKind::ListView
                            | ItemKind::GridView
                            | ItemKind::StandardListView
                            | ItemKind::TableView
                            | ItemKind::TreeView
                    ) || is_toggle(node.kind)
                }) =>
            {
                Some(target.path.as_slice())
            }
            _ => return false,
        };
        let scope = self.pointer_scope(layout, point).to_vec();
        let orientations = [Orientation::Horizontal, Orientation::Vertical];
        let can_pan = |item: &LayoutNode, axis| {
            item.accepts_pan(axis, PanDevice::LeftMouse)
                && item
                    .scroll_on(axis)
                    .is_some_and(|scroll| scroll.max_offset > 0.0)
        };
        let Some(path) = Self::scroll_path(layout, point, &scope, |path, item| {
            hit_path.is_none_or(|target| target.starts_with(path))
                && orientations.into_iter().any(|axis| can_pan(item, axis))
        }) else {
            return false;
        };
        let axes = orientations.map(|orientation| {
            (scope.len()..=path.len()).rev().find_map(|depth| {
                let path = &path[..depth];
                let item = layout.at_path(path)?;
                let node = scene.at_path(path)?;
                can_pan(item, orientation).then(|| ScrollTarget {
                    path: path.to_vec(),
                    orientation,
                    row_key: scene.row_key_at(path),
                    id: ElementId::of(node),
                })
            })
        });
        self.scroll_gesture = Some(ScrollGesture {
            route: ScrollRoute {
                scope_row: scene.row_key_at(&scope),
                scope_id: scene.at_path(&scope).and_then(ElementId::of),
                scope,
                axes,
                mouse_viewport: true,
                pan_device: PanDevice::LeftMouse,
                surface: None,
            },
            motion: DragMotion::new(point, now),
            host_axes: [false; 2],
            host_boundary: [false; 2],
            host_scroll: [0.0; 4],
            grab: ContactGrab::default(),
            window_origin: point,
            touch_point: None,
            popup: (false, false),
            menu_pan: None,
            choice_pan: None,
            drawer: None,
            pages: Vec::new(),
            tumbler: None,
            tab_move: None,
            switch: None,
            swipe_delegate: None,
            swipe: None,
            delay_touch: false,
            table_gesture: None,
        });
        true
    }

    pub fn mouse_viewport_pan_claimed(&self) -> bool {
        self.scroll_gesture
            .as_ref()
            .is_some_and(|gesture| gesture.route.mouse_viewport && gesture.motion.dragging)
    }

    /// Capture scroll owners at contact start. Touches become taps only on release.
    pub fn begin_scroll_gesture(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
        kind: ScrollGestureKind,
    ) -> bool {
        self.begin_scroll_gesture_with_selection(scene, layout, point, now, kind, false)
    }

    #[doc(hidden)]
    pub fn begin_scroll_gesture_with_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        now: Instant,
        kind: ScrollGestureKind,
        additive: bool,
    ) -> bool {
        self.scroll_keyboard_dismissal = false;
        self.swipe_commit = None;
        if !point.x.is_finite() || !point.y.is_finite() {
            return false;
        }
        let (hit, projected) = self.hit_at_for_position(
            scene,
            layout,
            point,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        );
        let window = point;
        let point = projected.as_ref().map_or(window, |surface| surface.point);
        // Let the time picker's footer receive a tap even while its wheel moves.
        let picker_button = match (&hit, &self.tumbler_flick) {
            (Hit::Target(target), Some(flick)) => self
                .dialog_button(scene, layout, target)
                .is_some_and(|button| self.time_picker_flick(flick, scene, layout, &button.path)),
            _ => false,
        };
        let tumbler_interrupted = !picker_button && self.interrupt_tumbler_flick();
        let interrupted = tumbler_interrupted
            || self.scroll_fling.is_some()
            || self.overscroll.deadline().is_some();
        self.scroll_fling = None;
        self.host_fling_handoff = None;
        if interrupted {
            self.viewport_motion.clear();
        }
        let touch = kind == ScrollGestureKind::Touch;
        if matches!(
            kind,
            ScrollGestureKind::Touch | ScrollGestureKind::MouseControl
        ) && !interrupted
            && projected.is_none()
            && self.start_table_selection_handle(scene, layout, window, touch, true)
        {
            return true;
        }
        let popup = (self.menu_open(), self.choice_open());
        let scope = self.pointer_scope(layout, window).to_vec();
        let input_scope = projected
            .as_ref()
            .map_or(scope.as_slice(), |surface| surface.capture.source_path());
        if !popup.0 && !popup.1 && matches!(hit, Hit::StackSlide) {
            return false;
        }
        if kind == ScrollGestureKind::MouseControl
            && !popup.0
            && !popup.1
            && let Hit::Target(target) = &hit
            && split_target(target, scene, layout).is_some()
        {
            return false;
        }
        let tumbler = match &hit {
            Hit::Target(target) | Hit::ControlPart(target, _) if !popup.0 && !popup.1 => scene
                .at_path(&target.path)
                .zip(layout.at_path(&target.path))
                .and_then(|(node, item)| {
                    matches!(
                        node.kind.behavior(),
                        xrack_runtime::ControlBehavior::WheelSelection
                    )
                    .then_some(())?;
                    TumblerDrag::new(target.clone(), node, item, item.map_from_window(point)?)
                }),
            _ => None,
        };
        if kind == ScrollGestureKind::MouseTumbler && tumbler.is_none() {
            return false;
        }
        let tab_move = match &hit {
            Hit::Target(target)
                if popup == (false, false)
                    && matches!(
                        kind,
                        ScrollGestureKind::Touch | ScrollGestureKind::MouseControl
                    ) =>
            {
                TabDrag::new(target, scene, layout, point)
            }
            _ => None,
        };
        let switch = match &hit {
            Hit::Target(target)
                if popup == (false, false)
                    && matches!(
                        kind,
                        ScrollGestureKind::Touch | ScrollGestureKind::MouseControl
                    ) =>
            {
                scene
                    .at_path(&target.path)
                    .zip(layout.at_path(&target.path))
                    .and_then(|(node, item)| SwitchDrag::new(target.clone(), node, item, point))
            }
            _ => None,
        };
        let swipe_delegate = match &hit {
            Hit::Target(target)
                if !popup.0 && !popup.1 && kind != ScrollGestureKind::MouseTumbler =>
            {
                (input_scope.len()..=target.path.len())
                    .rev()
                    .find_map(|depth| {
                        let path = &target.path[..depth];
                        let node = scene.interactive_at_path(path)?;
                        let item = layout.at_path(path)?;
                        let ancestor = Target::from_node(
                            path.to_vec(),
                            node,
                            focusable(node),
                            scene.row_key_at(path),
                        );
                        SwipeDrag::new(ancestor, node, item, item.map_from_window(point)?)
                    })
            }
            _ => None,
        };
        let table_gesture = match &hit {
            Hit::Target(target)
                if !interrupted
                    && projected.is_none()
                    && popup == (false, false)
                    && matches!(
                        kind,
                        ScrollGestureKind::Touch | ScrollGestureKind::MouseControl
                    ) =>
            {
                self.table_gesture_at(scene, layout, target, point, touch, now, additive)
            }
            _ => None,
        };
        let swipe = (!popup.0
            && !popup.1
            && projected.is_none()
            && tumbler.is_none()
            && tab_move.is_none()
            && swipe_delegate.is_none()
            && table_gesture
                .as_ref()
                .is_none_or(|hold| touch && hold.deadline.is_some())
            && matches!(
                kind,
                ScrollGestureKind::Touch | ScrollGestureKind::MouseControl
            ))
        .then(|| self.swipe_route(scene, layout, point, &hit))
        .flatten();
        if kind == ScrollGestureKind::MouseControl
            && tumbler.is_none()
            && tab_move.is_none()
            && switch.is_none()
            && swipe_delegate.is_none()
            && swipe.is_none()
            && table_gesture.is_none()
        {
            return false;
        }
        let left_mouse_pan =
            kind == ScrollGestureKind::MouseControl && (swipe.is_some() || table_gesture.is_some());
        let pan_device = match kind {
            ScrollGestureKind::Touch => PanDevice::Touch,
            ScrollGestureKind::MouseControl if left_mouse_pan => PanDevice::LeftMouse,
            _ => PanDevice::MiddleMouse,
        };
        let pages = if popup.0 || popup.1 || left_mouse_pan {
            Vec::new()
        } else {
            Self::page_swipes(scene, layout, point, input_scope, &hit)
        };
        let drawer = if popup.0
            || popup.1
            || left_mouse_pan
            || projected.is_some()
            || self.popup_at(layout, window).is_some()
        {
            None
        } else {
            self.drawer_swipe(scene, layout, point)
        };
        let axes = [Orientation::Horizontal, Orientation::Vertical].map(|orientation| {
            if popup.0 || popup.1 {
                return None;
            }
            let path = Self::scroll_path(layout, point, input_scope, |path, item| {
                item.accepts_pan(orientation, pan_device)
                    && item.scroll_on(orientation).is_some_and(|scroll| {
                        scroll.max_offset > 0.0
                            || (touch
                                && scene.at_path(path).is_some_and(|node| {
                                    node.boolean("dismiss-keyboard-on-drag", false)
                                        || (orientation == Orientation::Vertical
                                            && node.can_pull_to_refresh())
                                }))
                    })
            })?;
            let row_key = scene.row_key_at(&path);
            let id = ElementId::of(scene.at_path(&path)?);
            Some(ScrollTarget {
                path,
                orientation,
                row_key,
                id,
            })
        });
        if kind == ScrollGestureKind::MousePan
            && drawer.is_none()
            && pages.is_empty()
            && tumbler.is_none()
            && tab_move.is_none()
            && swipe_delegate.is_none()
            && axes.iter().all(Option::is_none)
        {
            return false;
        }
        let delay_target = match &hit {
            Hit::Target(target) if kind == ScrollGestureKind::Touch && !popup.0 && !popup.1 => {
                scene
                    .at_path(&target.path)
                    .filter(|node| {
                        matches!(item_paint(node), ItemPaint::Button(ButtonStyle::Delay))
                            && !node.boolean("checked", false)
                    })
                    .map(|_| target.clone())
            }
            _ => None,
        };
        let repeat_target = match &hit {
            Hit::Target(target)
                if kind == ScrollGestureKind::Touch && !interrupted && popup == (false, false) =>
            {
                Some(target.clone())
            }
            _ => None,
        };
        let tap = (kind != ScrollGestureKind::MousePan && !interrupted).then_some(hit);
        let overscroll = if drawer.is_none()
            && pages.is_empty()
            && tumbler.is_none()
            && tab_move.is_none()
            && switch.is_none()
            && swipe_delegate.is_none()
            && swipe.is_none()
        {
            self.take_drag_overscroll(layout, &axes, input_scope.len(), pan_device)
        } else {
            Overscroll::default()
        };
        let picker_flick = if picker_button {
            self.tumbler_flick.take()
        } else {
            None
        };
        self.cancel_press();
        self.tumbler_flick = picker_flick;
        self.overscroll = overscroll;
        self.pointer_leave();
        let delay_touch = delay_target.is_some_and(|target| {
            self.set_focus(Some(target.clone()));
            self.begin_delay(scene, layout, target, DelaySource::Touch(window), now)
        });
        if let Some(target) = repeat_target {
            self.begin_button_hold(scene, layout, target, DelaySource::Touch(window), now);
        }
        if popup == (false, false)
            && let Some(Hit::Target(target)) = &tap
        {
            self.start_button_contact(scene, target.clone(), ButtonContactSource::Gesture);
        }
        let menu_pan = if touch {
            self.menu
                .as_ref()
                .and_then(|menu| menu.pan_at(scene, layout, point))
        } else {
            None
        };
        let choice_pan = if touch {
            self.choice
                .as_ref()
                .and_then(|choice| choice.pan_at(scene, layout, point))
        } else {
            None
        };
        let mut grab = ContactGrab::default();
        if let Some(tap) = tap {
            grab.observe(tap);
        }
        self.scroll_gesture = Some(ScrollGesture {
            route: ScrollRoute {
                scope_row: scene.row_key_at(&scope),
                scope_id: scene.at_path(&scope).and_then(ElementId::of),
                scope,
                axes,
                mouse_viewport: false,
                pan_device,
                surface: projected.map(|surface| Box::new(surface.capture)),
            },
            motion: DragMotion::new(point, now),
            host_axes: [false; 2],
            host_boundary: [false; 2],
            host_scroll: [0.0; 4],
            grab,
            window_origin: window,
            touch_point: (kind == ScrollGestureKind::Touch).then_some(window),
            popup,
            menu_pan,
            choice_pan,
            drawer,
            pages,
            tumbler,
            tab_move,
            switch,
            swipe_delegate,
            swipe,
            delay_touch,
            table_gesture,
        });
        true
    }
}
