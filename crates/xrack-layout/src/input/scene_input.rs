use super::*;

impl Interaction {
    /// End a drag, retaining its last offset until the next prepared frame.
    /// A rejected commit and a user cancellation both return to the current page.
    #[doc(hidden)]
    pub fn finish_system_back(&mut self, commit: bool) -> bool {
        let Some(motion) = self.system_back.take() else {
            return false;
        };
        self.system_back_release = Some(SystemBackRelease {
            path: motion.path,
            revision: motion.revision,
            displacement: motion.displacement,
            preview: motion.lease.0.clone(),
            commit,
        });
        true
    }

    /// A stale target or a suspended window must never replay an old gesture.
    #[doc(hidden)]
    pub fn discard_system_back(&mut self) -> bool {
        self.system_back_release = None;
        self.system_back.take().is_some()
    }

    pub(super) fn back_target_matches(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &[usize],
        expected: u64,
        preview: &SwipePreviewHandle,
    ) -> bool {
        scene
            .interactive_at_path(target)
            .and_then(Node::swipe_preview_handle)
            .as_ref()
            == Some(preview)
            && !self.menu_open()
            && !self.choice_open()
            && !self
                .overlay_layers(layout)
                .any(|path| self.allows_popup(layout, path))
            && matches!(self.window_stack_back(scene, layout),
                WindowStackBack::Pop(ControlInput {ref path, action: ControlAction::StackBack { revision } })
                if path == target && revision == expected)
    }

    /// Move only the stack's painted contents while the system holds a Back gesture.
    #[doc(hidden)]
    pub fn follow_system_back(&mut self, scene: &Node, path: &[usize], displacement: f32) -> bool {
        if !displacement.is_finite() || displacement == 0.0 || self.reduce_motion() {
            return self.discard_system_back();
        }
        let Some((stack, handle)) = scene.interactive_at_path(path).and_then(|node| {
            node.stack_view()
                .snapshot
                .as_ref()
                .filter(|s| s.can_go_back())
                .zip(node.swipe_preview_handle())
        }) else {
            return self.discard_system_back();
        };
        let revision = stack.revision();
        if let Some(motion) = self.system_back.as_mut()
            && motion.path == path
            && motion.revision == revision
            && motion.lease.0 == handle
        {
            let changed = motion.displacement != displacement;
            motion.displacement = displacement;
            return changed;
        }
        self.discard_system_back();
        handle.request_back(revision);
        self.system_back = Some(SystemBackMotion {
            path: path.to_vec(),
            revision,
            displacement,
            lease: Rc::new(SwipePreviewLease(handle)),
        });
        true
    }

    pub(crate) fn system_back_release(&self, path: &[usize], old: &Node) -> Option<f32> {
        let release = self.system_back_release.as_ref()?;
        (release.commit
            && release.path == path
            && old.stack_view().snapshot.as_ref()?.revision() == release.revision
            && old.swipe_preview_handle()? == release.preview
            && old.stack_view().swipe_preview.as_ref()?.page.is_some())
        .then_some(release.displacement)
    }

    pub(crate) fn system_back_return(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<(&[usize], f32)> {
        let release = self.system_back_release.as_ref()?;
        let path = &release.path;
        (!self.reduce_motion()
            && self.back_target_matches(scene, layout, path, release.revision, &release.preview))
        .then_some((path, release.displacement))
    }

    #[doc(hidden)]
    pub fn system_back_offset(&self, path: &[usize]) -> Option<f32> {
        self.system_back
            .as_ref()
            .filter(|motion| motion.path == path)
            .map(|motion| motion.displacement)
    }

    #[doc(hidden)]
    pub fn has_system_back_offset(&self) -> bool {
        self.system_back.is_some()
    }

    pub fn begin_pointer_sequence(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        event: xrack_runtime::PointerEvent,
        now: Instant,
    ) -> Option<(crate::PointerSequence, crate::PointerDelivery)> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        let (hit, projection) =
            self.hit_at_for_position(scene, layout, point, HitPurpose::Button(event.button));
        let Hit::Target(target) = hit else {
            return None;
        };
        crate::PointerSequence::begin(
            target,
            self,
            scene,
            layout,
            (point, projection.map(|projection| projection.capture)),
            event,
            now,
        )
    }

