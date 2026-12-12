use super::*;

impl Interaction {
    pub fn split_resize_active(&self) -> bool {
        self.split_drag.is_some()
    }

    pub(super) fn set_split_hover(
        &mut self,
        next: Option<(xrack_runtime::SplitResizeHandle, usize)>,
    ) {
        if next == self.split_hover {
            return;
        }
        if let Some((state, _)) = self.split_hover.take()
            && next.as_ref().is_none_or(|(next, _)| *next != state)
        {
            state.publish_hovered(None);
        }
        if let Some((state, slot)) = &next {
            state.publish_hovered(Some(*slot));
        }
        self.split_hover = next;
    }

    pub fn touch_split_press(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        if self.menu.is_some() || self.choice.is_some() {
            return false;
        }
        let Hit::Target(target) = self.hit_at(scene, layout, point) else {
            return false;
        };
        if split_target(&target, scene, layout).is_none() {
            return false;
        }
        self.pointer_move(scene, layout, point);
        self.pointer_press_in_scene(scene, layout);
        self.split_press(scene, layout);
        self.split_resize_active()
    }

    pub(super) fn clear_split_drag(&mut self) -> bool {
        let Some(drag) = self.split_drag.take() else {
            return false;
        };
        if let Some(state) = drag.state {
            state.publish_pressed(None);
        }
        true
    }

    pub fn split_orientation(&self, scene: &Node) -> Option<Orientation> {
        if let Some(drag) = &self.split_drag {
            return Some(drag.orientation);
        }
        let handle = scene.at_path(&self.hovered.as_ref()?.path)?;
        (matches!(item_paint(handle), ItemPaint::SplitHandle)).then(|| handle.orientation())
    }

    pub fn split_drag(&self, scene: &Node, layout: &LayoutNode) -> Option<SplitResize> {
        let drag = self.split_drag.as_ref()?;
        let (path, geometry, handle) = split_target(&drag.target, scene, layout)?;
        if !drag.matches(geometry, handle) {
            return None;
        }
        let point = layout.at_path(path)?.map_from_window(self.pointer?)?;
        let position = axis_point(drag.orientation, point) - drag.grab_offset;
        geometry.resize(
            path.to_vec(),
            handle,
            geometry.logical_delta(position - handle.center(drag.orientation)),
        )
    }

    pub fn finish_split_resize(&mut self) -> bool {
        if !self.clear_split_drag() {
            return false;
        }
        self.cancel_press();
        true
    }

    pub fn split_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<SplitResize> {
        let (path, geometry, handle) = split_target(self.focused.as_ref()?, scene, layout)?;
        let step = SplitHandleRange::STEP as f32;
        let delta = match (geometry.orientation, key) {
            (Orientation::Horizontal, NavigationKey::Left)
            | (Orientation::Vertical, NavigationKey::Up) => geometry.logical_delta(-step),
            (Orientation::Horizontal, NavigationKey::Right)
            | (Orientation::Vertical, NavigationKey::Down) => geometry.logical_delta(step),
            (_, NavigationKey::Home) => handle.minimum,
            (_, NavigationKey::End) => handle.maximum,
            _ => return None,
        };
        geometry.resize(path.to_vec(), handle, delta)
    }

    /// Set the leading pane size using the same limits and layout mode as a drag.
    pub fn split_set_value(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        value: f64,
    ) -> Option<SplitResize> {
        if !value.is_finite() {
            return None;
        }
        let (path, geometry, handle) = split_target(target, scene, layout)?;
        let range = geometry.handle_range(handle);
        let delta = value.clamp(range.minimum, range.maximum) - range.value;
        geometry.resize(path.to_vec(), handle, delta as f32)
    }

    pub fn range_pointer_press(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        if self.menu.is_some() || self.choice.is_some() {
            return false;
        }
        let Hit::Target(target) = self.hit_at(scene, layout, point) else {
            return false;
        };
        if slider_target(&target, scene, layout).is_none() {
            return false;
        }
        self.pointer_move(scene, layout, point);
        self.pointer_press_in_scene(scene, layout);
        true
    }

    pub fn touch_range_press(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        if !self.range_pointer_press(scene, layout, point) {
            return false;
        }
        self.touch_range = true;
        true
    }

    pub fn touch_range_captured(&self) -> bool {
        self.touch_range
    }

    pub fn finish_touch_range(&mut self) {
        if std::mem::take(&mut self.touch_range) {
            self.cancel_press();
            self.pointer_leave();
        }
    }

    pub fn slider_press(&mut self, scene: &Node, layout: &LayoutNode) -> Option<RangeInput> {
        let target = self.pressed.as_ref()?;
        let (owner, node) = slider_target(target, scene, layout)?;
        let item = layout.at_path(owner)?;
        let point = item.map_from_window(self.control_pointer(&target.path, self.pointer?)?)?;
        let sample = self.range_pointer.press(node, item, point)?;
        self.apply_range_pointer_sample(scene, node, owner.to_vec(), sample)
    }

    fn focus_slider_thumb(&mut self, scene: &Node, path: &[usize]) {
        let target = Target::from_element_id(path.to_vec(), None, true, scene.row_key_at(path));
        self.set_focus(Some(target.clone()));
        self.pressed = Some(target);
    }

    /// Preview for a range with delayed commit. Used by layout and painting.
    #[doc(hidden)]
    pub fn interval_preview(&self, node: &Node, path: &[usize]) -> Option<(usize, f64)> {
        if node.boolean("live", true) {
            return None;
        }
        self.slider_preview_position()
            .and_then(|(pressed, fraction)| {
                let (&index, parent) = pressed.split_last()?;
                (parent == path && index < Node::RANGE_THUMBS).then_some((index, fraction))
            })
            .or_else(|| {
                self.scene_slider_previews()
                    .find_map(|(target, thumb, fraction)| {
                        (target == path)
                            .then_some(thumb)
                            .flatten()
                            .map(|index| (index, fraction))
                    })
            })
    }

