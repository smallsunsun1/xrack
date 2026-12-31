use crate::{
    Interaction, LayoutNode, Point, Rect, ScrollBarGeometry, ScrollLayout, StyledTextLayout,
    scroll_gesture::PanDevice, view_cells::ViewCells,
};
use std::{cell::OnceCell, collections::BTreeMap, rc::Rc, time::Duration};
use web_time::Instant;
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Component, GeometryTarget, Length, Node, Orientation, ScrollAction, ScrollAlignment,
    ScrollRequest, ViewportHandle, ViewportMotion, ViewportTarget, is_window_overlay,
    scene3d::SceneTextureSources,
};

pub(crate) type MotionOwners = Vec<(ViewportTarget, [bool; 2])>;

pub(crate) fn record_motion(owners: &mut MotionOwners, item: &LayoutNode, axis: Orientation) {
    let Some(handle) = item
        .viewport_handle()
        .filter(|handle| handle.observes_motion())
    else {
        return;
    };
    record_motion_owner(owners, &handle, axis);
}

pub(crate) fn record_motion_owner(
    owners: &mut MotionOwners,
    handle: &ViewportHandle,
    axis: Orientation,
) {
    let index = usize::from(axis == Orientation::Vertical);
    if let Some((_, axes)) = owners.iter_mut().find(|(owner, _)| owner.matches(handle)) {
        axes[index] = true;
    } else {
        let mut axes = [false; 2];
        axes[index] = true;
        owners.push((handle.downgrade(), axes));
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MotionState {
    owners: MotionOwners,
}

impl MotionState {
    pub fn update(&mut self, owners: MotionOwners, motion: ViewportMotion) {
        for (handle, _) in self.owners.drain(..) {
            if !owners.iter().any(|(owner, _)| owner == &handle)
                && let Some(handle) = handle.resolve()
            {
                handle.publish_motion(ViewportMotion::Idle);
            }
        }
        self.owners = owners;
        self.set_phase(motion);
    }

    pub fn set_phase(&self, motion: ViewportMotion) {
        for handle in self
            .owners
            .iter()
            .filter_map(|(handle, _)| handle.resolve())
        {
            handle.publish_motion(motion);
        }
    }

    pub fn retain_axes(&mut self, axes: [bool; 2]) {
        self.owners.retain_mut(|(handle, owned)| {
            for (owned, axis) in owned.iter_mut().zip(axes) {
                *owned &= axis;
            }
            let keep = owned.contains(&true);
            if !keep && let Some(handle) = handle.resolve() {
                handle.publish_motion(ViewportMotion::Idle);
            }
            keep
        });
    }

    pub fn contains(&self, handle: &ViewportHandle) -> bool {
        self.owners.iter().any(|(owner, _)| owner.matches(handle))
    }

    pub fn clear(&mut self) {
        self.set_phase(ViewportMotion::Idle);
        self.owners.clear();
    }

    pub fn reconcile(&mut self, layout: &LayoutNode, device: PanDevice) {
        fn live(
            item: &LayoutNode,
            target: &ViewportTarget,
            axes: [bool; 2],
            device: PanDevice,
        ) -> bool {
            if !item.visible || !item.enabled {
                return false;
            }
            if item
                .viewport_handle()
                .is_some_and(|handle| target.matches(&handle))
            {
                let bounds = item.clip_rect(item.bounds);
                bounds.width > 0.0
                    && bounds.height > 0.0
                    && [Orientation::Horizontal, Orientation::Vertical]
                        .into_iter()
                        .zip(axes)
                        .any(|(axis, moved)| {
                            moved
                                && item.accepts_pan(axis, device)
                                && item
                                    .scroll_on(axis)
                                    .is_some_and(|scroll| scroll.max_offset > 0.0)
                        })
            } else {
                item.children
                    .iter()
                    .any(|child| live(child, target, axes, device))
            }
        }
        self.owners.retain(|(handle, axes)| {
            let keep = live(layout, handle, *axes, device);
            if !keep && let Some(handle) = handle.resolve() {
                handle.publish_motion(ViewportMotion::Idle);
            }
            keep
        });
    }
}

#[derive(Clone, Debug)]
pub(crate) struct UserScrollChange {
    target: ViewportTarget,
    before: [Option<f32>; 2],
}

impl UserScrollChange {
    pub(crate) fn record(
        changes: &mut Vec<Self>,
        item: &LayoutNode,
        axis: Orientation,
        offset: f32,
    ) {
        let Some(target) = item
            .viewport_handle()
            .filter(|handle| handle.observes_user_scroll())
        else {
            return;
        };
        let index = usize::from(axis == Orientation::Vertical);
        if let Some(change) = changes
            .iter_mut()
            .find(|change| change.target.matches(&target))
        {
            change.before[index].get_or_insert(offset);
        } else {
            let mut before = [None; 2];
            before[index] = Some(offset);
            changes.push(Self {
                target: target.downgrade(),
                before,
            });
        }
    }

    pub(crate) fn commit(
        changes: &mut Vec<Self>,
        item: &LayoutNode,
        axis: Orientation,
        before: f32,
        after: f32,
    ) {
        item.write_bound_offset(axis, after);
        Self::record(changes, item, axis, before);
    }
}

impl LayoutNode {
    #[doc(hidden)]
    pub fn scroll_axis_reversed(&self, axis: Orientation) -> bool {
        axis == Orientation::Horizontal
            && (self
                .details
                .as_deref()
                .is_some_and(|details| details.horizontal_scroll_reversed)
                || self.table.as_ref().is_some_and(|table| table.mirrored()))
    }

    #[doc(hidden)]
    pub fn scroll_viewport(&self, axis: Orientation) -> Rect {
        if let Some(strip) = self.tab_strip() {
            return strip;
        }
        self.table.as_deref().map_or_else(
            || self.content_bounds().unwrap_or(self.bounds),
            |table| match axis {
                Orientation::Horizontal => table.scrollable_body(),
                Orientation::Vertical => table.rows_area(),
            },
        )
    }

    pub(crate) fn bound_offset(&self, axis: Orientation) -> Option<f32> {
        self.viewport_handle()?.bound_offset(axis)
    }

    pub(crate) fn write_bound_offset(&self, axis: Orientation, offset: f32) {
        if let Some(handle) = self.viewport_handle() {
            handle.write_bound_offset(axis, offset);
        }
    }
}

/// Delivery is tied to the component instance that consumed the input.
pub struct ScrollDelivery {
    target: ViewportTarget,
    path: Vec<usize>,
    event: &'static str,
}

impl ScrollDelivery {
    pub fn apply(&self, component: &mut impl Component, scene: &Node) -> bool {
        scene.at_path(&self.path).is_some_and(|node| {
            node.viewport_target() == Some(&self.target)
                && self.target.resolve().is_some()
                && (self.event != "refresh-requested" || node.can_pull_to_refresh())
                && component.dispatch_at(scene, &self.path, self.event)
        })
    }
}

struct ScrollActivity {
    viewport: Option<ViewportTarget>,
    axis: Orientation,
    offset: f32,
    until: Option<Instant>,
}

#[derive(Default)]
struct GeometryObservations {
    text: Vec<(Vec<usize>, GeometryTarget)>,
    layout: BTreeMap<usize, GeometryTarget>,
    spatial_poses: BTreeMap<usize, GeometryTarget>,
    model_bounds: BTreeMap<usize, GeometryTarget>,
}

#[derive(Default)]
pub struct LayoutObservers {
    custom_items: crate::item::custom_item::CustomItemObservers,
    last_frame: u64,
    present: Vec<ViewportTarget>,
    geometry: GeometryObservations,
    scroll_controls: Vec<(Vec<usize>, GeometryTarget)>,
    scroll_activity: BTreeMap<usize, ScrollActivity>,
}

pub type ViewportObservers = LayoutObservers;

impl LayoutObservers {
    /// Publish observations only from the current or a newer prepared frame.
    pub fn sync_frame(&mut self, frame: &crate::PreparedFrame) {
        if frame.generation() >= self.last_frame {
            self.last_frame = frame.generation();
            self.sync(frame.scene(), frame.layout());
        }
    }

    pub fn sync(&mut self, scene: &Node, layout: &LayoutNode) {
        fn publish(
            node: &Node,
            item: &LayoutNode,
            parent: Rect,
            viewports: &mut Vec<ViewportTarget>,
            geometry: &mut GeometryObservations,
            scroll_controls: &mut Vec<(Vec<usize>, GeometryTarget)>,
            path: &mut Vec<usize>,
            texture_sources: &impl Fn() -> Option<Rc<SceneTextureSources>>,
        ) {
            if node.mounted_item().is_some_and(|item| !item.is_live())
                || !node.contains_scene_feature(xrack_runtime::SceneFeature::GeometryObservation)
            {
                return;
            }
            if let Some(handle) = &node.range_position_handle() {
                handle.publish_direction(item.layout_direction);
            }
            if let Some(handle) = node.viewport_handle()
                && item.visible
            {
                let viewport = viewport(item);
                let offset = |axis| item.scroll_on(axis).map_or(0.0, |scroll| scroll.offset);
                handle.publish(
                    Length(-f64::from(offset(Orientation::Horizontal))),
                    Length(-f64::from(offset(Orientation::Vertical))),
                    Length(f64::from(viewport.width)),
                    Length(f64::from(viewport.height)),
                );
                if node.kind == ItemKind::ScrollView {
                    let mut width = Length::default();
                    let mut height = Length::default();
                    for bar in item.scroll_bars(node) {
                        match bar.orientation {
                            Orientation::Horizontal => height = Length(f64::from(bar.track.height)),
                            Orientation::Vertical => width = Length(f64::from(bar.track.width)),
                        }
                    }
                    handle.publish_scroll_bar_extent(width, height);
                }
                for axis in [Orientation::Horizontal, Orientation::Vertical] {
                    let rect = item.scroll_viewport(axis);
                    let page = match axis {
                        Orientation::Horizontal => rect.width,
                        Orientation::Vertical => rect.height,
                    };
                    let scroll = item.scroll_on(axis).unwrap_or(ScrollLayout {
                        offset: 0.0,
                        max_offset: 0.0,
                    });
                    handle.publish_scroll_range(axis, scroll.offset, page, scroll.max_offset);
                }
                viewports.push(handle.downgrade());
            }
            if item.visible && node.kind == ItemKind::SceneView3D {
                node.publish_spatial_poses(
                    [item.bounds.width.into(), item.bounds.height.into()],
                    |target, handle| {
                        geometry
                            .spatial_poses
                            .insert(handle.identity(), target.clone());
                    },
                );
            }
            if item.visible && node.geometry_targets().next().is_some() {
                let rect = item.bounds;
                let window = item.window_bounds(rect);
                let [width, height] = if xrack_runtime::canvas_drawing_start(node).is_some() {
                    // Canvas rounds device-pixel dimensions after this writeback.
                    // Keep authored lengths when layout only narrowed them to f32.
                    [("width", rect.width), ("height", rect.height)].map(|(property, measured)| {
                        xrack_runtime::canvas_logical_length(node, property)
                            .filter(|length| *length >= 0.0 && *length as f32 == measured)
                            .unwrap_or_else(|| f64::from(measured))
                    })
                } else {
                    [f64::from(rect.width), f64::from(rect.height)]
                };
                let available = if xrack_runtime::is_pane(node.kind) {
                    let inner = crate::linear::Padding::read(node).inner_rect(rect);
                    [inner.width, inner.height]
                } else if node.application_window {
                    item.content_bounds()
                        .map_or([0.0; 2], |rect| [rect.width, rect.height])
                } else {
                    [0.0; 2]
                };
                if matches!(node.kind, ItemKind::ScrollBar | ItemKind::ScrollIndicator)
                    && let Some(target) = node.geometry_target()
                    && let Some(handle) = target.resolve()
                {
                    let (position, size) = item
                        .scroll_control_geometry(node)
                        .map_or((0.0, 0.0), |bar| bar.normalized_thumb());
                    handle.publish_scroll_thumb(position, size);
                    scroll_controls.push((path.clone(), target.clone()));
                }
                for target in node.geometry_targets() {
                    let Some(handle) = target.resolve() else {
                        continue;
                    };
                    handle.publish_camera_2d(item.camera_2d_mapping());
                    handle.publish_preload_request(node.preload_requests());
                    handle.publish_scene_view(
                        node,
                        [rect.width.into(), rect.height.into()],
                        || {
                            if item.enabled && node.boolean("texture-input", false) {
                                texture_sources()
                            } else {
                                None
                            }
                        },
                        || crate::spatial_items::viewport_panel_bounds(node, item),
                    );
                    handle.publish_baseline(item.baseline_offset());
                    if handle.observed_text().is_some() {
                        geometry.text.push((path.clone(), target.clone()));
                    }
                    handle.publish_with_content(
                        [
                            f64::from(rect.x - parent.x),
                            f64::from(rect.y - parent.y),
                            width,
                            height,
                        ],
                        [window.x, window.y, window.width, window.height],
                        available,
                        true,
                    );
                    geometry.layout.insert(handle.identity(), target.clone());
                }
            }
            for (index, child, layout) in item.children_in_scene_order(node) {
                path.push(index);
                publish(
                    child,
                    layout,
                    item.bounds,
                    viewports,
                    geometry,
                    scroll_controls,
                    path,
                    texture_sources,
                );
                path.pop();
            }
        }

        let mut next = Vec::new();
        let mut geometry = GeometryObservations::default();
        scene.publish_model_bounds(|target, handle| {
            geometry.model_bounds.insert(handle.identity(), target);
        });
        self.scroll_controls.clear();
        let texture_sources = OnceCell::new();
        let sources = || {
            texture_sources
                .get_or_init(|| crate::scene_texture_input::query_sources(scene, layout))
                .clone()
        };
        publish(
            scene,
            layout,
            layout.bounds,
            &mut next,
            &mut geometry,
            &mut self.scroll_controls,
            &mut Vec::new(),
            &sources,
        );
        for handle in self.present.drain(..) {
            if !next.contains(&handle)
                && let Some(handle) = handle.resolve()
            {
                reset(&handle);
            }
        }
        self.present = next;
        for (id, target) in std::mem::take(&mut self.geometry.layout) {
            if !geometry.layout.contains_key(&id) {
                if let Some(handle) = target.resolve() {
                    handle.clear();
                }
                self.scroll_activity.remove(&id);
            }
        }
        for (id, target) in std::mem::take(&mut self.geometry.spatial_poses) {
            if !geometry.spatial_poses.contains_key(&id)
                && let Some(handle) = target.resolve()
            {
                handle.clear_spatial_pose();
            }
        }
        for (id, target) in std::mem::take(&mut self.geometry.model_bounds) {
            if !geometry.model_bounds.contains_key(&id)
                && let Some(handle) = target.resolve()
            {
                handle.publish_model_bounds(Default::default());
            }
        }
        self.geometry = geometry;
        self.custom_items.sync(scene, layout);
    }

    /// Publish only explicitly observed text fields after focus, caret and
    /// scroll changes, including frames that reused a cached layout.
    #[doc(hidden)]
    pub fn sync_text(
        &self,
        frame: &crate::PreparedFrame,
        input: &crate::Interaction,
        text: &mut impl crate::TextMeasurer,
    ) {
        if frame.generation() < self.last_frame {
            return;
        }
        for (path, target) in &self.geometry.text {
            let Some(handle) = target.resolve() else {
                continue;
            };
            let Some(view) = handle.observed_text() else {
                continue;
            };
            let Some((node, item)) = frame
                .scene()
                .at_path(path)
                .zip(frame.layout().at_path(path))
                .filter(|(node, item)| {
                    item.visible && node.geometry_targets().any(|t| t == target)
                })
            else {
                view.clear();
                continue;
            };
            crate::text::observation::publish(view, node, item, input, path, text);
        }
    }

    /// Samples input against the same mounted bars used for hit testing.
    pub fn sync_scroll_activity(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
        now: Instant,
    ) {
        for (path, target) in &self.scroll_controls {
            let Some(handle) = target.resolve() else {
                continue;
            };
            if !handle.observes_scroll_interaction() {
                continue;
            }
            let id = handle.identity();
            let Some((node, bar)) =
                scene
                    .at_path(path)
                    .zip(layout.at_path(path))
                    .and_then(|(node, item)| {
                        let bar = item.scroll_control_geometry(node)?;
                        (node.geometry_target() == Some(target) && item.enabled && bar.scrollable())
                            .then_some((node, bar))
                    })
            else {
                self.scroll_activity.remove(&id);
                handle.publish_scroll_interaction(false, false, false);
                continue;
            };
            let viewport = node.scroll_target().map(|handle| handle.downgrade());
            let axis = bar.orientation;
            let offset = bar.scroll.offset;
            let sample = self
                .scroll_activity
                .entry(id)
                .or_insert_with(|| ScrollActivity {
                    viewport: viewport.clone(),
                    axis,
                    offset,
                    until: None,
                });
            if sample.viewport != viewport || sample.axis != axis {
                *sample = ScrollActivity {
                    viewport,
                    axis,
                    offset,
                    until: None,
                };
            } else if sample.offset != offset {
                sample.offset = offset;
                sample.until = Some(now + Duration::from_millis(180));
            } else if sample.until.is_some_and(|until| now >= until) {
                sample.until = None;
            }
            let (pressed, hovered) = input.scroll_bar_interaction(scene, layout, path, axis);
            handle.publish_scroll_interaction(
                pressed || hovered || sample.until.is_some(),
                pressed,
                hovered,
            );
        }
    }

    pub fn scroll_activity_deadline(&self) -> Option<Instant> {
        self.scroll_activity
            .values()
            .filter_map(|sample| sample.until)
            .min()
    }

    pub fn clear(&mut self) {
        self.scroll_controls.clear();
        self.scroll_activity.clear();
        for handle in self.present.drain(..).filter_map(|handle| handle.resolve()) {
            reset(&handle);
        }
        let geometry = std::mem::take(&mut self.geometry);
        for handle in geometry
            .layout
            .into_values()
            .filter_map(|target| target.resolve())
        {
            handle.clear();
        }
        for handle in geometry
            .spatial_poses
            .into_values()
            .filter_map(|target| target.resolve())
        {
            handle.clear_spatial_pose();
        }
        for handle in geometry
            .model_bounds
            .into_values()
            .filter_map(|target| target.resolve())
        {
            handle.publish_model_bounds(Default::default());
        }
    }
}

fn reset(handle: &ViewportHandle) {
    let zero = Length::default();
    handle.publish(zero, zero, zero, zero);
    handle.publish_scroll_bar_extent(zero, zero);
    for axis in [Orientation::Horizontal, Orientation::Vertical] {
        handle.publish_scroll_range(axis, 0.0, 0.0, 0.0);
    }
}

fn viewport(item: &LayoutNode) -> Rect {
    item.table.as_ref().map_or_else(
        || item.scroll_viewport(Orientation::Vertical),
        |table| table.body,
    )
}

fn find_path(node: &Node, handle: &ViewportHandle, path: &mut Vec<usize>) -> bool {
    if node
        .viewport_target()
        .is_some_and(|target| target.matches(handle))
    {
        return true;
    }
    for (index, child) in node.materialized_children() {
        path.push(index);
        if find_path(child, handle, path) {
            return true;
        }
        path.pop();
    }
    false
}

impl Interaction {
    /// Queue the same refresh event as a completed pull gesture.
    #[doc(hidden)]
    pub fn request_viewport_refresh(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        viewport: &ViewportHandle,
    ) -> bool {
        let mut path = Vec::new();
        if self.refresh_request.is_some()
            || !find_path(scene, viewport, &mut path)
            || self.refresh_viewport(scene, layout, &path).as_ref() != Some(viewport)
        {
            return false;
        }
        self.refresh_request = Some(viewport.clone());
        true
    }

    /// Resolve movement after layout clamps offsets and replaces virtual rows.
    pub fn take_scroll_events(&mut self, scene: &Node, layout: &LayoutNode) -> Vec<ScrollDelivery> {
        let mut events: Vec<_> = std::mem::take(&mut self.user_scroll_changes)
            .into_iter()
            .filter_map(|change| {
                let mut path = Vec::new();
                if !find_path(scene, &change.target.resolve()?, &mut path) {
                    return None;
                }
                let item = layout
                    .at_path(&path)
                    .filter(|item| item.visible && item.enabled)?;
                let moved = [Orientation::Horizontal, Orientation::Vertical]
                    .into_iter()
                    .zip(change.before)
                    .any(|(axis, offset)| {
                        offset
                            .zip(item.scroll_on(axis))
                            .is_some_and(|(offset, scroll)| offset != scroll.offset)
                    });
                moved.then_some(ScrollDelivery {
                    target: change.target,
                    event: if scene
                        .at_path(&path)
                        .is_some_and(|node| node.kind == ItemKind::Flickable)
                    {
                        "flicked"
                    } else {
                        "scrolled"
                    },
                    path,
                })
            })
            .collect();
        if let Some(target) = self.refresh_request.take() {
            let mut path = Vec::new();
            if find_path(scene, &target, &mut path)
                && self.refresh_viewport(scene, layout, &path).as_ref() == Some(&target)
            {
                events.push(ScrollDelivery {
                    target: target.downgrade(),
                    path,
                    event: "refresh-requested",
                });
            }
        }
        events
    }

    pub fn clear_scroll_events(&mut self) {
        self.user_scroll_changes.clear();
        self.refresh_request = None;
    }

    /// Process window-wide and targeted requests together in callback order.
    pub fn apply_pending_scroll_requests(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        requests: impl IntoIterator<Item = xrack_runtime::QueuedScrollRequest>,
        mut measure_text: impl FnMut(&Node, &LayoutNode) -> Option<Rc<StyledTextLayout>>,
    ) -> bool {
        let mut changed = false;
        for request in requests {
            if matches!(request, xrack_runtime::QueuedScrollRequest::ToTop) {
                if let Some(path) = self.primary_scroll_path(scene, layout)
                    && let Some(item) = layout.at_path(&path)
                {
                    changed |= self.set_viewport_offset(&path, item, Orientation::Vertical, 0.0);
                }
            } else if let Some(request) = request.resolve_viewport() {
                changed |= self.apply_scroll_requests_with_text(
                    scene,
                    layout,
                    [request],
                    &mut measure_text,
                );
            }
        }
        changed
    }

    pub fn apply_scroll_requests(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        requests: impl IntoIterator<Item = ScrollRequest>,
    ) -> bool {
        self.apply_scroll_requests_with_text(scene, layout, requests, |_, _| None)
    }

    #[doc(hidden)]
    pub fn apply_scroll_requests_with_text(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        requests: impl IntoIterator<Item = ScrollRequest>,
        mut measure_text: impl FnMut(&Node, &LayoutNode) -> Option<Rc<StyledTextLayout>>,
    ) -> bool {
        let mut changed = false;
        for request in requests {
            let mut path = Vec::new();
            if !find_path(scene, &request.target, &mut path) {
                continue;
            }
            let (Some(node), Some(item)) = (
                scene.at_path(&path),
                layout.at_path(&path).filter(|item| item.visible),
            ) else {
                continue;
            };
            match request.action {
                ScrollAction::CancelFlick => {
                    changed |= self.cancel_viewport_flick(&request.target);
                }
                ScrollAction::ReturnToBounds => {
                    changed |= self.return_viewport_to_bounds(&request.target);
                }
                ScrollAction::To { x, y } => {
                    for (axis, offset) in [(Orientation::Horizontal, x), (Orientation::Vertical, y)]
                    {
                        changed |= self.set_viewport_offset(&path, item, axis, offset.0);
                    }
                }
                ScrollAction::By { dx, dy } => {
                    for (axis, delta) in
                        [(Orientation::Horizontal, dx), (Orientation::Vertical, dy)]
                    {
                        changed |= self.scroll_viewport_by(&path, item, axis, delta.0);
                    }
                }
                ScrollAction::StepBar {
                    axis,
                    step_size,
                    direction,
                } => {
                    if let Some(scroll) = item.scroll_on(axis) {
                        let viewport = item.scroll_viewport(axis);
                        let page = match axis {
                            Orientation::Horizontal => viewport.width,
                            Orientation::Vertical => viewport.height,
                        };
                        let step =
                            ScrollBarGeometry::viewport_step(page, scroll.max_offset, step_size);
                        changed |= self.scroll_viewport_by(
                            &path,
                            item,
                            axis,
                            direction.delta(f64::from(step)),
                        );
                    }
                }
                action @ (ScrollAction::ToChild { .. } | ScrollAction::ToStyledText { .. }) => {
                    let (target, text, horizontal, vertical) = match action {
                        ScrollAction::ToChild {
                            target,
                            horizontal,
                            vertical,
                        } => (Some(target), None, horizontal, vertical),
                        ScrollAction::ToStyledText { paragraph, offset } => (
                            None,
                            Some((paragraph, offset)),
                            ScrollAlignment::Visible,
                            ScrollAlignment::Center,
                        ),
                        _ => unreachable!(),
                    };
                    let viewport_depth = path.len();
                    let mut paragraph_index = 0;
                    if !find_scroll_child(node, &mut path, &mut |node| {
                        if let Some((paragraph, _)) = text {
                            if node.kind == ItemKind::StyledText {
                                paragraph_index += 1;
                                return paragraph_index - 1 == paragraph;
                            }
                            false
                        } else {
                            node.geometry_targets()
                                .filter_map(GeometryTarget::resolve)
                                .any(|handle| {
                                    target.is_some_and(|id| handle.matches_scroll_target(id))
                                })
                        }
                    }) || path.len() <= viewport_depth
                    {
                        continue;
                    }
                    let Some(item) = layout.at_path(&path).filter(|item| item.visible) else {
                        continue;
                    };
                    let rect = if let Some((_, offset)) = text {
                        let plan = item
                            .styled_text
                            .clone()
                            .or_else(|| measure_text(scene.at_path(&path)?, item));
                        let Some((fragment, offset_y)) = plan.as_ref().and_then(|text| {
                            text.fragments
                                .placed()
                                .find(|(fragment, _)| fragment.contains_text_offset(offset))
                        }) else {
                            continue;
                        };
                        let bounds = fragment.bounds;
                        Rect::new(
                            item.bounds.x + bounds.x,
                            item.bounds.y + (bounds.y + offset_y),
                            bounds.width,
                            bounds.height,
                        )
                    } else {
                        item.bounds
                    };
                    let mode = RevealMode::Child {
                        viewport_depth,
                        horizontal,
                        vertical,
                    };
                    let plan = plan_scroll(
                        (scene, layout),
                        &path,
                        rect,
                        mode,
                        |path, item, axis, layout_offset| {
                            self.current_viewport_offset(path, item, axis)
                                .unwrap_or(layout_offset)
                        },
                    );
                    if let Some(plan) = plan {
                        changed |= self.apply_reveal_plan(layout, &path, plan);
                    }
                }
                ScrollAction::ToIndex { index, alignment } => {
                    if let Ok(index) = usize::try_from(index) {
                        changed |= self.position_row(&path, node, item, index, alignment);
                    }
                }
                ScrollAction::ToBusinessKey { key, alignment } => {
                    if let Some(index) = node
                        .row_locator()
                        .as_ref()
                        .and_then(|locator| locator.business_position(key))
                    {
                        changed |= self.position_row(&path, node, item, index, alignment);
                    }
                }
                ScrollAction::ToRowKey {
                    key,
                    source_index,
                    alignment,
                } => {
                    if let Some(index) = node.displayed_row_for_key(key, source_index) {
                        changed |= self.position_row(&path, node, item, index, alignment);
                    }
                }
                ScrollAction::ToColumn { column, alignment } => {
                    changed |= self.position_column(&path, item, column, alignment);
                }
                ScrollAction::ToCell {
                    row,
                    column,
                    horizontal,
                    vertical,
                } => {
                    if let Ok(row) = usize::try_from(row) {
                        changed |= self.position_cell(
                            &path,
                            node,
                            item,
                            (row, column),
                            (horizontal, vertical),
                        );
                    }
                }
                ScrollAction::ToCellAtRowKey {
                    key,
                    source_index,
                    column,
                    horizontal,
                    vertical,
                } => {
                    if let Some(row) = node.displayed_row_for_key(key, source_index) {
                        changed |= self.position_cell(
                            &path,
                            node,
                            item,
                            (row, column),
                            (horizontal, vertical),
                        );
                    }
                }
            }
        }
        changed
    }

    fn position_cell(
        &mut self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
        (row, column): (usize, i64),
        (horizontal, vertical): (ScrollAlignment, ScrollAlignment),
    ) -> bool {
        // Geometry comes from the fresh scene, including column visibility and resizing.
        if !node
            .list_view()
            .metrics
            .zip(item.table.as_ref())
            .is_some_and(|(list, table)| {
                row < list.row_count
                    && usize::try_from(column).is_ok_and(|column| table.is_column_visible(column))
            })
        {
            return false;
        }
        let x = self.position_column(path, item, column, horizontal);
        let y = self.position_row(path, node, item, row, vertical);
        x || y
    }

    fn position_row(
        &mut self,
        path: &[usize],
        node: &Node,
        item: &LayoutNode,
        index: usize,
        alignment: ScrollAlignment,
    ) -> bool {
        if !node
            .list_view()
            .metrics
            .is_some_and(|list| index < list.row_count)
        {
            return false;
        }
        let view = viewport(item);
        let cells = ViewCells::new(node, view.width);
        if index < cells.frozen_rows(view.height) {
            return false;
        }
        self.position_axis(
            path,
            item,
            Orientation::Vertical,
            (cells.top(index) as f32, cells.height(index)),
            cells.leading_clearance(index, view.height),
            alignment,
        )
    }

    fn position_column(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        column: i64,
        alignment: ScrollAlignment,
    ) -> bool {
        let Some((column, table)) = usize::try_from(column).ok().zip(item.table.as_ref()) else {
            return false;
        };
        let Some((start, width)) = table.column_scroll_extent(column) else {
            return false;
        };
        self.position_axis(
            path,
            item,
            Orientation::Horizontal,
            (start, width),
            0.0,
            alignment,
        )
    }

    fn position_axis(
        &mut self,
        path: &[usize],
        item: &LayoutNode,
        axis: Orientation,
        (start, length): (f32, f32),
        leading: f32,
        alignment: ScrollAlignment,
    ) -> bool {
        let Some(scroll) = item.scroll_on(axis) else {
            return false;
        };
        let offsets = match axis {
            Orientation::Horizontal => self.horizontal_scroll_offsets(),
            Orientation::Vertical => self.scroll_offsets(),
        };
        // Earlier commands in this delivery may have moved the same axis already.
        let current = item
            .bound_offset(axis)
            .or_else(|| offsets.get(path).copied())
            .unwrap_or(scroll.offset);
        let viewport = item.scroll_viewport(axis);
        let page = match axis {
            Orientation::Horizontal => viewport.width,
            Orientation::Vertical => viewport.height,
        };
        if page <= 0.0 {
            return false;
        }
        let offset = position(
            ScrollLayout::new(current + leading, scroll.max_offset + leading),
            start,
            length,
            page - leading,
            alignment,
        );
        self.set_viewport_offset(path, item, axis, f64::from(offset - leading))
    }
}

/// Content viewports can reveal items that already have a stable layout path.
pub(crate) fn reveals_focus(node: &Node, item: &LayoutNode) -> bool {
    can_reveal_focus(node)
        && [Orientation::Horizontal, Orientation::Vertical]
            .into_iter()
            .any(|axis| {
                item.scroll_on(axis)
                    .is_some_and(|axis| axis.max_offset > 0.0)
            })
}

fn can_reveal_focus(node: &Node) -> bool {
    matches!(
        node.kind.behavior(),
        xrack_runtime::ControlBehavior::Viewport
    ) && node.boolean("auto-reveal-focus", node.kind == ItemKind::ScrollView)
}

pub(crate) fn plan_keyboard_avoidance(
    scene: &Node,
    layout: &LayoutNode,
    editor: &[usize],
    mut field: Rect,
    keyboard: Rect,
    previous: Option<(&[usize], f32)>,
    require_visible: bool,
) -> Option<(Vec<usize>, f32)> {
    const GAP: f32 = 8.0;
    let previous = previous.and_then(|(path, offset)| {
        let item = layout.at_path(path)?;
        matches!(
            scene.at_path(path)?.kind,
            ItemKind::ScrollView | ItemKind::Flickable
        )
        .then(|| {
            (
                path,
                item.world_transform()
                    .map_vector(Point { x: 0.0, y: offset })
                    .y,
            )
        })
    });
    let applied_shift = |path: &[usize]| {
        previous
            .filter(|(owner, _)| path.len() > owner.len() && path.starts_with(owner))
            .map_or(0.0, |(_, y)| y)
    };
    // Always compare against the original position so moving the keyboard
    // away restores the layout, even if the shifted editor is already visible.
    field.y -= applied_shift(editor);
    let overlap = field.intersect(keyboard);
    if overlap.width <= 0.0 || overlap.height <= 0.0 {
        return None;
    }
    for depth in (0..editor.len()).rev() {
        let path = &editor[..depth];
        let node = scene.at_path(path)?;
        if is_window_overlay(node.kind) {
            break;
        }
        let item = layout.at_path(path)?;
        if !item.visible || !item.enabled || !can_reveal_focus(node) {
            continue;
        }
        let mut bounds = item.visible_window_bounds(item.scroll_viewport(Orientation::Vertical));
        bounds.y -= applied_shift(path);
        let visible = bounds.intersect(field);
        if require_visible && (visible.width <= 0.0 || visible.height <= 0.0) {
            continue;
        }
        let shifts = [
            keyboard.y - GAP - field.y - field.height,
            keyboard.y + keyboard.height + GAP - field.y,
        ];
        let shift = shifts
            .into_iter()
            .filter(|shift| {
                field.y + shift >= bounds.y
                    && field.y + field.height + shift <= bounds.y + bounds.height
            })
            .min_by(|left, right| left.abs().total_cmp(&right.abs()));
        if let Some(shift) = shift
            && let Some(local) = item.map_delta_from_window(Point { x: 0.0, y: shift })
            && local.x.abs() < 0.01
            && local.y.is_finite()
        {
            return Some((path.to_vec(), local.y));
        }
    }
    None
}

pub(crate) struct ScrollPosition {
    depth: usize,
    axis: Orientation,
    offset: f32,
}

#[derive(Clone, Copy)]
enum RevealMode {
    Focus,
    Child {
        viewport_depth: usize,
        horizontal: ScrollAlignment,
        vertical: ScrollAlignment,
    },
}

fn independent_content(node: &Node) -> bool {
    is_window_overlay(node.kind)
        || node.is_control_part()
        || matches!(
            node.kind,
            ItemKind::Menu | ItemKind::Tooltip | ItemKind::Shortcut
        )
}

fn find_scroll_child(
    node: &Node,
    path: &mut Vec<usize>,
    matches: &mut impl FnMut(&Node) -> bool,
) -> bool {
    if independent_content(node) || !node.is_visible() {
        return false;
    }
    if matches(node) {
        return true;
    }
    for (index, child) in node.materialized_children() {
        path.push(index);
        if find_scroll_child(child, path, matches) {
            return true;
        }
        path.pop();
    }
    false
}

pub(crate) fn plan_focus_scroll(
    scene: &Node,
    layout: &LayoutNode,
    path: &[usize],
    rect: Rect,
) -> Option<Vec<ScrollPosition>> {
    plan_scroll(
        (scene, layout),
        path,
        rect,
        RevealMode::Focus,
        |_, _, _, offset| offset,
    )
}

/// Resolve a complete reveal before changing any bound offsets. Each outer
/// viewport receives the clipped rectangle produced by its inner viewport.
fn plan_scroll(
    (scene, layout): (&Node, &LayoutNode),
    path: &[usize],
    mut rect: Rect,
    mode: RevealMode,
    current_offset: impl Fn(&[usize], &LayoutNode, Orientation, f32) -> f32,
) -> Option<Vec<ScrollPosition>> {
    let focus = matches!(mode, RevealMode::Focus);
    let scope = match mode {
        RevealMode::Focus => 0,
        RevealMode::Child { viewport_depth, .. } => viewport_depth,
    };
    let mut ancestors = Vec::with_capacity(path.len() + 1);
    let (mut node, mut item) = (scene, layout);
    ancestors.push((node, item));
    for &index in path {
        node = node.child_at(index)?;
        item = item.child_at(index)?;
        ancestors.push((node, item));
    }
    let mut plan = Vec::new();
    for depth in (scope + 1..ancestors.len()).rev() {
        let (child, item) = ancestors[depth];
        if is_window_overlay(child.kind) || child.scene_texture_only() {
            let clipped = item.clip_rect(rect);
            return (clipped.width > 0.0 && clipped.height > 0.0).then_some(plan);
        }
        rect = item.local_transform().map_rect(rect);
        let (parent, item) = ancestors[depth - 1];
        if !item.visible || focus && !item.enabled || parent.is_control_part() {
            return None;
        }
        let content_viewport = matches!(
            parent.kind.behavior(),
            xrack_runtime::ControlBehavior::Viewport
        );
        if if focus {
            reveals_focus(parent, item)
        } else {
            content_viewport
        } {
            for axis in [Orientation::Horizontal, Orientation::Vertical] {
                let Some(scroll) = item
                    .scroll_on(axis)
                    .filter(|scroll| scroll.max_offset > 0.0)
                else {
                    continue;
                };
                let viewport = item.scroll_viewport(axis);
                let reversed = item.scroll_axis_reversed(axis);
                let before = current_offset(&path[..depth - 1], item, axis, scroll.offset);
                shift_rect(&mut rect, axis, reversed, before - scroll.offset);
                let (start, length, page) = match axis {
                    Orientation::Horizontal => (
                        if reversed {
                            viewport.x + viewport.width - rect.x - rect.width
                        } else {
                            rect.x - viewport.x
                        },
                        rect.width,
                        viewport.width,
                    ),
                    Orientation::Vertical => (rect.y - viewport.y, rect.height, viewport.height),
                };
                if page <= 0.0 {
                    return None;
                }
                let alignment = match mode {
                    RevealMode::Child {
                        horizontal,
                        vertical,
                        ..
                    } if depth - 1 == scope => match axis {
                        Orientation::Horizontal => horizontal,
                        Orientation::Vertical => vertical,
                    },
                    _ => ScrollAlignment::Contain,
                };
                let offset = position(
                    ScrollLayout::new(before, scroll.max_offset),
                    before + start,
                    length,
                    page,
                    alignment,
                )
                .clamp(0.0, scroll.max_offset);
                if offset != before {
                    plan.push(ScrollPosition {
                        depth: depth - 1,
                        axis,
                        offset,
                    });
                    shift_rect(&mut rect, axis, reversed, offset - before);
                }
            }
        }
        if content_viewport || item.table.is_some() {
            rect = rect.intersect(item.scroll_viewport(Orientation::Vertical));
        } else if (parent.kind == ItemKind::Rectangle || xrack_runtime::is_pane(parent.kind))
            && parent.boolean("clip", false)
        {
            rect = crate::RoundedClip::content_box(parent, item.bounds).clip_rect(rect);
        } else if !item.allows_overflow() {
            rect = rect.intersect(item.bounds);
        }
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
    }
    if focus {
        rect = layout.clip_rect(rect);
    }
    (rect.width > 0.0 && rect.height > 0.0).then_some(plan)
}

fn shift_rect(rect: &mut Rect, axis: Orientation, reversed: bool, delta: f32) {
    let displacement = if reversed { delta } else { -delta };
    match axis {
        Orientation::Horizontal => rect.x += displacement,
        Orientation::Vertical => rect.y += displacement,
    }
}

impl Interaction {
    pub(crate) fn reveal_focus_in_viewports(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
        rect: Rect,
    ) -> bool {
        let Some(plan) = plan_focus_scroll(scene, layout, path, rect) else {
            return false;
        };
        self.apply_reveal_plan(layout, path, plan)
    }

    fn apply_reveal_plan(
        &mut self,
        layout: &LayoutNode,
        path: &[usize],
        plan: Vec<ScrollPosition>,
    ) -> bool {
        let mut changed = false;
        for request in plan {
            let path = &path[..request.depth];
            if let Some(item) = layout.at_path(path) {
                changed |=
                    self.set_viewport_offset(path, item, request.axis, f64::from(request.offset));
            }
        }
        changed
    }
}

fn position(
    scroll: ScrollLayout,
    top: f32,
    height: f32,
    viewport: f32,
    alignment: ScrollAlignment,
) -> f32 {
    match alignment {
        ScrollAlignment::Beginning => top,
        ScrollAlignment::Center => top + (height - viewport) * 0.5,
        ScrollAlignment::End => top + height - viewport,
        ScrollAlignment::Visible
            if top < scroll.offset + viewport && top + height > scroll.offset =>
        {
            scroll.offset
        }
        ScrollAlignment::Contain | ScrollAlignment::Visible if height > viewport => top,
        ScrollAlignment::Contain | ScrollAlignment::Visible => {
            scroll.revealing(top, height, viewport).offset
        }
    }
}