    pub(crate) fn scene_touch_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        source: &[usize],
        point: Point,
    ) -> Option<Target> {
        let Hit::Target(mut target) = hit_subtree(
            scene.at_path(source)?,
            layout.at_path(source)?,
            point,
            &mut source.to_vec(),
            &self.transitioning_stacks,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        ) else {
            return None;
        };
        target.row_key = scene.row_key_at(&target.path);
        if target.node_in(scene)?.kind == ItemKind::RangeThumb {
            let (owner, node) = slider_target(&target, scene, layout)?;
            return Some(Target::from_node(
                owner.to_vec(),
                node,
                focusable(node),
                scene.row_key_at(owner),
            ));
        }
        Some(target)
    }

    pub(crate) fn sample_scene_texture(
        &self,
        capture: &crate::scene_texture_input::Capture,
        scene: &Node,
        layout: &LayoutNode,
        physical: Point,
        button: xrack_runtime::PointerButton,
    ) -> Option<Point> {
        self.sample_texture_for(capture, scene, layout, physical, HitPurpose::Button(button))
    }

    pub(crate) fn sample_scale_rotate_texture(
        &self,
        capture: &crate::scene_texture_input::Capture,
        scene: &Node,
        layout: &LayoutNode,
        physical: Point,
    ) -> Option<Point> {
        self.sample_texture_for(
            capture,
            scene,
            layout,
            physical,
            HitPurpose::Gesture(ItemKind::ScaleRotateGestureHandler),
        )
    }

    fn sample_texture_for(
        &self,
        capture: &crate::scene_texture_input::Capture,
        scene: &Node,
        layout: &LayoutNode,
        physical: Point,
        purpose: HitPurpose,
    ) -> Option<Point> {
        self.hit_at_for_position(scene, layout, physical, purpose)
            .1
            .filter(|projection| &projection.capture == capture)
            .map(|projection| projection.point)
    }

    pub(crate) fn touch_area_hover<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<(&'a Node, (Length, Length))> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        let (hit, projection) = self.hit_at_for_position(scene, layout, point, HitPurpose::Hover);
        let Hit::Target(target) = hit else {
            return None;
        };
        let point = projection.map_or(point, |projection| projection.point);
        let node = scene.interactive_at_path(&target.path)?;
        if !matches!(node.kind, ItemKind::TouchArea | ItemKind::CustomItem) {
            return None;
        }
        let (_, x, y) =
            crate::pointer_events::local_position(layout.at_path(&target.path)?, point)?;
        Some((node, (x, y)))
    }

    pub fn direct_pointer_claimed(&self) -> bool {
        self.scroll_table_drag_claimed()
            || self.scroll_gesture.as_ref().is_some_and(|gesture| {
                gesture.grab.exclusive.is_some()
                    && (gesture.route.axes.iter().any(Option::is_some)
                        || gesture.drawer.is_some()
                        || !gesture.pages.is_empty()
                        || gesture.tumbler.is_some()
                        || gesture.switch.is_some()
                        || gesture.swipe_delegate.is_some()
                        || matches!(
                            gesture.swipe,
                            Some(SwipeRoute::Captured(_) | SwipeRoute::Cancelled)
                        ))
            })
    }

    pub fn owns_pointer_press(&self, target: &Target) -> bool {
        self.pressed.as_ref() == Some(target)
            || self.scroll_gesture.as_ref().is_some_and(
                |gesture| matches!(gesture.grab.first_observer(), Some(Hit::Target(tap)) if tap == target),
            )
    }

    pub(crate) fn begin_scene_control(
        &mut self,
        scene: &Node,
        target: Target,
        finger: i64,
        press: Option<(&LayoutNode, Point)>,
    ) {
        let node = press.and_then(|_| target.node_in(scene));
        let switch = node
            .filter(|node| {
                matches!(
                    item_paint(node),
                    ItemPaint::Toggle(crate::item::ToggleStyle::Switch)
                )
            })
            .zip(press)
            .and_then(|(node, (layout, point))| {
                let item = layout.at_path(&target.path)?;
                let drag = SwitchDrag::new(target.clone(), node, item, point)?;
                Some(Box::new(SceneSwitch {
                    drag,
                    down: point,
                    motion: SwitchMotion::Tap,
                }))
            });
        if let Some(node) = node {
            self.start_button_contact(scene, target.clone(), ButtonContactSource::Scene(finger));
            if node.boolean("focus-on-click", true)
                && let Some(handle) = node.focus_handle()
            {
                handle.request(xrack_runtime::FocusAction::Focus);
            }
        }
        self.scene_controls.push(SceneControlVisual {
            finger,
            target,
            pressed: true,
            thumb: None,
            preview: None,
            switch,
        });
    }

    pub(crate) fn sample_scene_button(
        &mut self,
        finger: i64,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        inside: bool,
    ) -> bool {
        let Some(control) = self
            .scene_controls
            .iter_mut()
            .find(|control| control.finger == finger)
        else {
            return false;
        };
        let tap = control.switch.as_mut().is_none_or(|switch| {
            switch.sample(scene, layout, point);
            switch.motion == SwitchMotion::Tap
        });
        control.pressed = inside && tap;
        control.pressed
    }

    pub(crate) fn scene_switch_action(
        &self,
        finger: i64,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let switch = self
            .scene_controls
            .iter()
            .find(|control| control.finger == finger)?
            .switch
            .as_ref()?;
        switch.drag.finish(scene, layout)
    }

    pub(crate) fn update_scene_control(
        &mut self,
        finger: i64,
        pressed: bool,
        thumb: Option<usize>,
        preview: Option<f64>,
    ) {
        if let Some(control) = self
            .scene_controls
            .iter_mut()
            .find(|control| control.finger == finger)
        {
            control.pressed = pressed;
            control.thumb = thumb;
            control.preview = preview;
        }
    }

    pub(crate) fn finish_scene_control(&mut self, finger: i64, released: bool) {
        self.scene_controls
            .retain(|control| control.finger != finger);
        self.finish_button_contact(ButtonContactSource::Scene(finger), released);
    }

    pub fn has_slider_preview(&self) -> bool {
        self.slider_fraction.is_some() && self.pressed.is_some()
    }

    pub fn cancel_slider_preview(&mut self) -> bool {
        if !self.has_slider_preview() {
            return false;
        }
        self.cancel_press();
        true
    }

    pub fn slider_release(&mut self, scene: &Node, layout: &LayoutNode) -> Option<RangeInput> {
        let fraction = self.slider_fraction.take();
        self.clear_range_preview();
        slider_target(self.pressed.as_ref()?, scene, layout)?;
        self.range_pointer = RangePointerMotion::default();
        let path = self.pressed.take()?.path;
        Some(RangeInput {
            path,
            action: fraction.map_or(RangeAction::Release, RangeAction::CommitFraction),
        })
    }

    pub(super) fn clear_range_preview(&mut self) {
        if let Some(handle) = self.range_position_handle.take() {
            handle.publish_preview(None);
        }
    }
}