    #[doc(hidden)]
    pub fn slider_preview_position(&self) -> Option<(&[usize], f64)> {
        Some((
            self.pressed.as_ref()?.path.as_slice(),
            self.slider_fraction?,
        ))
    }

    pub fn slider_drag(&mut self, scene: &Node, layout: &LayoutNode) -> Option<RangeInput> {
        let target = self.pressed.as_ref()?;
        let (owner, node) = slider_target(target, scene, layout)?;
        let item = layout.at_path(owner)?;
        let point = item.map_from_window(self.control_pointer(&target.path, self.pointer?)?)?;
        let sample = self
            .range_pointer
            .move_to(node, item, point, self.touch_range)?;
        let mut path = target.path.clone();
        if sample.thumb.is_some() {
            path.truncate(owner.len());
        }
        self.apply_range_pointer_sample(scene, node, path, sample)
    }

    fn apply_range_pointer_sample(
        &mut self,
        scene: &Node,
        node: &Node,
        mut path: Vec<usize>,
        sample: RangePointerSample,
    ) -> Option<RangeInput> {
        if let Some(thumb) = sample.thumb {
            path.push(thumb);
            self.focus_slider_thumb(scene, &path);
        }
        match sample.action? {
            RangePointerAction::Direct(action) => Some(RangeInput { path, action }),
            RangePointerAction::Fraction(fraction) => {
                self.slider_pointer_action(node, path, fraction)
            }
        }
    }

    fn slider_pointer_action(
        &mut self,
        node: &Node,
        path: Vec<usize>,
        fraction: f64,
    ) -> Option<RangeInput> {
        let (preview, action) = pointer_range_action(node, fraction);
        self.slider_fraction = preview;
        if let Some(fraction) = preview {
            if self.range_position_handle.as_ref() != node.range_position_handle().as_ref() {
                self.clear_range_preview();
                self.range_position_handle = node.range_position_handle();
            }
            if let Some(handle) = &self.range_position_handle {
                let index = if matches!(item_paint(node), ItemPaint::RangeSlider) {
                    path.last().copied().unwrap_or_default()
                } else {
                    0
                };
                handle.publish_preview(Some((index, fraction)));
            }
        } else {
            self.clear_range_preview();
        }
        action.map(|action| RangeInput { path, action })
    }

    pub fn slider_preview(&self, path: &[usize]) -> Option<f64> {
        self.slider_fraction
            .filter(|_| self.is_physical_control_pressed(path))
            .or_else(|| {
                self.scene_slider_previews()
                    .find_map(|(target, thumb, value)| {
                        (target == path && thumb.is_none()).then_some(value)
                    })
            })
    }

    /// Captured range input independent of the physical cursor.
    #[doc(hidden)]
    pub fn scene_slider_previews(&self) -> impl Iterator<Item = (&[usize], Option<usize>, f64)> {
        self.scene_controls.iter().filter_map(|control| {
            control
                .preview
                .map(|fraction| (control.target.path.as_slice(), control.thumb, fraction))
        })
    }

    /// Synthetic button and slider feedback painted into 3D item textures.
    #[doc(hidden)]
    pub fn scene_controls_below(
        &self,
        parent: &[usize],
    ) -> impl Iterator<Item = (&[usize], bool, Option<usize>, Option<f64>)> {
        self.scene_controls.iter().filter_map(move |control| {
            let path = control.target.path.as_slice();
            path.starts_with(parent).then_some((
                path,
                control.pressed,
                control.thumb,
                control.preview,
            ))
        })
    }

    #[doc(hidden)]
    pub fn is_scene_control_pressed(&self, path: &[usize]) -> bool {
        self.scene_controls.iter().any(|control| {
            control.pressed
                && (control.target.path == path
                    || control.thumb.is_some_and(|thumb| {
                        path.split_last().is_some_and(|(index, parent)| {
                            *index == thumb && parent == control.target.path
                        })
                    }))
        })
    }

    pub(crate) fn scene_control_available(&self, target: &Target) -> bool {
        !self.physical_button_pressed(target)
            && !self
                .scene_controls
                .iter()
                .any(|control| control.target == *target)
    }

    pub(crate) fn physical_button_pressed(&self, target: &Target) -> bool {
        self.pressed.as_ref() == Some(target)
            || self.scroll_gesture.as_ref().is_some_and(|gesture| {
                matches!(gesture.grab.first_observer(), Some(Hit::Target(pressed)) if pressed == target)
                    || gesture
                        .switch
                        .as_ref()
                        .is_some_and(|drag| &drag.target == target)
            })
    }

    pub(crate) fn physical_range_pressed(
        &self,
        target: &Target,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        self.pressed
            .as_ref()
            .and_then(|pressed| slider_target(pressed, scene, layout))
            .is_some_and(|(owner, _)| owner == target.path)
    }

    pub(crate) fn physical_range_preview(
        &self,
        target: &Target,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<(usize, f64)> {
        let pressed = self.pressed.as_ref()?;
        let (owner, _) = slider_target(pressed, scene, layout)?;
        (owner == target.path)
            .then(|| {
                (
                    pressed.path.get(owner.len()).copied().unwrap_or(0),
                    self.slider_fraction,
                )
            })
            .and_then(|(thumb, fraction)| fraction.map(|value| (thumb, value)))
    }
}
