use super::area_2d::Area2DFrame;
use crate::view::projection::VirtualProjection;
use crate::{
    Interaction, LayoutNode, OverscrollFrame, Rect, Size, Target,
    frame_projection::{absolute_leaf_changes, reproject},
    item::ItemRef,
};
use std::{
    borrow::Cow,
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
};
use web_time::Instant;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{
    ChangeSignal, Component, MountedItemId, Node, Property, RoutedEvent, RowKey, SceneDelta,
    SceneFeature,
};

type MountedPaths = BTreeMap<MountedItemId, Option<Vec<usize>>>;

/// The host work remaining after applying a queued command to a prepared frame.
#[doc(hidden)]
pub enum FrameRequestOutcome {
    Skipped,
    Focus {
        command: Option<xrack_runtime::TextCommand>,
        scrolled: bool,
    },
    TextEdited {
        focused: bool,
    },
    SceneTouch,
}

/// One resolved node and its matching layout in a prepared frame.
#[doc(hidden)]
pub struct FrameItem<'a> {
    pub path: Cow<'a, [usize]>,
    pub node: &'a Node,
    pub layout: &'a LayoutNode,
}

struct FrameInput {
    scene: Rc<Node>,
    viewport: Size,
    offsets: BTreeMap<Vec<usize>, f32>,
    horizontal_offsets: BTreeMap<Vec<usize>, f32>,
    tumbler_preview: Option<(Vec<usize>, f32)>,
    slider_preview: Option<(Vec<usize>, f64)>,
    scene_slider_previews: Vec<(Vec<usize>, Option<usize>, f64)>,
    switch_previews: Vec<(Vec<usize>, Option<RowKey>, f32)>,
    swipe_preview: Option<(Vec<usize>, Option<RowKey>, f32)>,
    drawer_preview: Option<(Vec<usize>, f32)>,
    overscroll: OverscrollFrame,
    floating_keyboard: Option<Rect>,
    keyboard_avoidance: Option<(Vec<usize>, f32)>,
}

#[derive(Debug)]
pub(crate) struct WindowChildChanges {
    before: Weak<LayoutNode>,
    current: Weak<LayoutNode>,
    before_scene: Node,
    current_scene: Node,
    children: Vec<(Vec<usize>, Rect)>,
}

impl WindowChildChanges {
    pub(crate) fn between(
        &self,
        before: &LayoutNode,
        current: &LayoutNode,
        before_scene: &Node,
        current_scene: &Node,
    ) -> Option<&[(Vec<usize>, Rect)]> {
        // A clone, a mutable Rc, or a skipped frame can have unrelated geometry
        // even when it carries the same metadata.
        (std::ptr::eq(self.before.as_ptr(), before)
            && std::ptr::eq(self.current.as_ptr(), current)
            && self.before_scene.shares_storage_with(before_scene)
            && self.current_scene.shares_storage_with(current_scene))
        .then_some(&self.children)
    }
}

struct RetiredPositions {
    layout: Rc<LayoutNode>,
    changes: Rc<WindowChildChanges>,
}

impl RetiredPositions {
    fn into_current(self) -> Option<LayoutNode> {
        let mut layout = Rc::into_inner(self.layout)?;
        apply_positions(&mut layout, &self.changes.children);
        Some(layout)
    }
}

fn apply_positions(layout: &mut LayoutNode, changes: &[(Vec<usize>, Rect)]) {
    for (path, bounds) in changes {
        let mut child = &mut *layout;
        for &index in path {
            child = &mut child.children[index];
        }
        child.bounds = *bounds;
    }
}

pub use xrack_runtime::update_profile::{FramePreparation, FrameReason};

/// The final scene and geometry for one frame.
///
/// This pairs scene nodes with their matching layout. Focus and geometry
/// bindings resolve through weak references to component state.
#[derive(Clone)]
pub struct PreparedFrame {
    pub(crate) source_generation: u64,
    delta: SceneDelta,
    scene: Rc<Node>,
    layout: Rc<LayoutNode>,
    viewport: Size,
    generation: u64,
    reason: FrameReason,
    uses_base_scene: bool,
    mounted_paths: Rc<OnceCell<MountedPaths>>,
}

impl PreparedFrame {
    /// Use a named authored lens for drawing and picking in this preview frame.
    #[doc(hidden)]
    pub fn apply_preview_camera(&mut self, target: &Target, name: &str, reference: &str) -> bool {
        use xrack_runtime::Bounds3D;

        let Some(item) = self.resolve_target(target) else {
            return false;
        };
        let rect = item.layout.bounds;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            item.node.properties.get(Prop::MODEL)
        else {
            return false;
        };
        if item.node.kind != xrack_runtime::ItemKind::SceneView3D
            || !item.layout.visible
            || model.named_row(name) != Some(model.resolve_node(reference))
            || model
                .camera(name, [rect.width.into(), rect.height.into()])
                .is_none()
        {
            return false;
        }
        let path = item.path.into_owned();
        let Some(view) = self.preview_view_mut(&path) else {
            return false;
        };
        view.write_input("camera", name.to_owned());
        view.write_input("camera-fit", Bounds3D::default());
        // Audition the selected lens instead of presenting an application's relay texture.
        for name in [
            "input-capture",
            "scene-color-capture",
            "scene-depth-capture",
            "render-overrides",
        ] {
            view.write_input(name, String::new());
        }
        true
    }

    /// Change only the camera used to draw and inspect this prepared preview frame.
    #[doc(hidden)]
    pub fn apply_preview_camera_fit(
        &mut self,
        target: &Target,
        bounds: xrack_runtime::Bounds3D,
        navigation: xrack_runtime::scene3d::PreviewCameraNavigation,
    ) -> bool {
        let Some(item) = self.resolve_target(target) else {
            return false;
        };
        if item.node.kind != xrack_runtime::ItemKind::SceneView3D || !bounds.valid() {
            return false;
        }
        let path = item.path.into_owned();
        let Some(view) = self.preview_view_mut(&path) else {
            return false;
        };
        view.write_input(xrack_runtime::scene3d::PREVIEW_CAMERA_FIT, bounds);
        if navigation != xrack_runtime::scene3d::PreviewCameraNavigation::default() {
            view.write_input(
                xrack_runtime::scene3d::PREVIEW_CAMERA_ORBIT,
                navigation.orbit,
            );
            view.write_input(xrack_runtime::scene3d::PREVIEW_CAMERA_PAN, navigation.pan);
        }
        true
    }

    fn preview_view_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        self.uses_base_scene = false;
        self.delta = SceneDelta::default();
        path.iter()
            .try_fold(Rc::make_mut(&mut self.scene), |node, &index| {
                node.child_at_mut(index)
            })
    }

    pub fn scene(&self) -> &Rc<Node> {
        &self.scene
    }

    pub fn layout(&self) -> &Rc<LayoutNode> {
        &self.layout
    }

    pub fn parts(&self) -> (&Rc<Node>, &Rc<LayoutNode>) {
        (&self.scene, &self.layout)
    }

    /// Look up a path in this frame's prepared scene and layout. Paths may
    /// change across frames. An unmaterialized child returns `None`.
    pub fn item_at(&self, path: &[usize]) -> Option<ItemRef<'_, '_>> {
        path.iter().try_fold(
            ItemRef {
                node: &self.scene,
                layout: &self.layout,
            },
            |item, &index| item.child_at(index),
        )
    }

    /// Resolve a captured target at its current position in this frame.
    pub fn resolve_target<'a>(&'a self, target: &'a Target) -> Option<FrameItem<'a>> {
        if let Some((node, layout)) = target
            .node_in(&self.scene)
            .zip(self.layout.at_path(&target.path))
        {
            return Some(FrameItem {
                path: Cow::Borrowed(&target.path),
                node,
                layout,
            });
        }
        if let Some(id) = target.mounted_item() {
            let item = self.resolve_item(id)?;
            target.node_at(&self.scene, &item.path)?;
            return Some(item);
        }
        let moved = crate::input::moved_row_target(target, &self.scene, &self.layout)?;
        let ItemRef { node, layout } = self.item_at(&moved.path)?;
        Some(FrameItem {
            path: Cow::Owned(moved.path),
            node,
            layout,
        })
    }

    /// Look up a live item independently of the path stored by a caller.
    pub fn resolve_item(&self, id: MountedItemId) -> Option<FrameItem<'_>> {
        fn collect(
            node: &Node,
            layout: &LayoutNode,
            path: &mut Vec<usize>,
            paths: &mut MountedPaths,
        ) {
            if node.shared_subtree_excludes(SceneFeature::MountedItem) {
                return;
            }
            if let Some(item) = node.mounted_item() {
                paths
                    .entry(item.id())
                    .and_modify(|path| *path = None)
                    .or_insert_with(|| Some(path.clone()));
            }
            for (index, child, placed) in layout.children_in_scene_order(node) {
                path.push(index);
                collect(child, placed, path, paths);
                path.pop();
            }
        }

        let paths = self.mounted_paths.get_or_init(|| {
            let mut paths = BTreeMap::new();
            collect(&self.scene, &self.layout, &mut Vec::new(), &mut paths);
            paths
        });
        let path = paths.get(&id)?.as_deref()?;
        let ItemRef { node, layout } = self.item_at(path)?;
        if !node.mounted_item()?.is_live() {
            return None;
        }
        Some(FrameItem {
            path: Cow::Borrowed(path),
            node,
            layout,
        })
    }

    /// Deliver to the live instance after resolving it in this frame.
    pub fn dispatch(
        &self,
        component: &mut impl Component,
        target: &Target,
        event: RoutedEvent<'_>,
    ) -> bool {
        self.resolve_target(target).is_some_and(|item| {
            item.layout.visible
                && item.layout.enabled
                && event.deliver_input(component, &self.scene, &item.path)
        })
    }

    /// Resolve and apply one command before the host advances to the next.
    pub fn apply_input_request(
        &self,
        component: &mut impl Component,
        input: &mut Interaction,
        scene_touches: &mut crate::SceneTouches,
        request: xrack_runtime::QueuedFocusRequest,
    ) -> FrameRequestOutcome {
        use xrack_runtime::QueuedFocusRequest;
        match request {
            QueuedFocusRequest::Focus(request) => {
                let Some(request) = request.resolve() else {
                    return FrameRequestOutcome::Skipped;
                };
                let (command, scrolled) =
                    input.apply_focus_request_with_scroll(&self.scene, &self.layout, request);
                FrameRequestOutcome::Focus { command, scrolled }
            }
            QueuedFocusRequest::SceneTouch(request) => {
                if scene_touches.apply(input, component, &self.scene, &self.layout, request) {
                    FrameRequestOutcome::SceneTouch
                } else {
                    FrameRequestOutcome::Skipped
                }
            }
            QueuedFocusRequest::RichText { target, command } => {
                if input.apply_rich_text_command(
                    component,
                    &self.scene,
                    &self.layout,
                    &target,
                    command,
                    Instant::now(),
                ) {
                    FrameRequestOutcome::TextEdited { focused: true }
                } else {
                    FrameRequestOutcome::Skipped
                }
            }
            QueuedFocusRequest::ReplaceText {
                target,
                replacement,
            } => input
                .apply_text_replacement(
                    component,
                    &self.scene,
                    &self.layout,
                    &target,
                    &replacement,
                    Instant::now(),
                )
                .map_or(FrameRequestOutcome::Skipped, |target| {
                    FrameRequestOutcome::TextEdited {
                        focused: input.focused.as_ref() == Some(&target),
                    }
                }),
        }
    }

    /// Resolve window schedulers' registrations against this prepared scene.
    pub fn window_effects(&self) -> crate::WindowEffects {
        crate::WindowEffects::collect(&self.scene, &self.layout)
    }

    pub fn into_parts(self) -> (Rc<Node>, Rc<LayoutNode>) {
        (self.scene, self.layout)
    }

    /// Logical viewport used to prepare this frame.
    pub fn viewport(&self) -> Size {
        self.viewport
    }

    /// Changes when the scene or its layout changes.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Relative to the previous output of this cache, including virtual rows.
    /// A consumer which skipped a frame must check both snapshot identities.
    pub fn scene_delta(&self) -> &SceneDelta {
        &self.delta
    }

    pub fn preparation(&self) -> FramePreparation {
        self.reason.preparation()
    }

    /// Primary reason for this frame's layout decision.
    pub fn reason(&self) -> FrameReason {
        self.reason
    }

    /// Whether preparation used the base tree without creating a derived scene.
    pub fn uses_base_scene(&self) -> bool {
        self.uses_base_scene
    }
}

/// Reuses layout until the base scene, geometry, or an observed row changes.
#[derive(Default)]
#[doc(hidden)]
pub struct FrameCache {
    input: Option<FrameInput>,
    output: Weak<Node>,
    rows: Option<VirtualProjection>,
    input_changed: ChangeSignal,
    invalidation: Cell<Option<FrameReason>>,
    prepared: Property<(Option<Rc<Node>>, Rc<LayoutNode>)>,
    uses_base_scene: bool,
    typography: Option<Weak<()>>,
    generation: u64,
    layout: Weak<LayoutNode>,
    recyclable: Option<Rc<LayoutNode>>,
    mounted_paths: Rc<OnceCell<MountedPaths>>,
    retired_positions: Option<RetiredPositions>,
    #[cfg(any(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        feature = "web-3d"
    ))]
    spatial_physics: Option<xrack_runtime::scene3d::SpatialPhysicsFrame>,
    area_2d: Option<Area2DFrame>,
}

impl FrameCache {
    /// Invalidate layout when host geometry changes outside the scene or input state.
    pub fn invalidate_geometry(&self) {
        self.invalidation.set(Some(FrameReason::HostGeometry));
        self.input_changed.notify();
    }

    pub fn update_typography(&mut self, revision: Option<Rc<()>>) {
        let revision = revision.as_ref().map(Rc::downgrade);
        let same = match (&self.typography, &revision) {
            (Some(old), Some(new)) => old.ptr_eq(new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.typography = revision;
            self.invalidation.set(Some(FrameReason::Typography));
            self.input_changed.notify();
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.prepared.is_dirty()
    }

    pub fn slider_preview_changed(&self, input: &Interaction) -> bool {
        self.input
            .as_ref()
            .and_then(|last| last.slider_preview.as_ref())
            .map(|(path, fraction)| (path.as_slice(), *fraction))
            != input.slider_preview_position()
            || !self
                .input
                .as_ref()
                .into_iter()
                .flat_map(|last| &last.scene_slider_previews)
                .map(|(path, thumb, fraction)| (path.as_slice(), *thumb, *fraction))
                .eq(input.scene_slider_previews())
    }

    pub fn prepare(
        &mut self,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
        resolve: impl FnOnce(Rc<Node>) -> (Rc<Node>, LayoutNode),
    ) -> PreparedFrame {
        self.prepare_impl(scene, viewport, input, false, |scene, _| resolve(scene))
    }

    #[doc(hidden)]
    pub fn prepare_reusing(
        &mut self,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
        resolve: impl FnOnce(Rc<Node>, Option<LayoutNode>) -> (Rc<Node>, LayoutNode),
    ) -> PreparedFrame {
        self.prepare_impl(scene, viewport, input, true, resolve)
    }

    fn prepare_impl(
        &mut self,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
        recycle: bool,
        resolve: impl FnOnce(Rc<Node>, Option<LayoutNode>) -> (Rc<Node>, LayoutNode),
    ) -> PreparedFrame {
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-3d"
        ))]
        let scene = if self.spatial_physics.is_some()
            || scene.contains_scene_feature(SceneFeature::SpatialPhysics)
        {
            self.spatial_physics
                .get_or_insert_with(Default::default)
                .prepare(scene)
        } else {
            scene
        };
        let previous_output = self.output.upgrade();
        let mut prepared_delta = None;
        let changed_scene = self
            .input
            .as_ref()
            .is_none_or(|input| !Rc::ptr_eq(&input.scene, &scene));
        let offsets = input.scroll_offsets();
        let horizontal_offsets = input.horizontal_scroll_offsets();
        let tumbler_preview = input.tumbler_preview();
        let switch_previews = input.switch_previews();
        let swipe_preview = input.swipe_preview();
        let drawer_preview = input.drawer_preview();
        let overscroll = input.overscroll_frame();
        let floating_keyboard = input.floating_keyboard();
        let keyboard_avoidance = input.keyboard_avoidance();
        let same_geometry_inputs = self.input.as_ref().is_some_and(|last| {
            last.viewport == viewport
                && &last.offsets == offsets
                && &last.horizontal_offsets == horizontal_offsets
                && last.overscroll == overscroll
                && last.floating_keyboard == floating_keyboard
                && last
                    .keyboard_avoidance
                    .as_ref()
                    .map(|(path, shift)| (path.as_slice(), *shift))
                    == keyboard_avoidance
                && !self.slider_preview_changed(input)
                && last
                    .tumbler_preview
                    .as_ref()
                    .map(|(path, offset)| (path.as_slice(), *offset))
                    == tumbler_preview
                && last
                    .switch_previews
                    .iter()
                    .map(|(path, key, position)| (path.as_slice(), *key, *position))
                    .eq(switch_previews)
                && last
                    .swipe_preview
                    .as_ref()
                    .map(|(path, key, offset)| (path.as_slice(), *key, *offset))
                    == swipe_preview
                && last
                    .drawer_preview
                    .as_ref()
                    .map(|(path, reveal)| (path.as_slice(), *reveal))
                    == drawer_preview
        });
        // Record the cause while the old frame is available. Do not rescan
        // the scene for diagnostics. A changed viewport precedes input changes.
        let invalidation = self.invalidation.take();
        let miss = match self.input.as_ref() {
            None => FrameReason::Initial,
            Some(last) if last.viewport != viewport => FrameReason::Viewport,
            _ if !same_geometry_inputs => FrameReason::Interaction,
            _ if self.prepared.is_dirty() => invalidation.unwrap_or(FrameReason::Dependency),
            _ if !self.uses_base_scene => FrameReason::DerivedScene,
            _ => FrameReason::SceneGeometry,
        };
        let mut projection = None;
        let mut projected_positions = false;
        if same_geometry_inputs && let Some(last) = &mut self.input {
            if !Rc::ptr_eq(&last.scene, &scene) {
                let compatible = (self.uses_base_scene || self.rows.is_some()) && {
                    let delta = SceneDelta::between(&last.scene, &scene);
                    let reuse = if delta.is_full() {
                        last.scene.same_frame_inputs(&scene)
                    } else {
                        delta.permits_layout_reuse()
                    };
                    if previous_output
                        .as_ref()
                        .is_some_and(|old| old.shares_storage_with(&last.scene))
                    {
                        prepared_delta = Some(delta);
                    }
                    reuse
                        && (self.uses_base_scene
                            || (!self.prepared.is_dirty()
                                && self
                                    .rows
                                    .as_mut()
                                    .is_some_and(|rows| rows.rebase(&last.scene, &scene))))
                };
                if !compatible {
                    if self.uses_base_scene
                        && !self.prepared.is_dirty()
                        && let Some(layout) = self.layout.upgrade()
                    {
                        if let Some(changed_children) =
                            absolute_leaf_changes(&last.scene, &scene, &layout)
                        {
                            let mut next = self
                                .retired_positions
                                .take()
                                .filter(|_| recycle)
                                .and_then(RetiredPositions::into_current)
                                .unwrap_or_else(|| (*layout).clone());
                            apply_positions(&mut next, &changed_children);
                            projection = Some(Rc::new_cyclic(|current| {
                                let changes = Rc::new(WindowChildChanges {
                                    before: Rc::downgrade(&layout),
                                    current: current.clone(),
                                    before_scene: (*last.scene).clone(),
                                    current_scene: (*scene).clone(),
                                    children: changed_children,
                                });
                                self.retired_positions = recycle.then(|| RetiredPositions {
                                    layout,
                                    changes: changes.clone(),
                                });
                                next.details_mut().window_child_changes = Some(changes);
                                next
                            }));
                            projected_positions = true;
                        } else {
                            projection = reproject(&last.scene, &scene, &layout).map(Rc::new);
                        }
                    }
                    self.input_changed.notify();
                }
                last.scene = scene.clone();
            }
        } else {
            self.input = Some(FrameInput {
                scene: scene.clone(),
                viewport,
                offsets: offsets.clone(),
                horizontal_offsets: horizontal_offsets.clone(),
                overscroll,
                floating_keyboard,
                keyboard_avoidance: keyboard_avoidance.map(|(path, shift)| (path.to_vec(), shift)),
                tumbler_preview: tumbler_preview.map(|(path, offset)| (path.to_vec(), offset)),
                slider_preview: input
                    .slider_preview_position()
                    .map(|(path, fraction)| (path.to_vec(), fraction)),
                scene_slider_previews: input
                    .scene_slider_previews()
                    .map(|(path, thumb, fraction)| (path.to_vec(), thumb, fraction))
                    .collect(),
                switch_previews: input
                    .switch_previews()
                    .map(|(path, key, position)| (path.to_vec(), key, position))
                    .collect(),
                swipe_preview: swipe_preview
                    .map(|(path, key, offset)| (path.to_vec(), key, offset)),
                drawer_preview: drawer_preview.map(|(path, reveal)| (path.to_vec(), reveal)),
            });
            self.input_changed.notify();
        }
        if !recycle || self.prepared.is_dirty() && !projected_positions {
            self.retired_positions = None;
        }
        let recyclable = if recycle && self.prepared.is_dirty() && projection.is_none() {
            // The host can still hold the current layout for reconciliation.
            // Give it a frame to release that snapshot before taking ownership.
            let previous = self.recyclable.take().and_then(Rc::into_inner);
            self.recyclable = self.layout.upgrade();
            previous
        } else {
            self.recyclable = None;
            None
        };
        let mut reused = true;
        let projected = projection.is_some();
        let (prepared, layout) = self.prepared.get(|| {
            reused = false;
            self.input_changed.track();
            self.rows = None;
            if let Some(layout) = projection {
                return (None, layout);
            }
            let (prepared, layout) = resolve(scene.clone(), recyclable);
            self.uses_base_scene = Rc::ptr_eq(&scene, &prepared);
            if !self.uses_base_scene {
                self.rows = VirtualProjection::capture(&scene, &prepared, &layout);
            }
            (
                (!self.uses_base_scene && self.rows.is_none()).then_some(prepared),
                Rc::new(layout),
            )
        });
        self.layout = Rc::downgrade(&layout);
        let reason = match (reused, projected) {
            (true, _) if changed_scene => FrameReason::CompatibleScene,
            (true, _) => FrameReason::Unchanged,
            (_, true) if projected_positions => FrameReason::Position,
            (_, true) => FrameReason::Reprojection,
            _ => miss,
        };
        xrack_runtime::update_profile::layout(reason);
        if changed_scene || !reused {
            static NEXT_FRAME: AtomicU64 = AtomicU64::new(1);
            self.generation = NEXT_FRAME.fetch_add(1, Ordering::Relaxed);
            self.mounted_paths = Rc::default();
        }
        let scene = prepared
            .or_else(|| self.rows.as_ref().map(|rows| rows.scene.clone()))
            .unwrap_or(scene);
        let (scene, uses_base_scene) =
            if self.area_2d.is_some() || scene.contains_scene_feature(SceneFeature::Area2D) {
                let authored = scene.clone();
                let scene = self.area_2d.get_or_insert_with(Default::default).prepare(
                    scene,
                    &layout,
                    self.generation,
                );
                let uses_base = self.uses_base_scene && Rc::ptr_eq(&authored, &scene);
                (scene, uses_base)
            } else {
                (scene, self.uses_base_scene)
            };
        // Never publish a delta against the authored tree when the renderer
        // will see projected rows, physics results or a prepared preview.
        let delta = previous_output.map_or_else(SceneDelta::default, |previous| {
            if uses_base_scene && let Some(delta) = prepared_delta {
                return delta;
            }
            SceneDelta::between(&previous, &scene)
        });
        self.output = Rc::downgrade(&scene);
        PreparedFrame {
            source_generation: 0,
            delta,
            scene,
            layout,
            viewport,
            generation: self.generation,
            reason,
            uses_base_scene,
            mounted_paths: self.mounted_paths.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextMeasurer, layout_with_input};
    use xrack_runtime::Length;

    struct Metrics;

    impl TextMeasurer for Metrics {
        fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
            Size::default()
        }
    }

    #[test]
    fn position_projection_recycles_unobserved_layouts_and_preserves_shared_snapshots() {
        let viewport = Size::new(128.0, 96.0);
        let input = Interaction::default();
        let mut cache = FrameCache::default();
        let mut window = Node::new("Window", None);
        for _ in 0..2 {
            let mut tile = Node::new("Rectangle", None);
            tile.write_input("width", Length(16.0));
            tile.write_input("height", Length(16.0));
            tile.mark_paint_only_background();
            window.push_child(tile);
        }
        let mut scene = Rc::new(window);
        let prepare = |scene: Rc<Node>, _: Option<LayoutNode>| {
            let layout = layout_with_input(&scene, viewport, &mut Metrics, &input);
            (scene, layout)
        };
        let no_measure = |_, _| panic!("position and paint changes should reuse measurement");
        let (first_scene, first) = cache
            .prepare_reusing(scene.clone(), viewport, &input, prepare)
            .into_parts();
        let first_children = first.children.as_ptr();

        Rc::make_mut(&mut scene).children_mut()[0].write_input("x", Length(24.0));
        let (second_scene, second) = cache
            .prepare_reusing(scene.clone(), viewport, &input, no_measure)
            .into_parts();
        assert_eq!(
            second.window_child_changes_from(&first, &first_scene, &second_scene),
            Some(&[(vec![0], second.children[0].bounds)][..]),
        );
        assert_eq!(first.children[0].bounds.x, 0.0);
        drop(first);

        Rc::make_mut(&mut scene).children_mut()[0]
            .write_input("background", xrack_runtime::Color(0x123456ff));
        let (recolored_scene, unchanged) = cache
            .prepare_reusing(scene.clone(), viewport, &input, no_measure)
            .into_parts();
        assert!(Rc::ptr_eq(&second, &unchanged));

        Rc::make_mut(&mut scene).children_mut()[1].write_input("y", Length(13.0));
        Rc::make_mut(&mut scene).children_mut()[0]
            .write_input("background", xrack_runtime::Color(0x654321ff));
        let (third_scene, third) = cache
            .prepare_reusing(scene.clone(), viewport, &input, no_measure)
            .into_parts();
        assert_eq!(third.children.as_ptr(), first_children);
        assert_eq!(*third, prepare(scene.clone(), None).1);
        assert_eq!(second.children[1].bounds.y, 0.0);
        assert_eq!(
            third.window_child_changes_from(&second, &recolored_scene, &third_scene),
            Some(
                &[
                    (vec![0], third.children[0].bounds),
                    (vec![1], third.children[1].bounds)
                ][..]
            ),
        );
        assert!(
            third
                .window_child_changes_from(&second, &second_scene, &third_scene)
                .is_none()
        );
        let detached = third.as_ref().clone();
        assert!(
            detached
                .window_child_changes_from(&second, &recolored_scene, &third_scene)
                .is_none()
        );

        Rc::make_mut(&mut scene).children_mut()[0].write_input("x", Length(26.0));
        let (fourth_scene, fourth) = cache
            .prepare_reusing(scene.clone(), viewport, &input, no_measure)
            .into_parts();
        assert_eq!(*fourth, prepare(scene, None).1);
        assert!(
            fourth
                .window_child_changes_from(&second, &recolored_scene, &fourth_scene)
                .is_none()
        );
        assert_eq!(third.children[0].bounds.x, 24.0);
        assert_eq!(second.children[0].bounds.x, 24.0);
    }

    #[test]
    fn table_state_changes_reuse_geometry_until_track_inputs_change() {
        use xrack_runtime::{
            ItemViewState, SelectionTarget, TableHeader, TableSelection, TableSort,
        };
        let mut table = Node::new("TableView", Some("inventory"));
        let mut column = Node::new("TableColumn", None);
        column.write_input("width", Length(80.));
        table.table_view_mut().header = Some(TableHeader {
            columns: vec![column; 3].into(),
            sort: None,
            column_widths: Default::default(),
        });
        let size = Size::new(300., 180.);
        let input = Interaction::default();
        let mut frames = FrameCache::default();
        let prepare = |scene: Rc<Node>| {
            let geometry = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, geometry)
        };
        let first = frames.prepare(Rc::new(table.clone()), size, &input, prepare);
        table.set_model_stamp(Some((1, 7)));
        table.list_view_mut().selection = Some(Rc::new(TableSelection::default().snapshot(
            &3_i64,
            Some(0),
            SelectionTarget::Rows,
            3,
            false,
        )));
        let selected = frames.prepare(Rc::new(table.clone()), size, &input, |_| {
            panic!("selection remeasured")
        });
        assert!(Rc::ptr_eq(first.layout(), selected.layout()));
        assert!(first.scene().list_view().selection.is_none());
        assert!(selected.scene().list_view().selection.is_some());
        assert_eq!(selected.scene().model_stamp(), Some((1, 7)));
        assert!(matches!(
            selected.scene().item_view_state(),
            ItemViewState::Table(_)
        ));

        table.table_view_mut().header.as_mut().unwrap().sort = Some(TableSort {
            column: 0,
            descending: true,
        });
        let sorted = frames.prepare(Rc::new(table.clone()), size, &input, |_| {
            panic!("indicator remeasured")
        });
        assert!(Rc::ptr_eq(first.layout(), sorted.layout()));
        assert!(
            selected
                .scene()
                .table_view()
                .header
                .as_ref()
                .unwrap()
                .sort
                .is_none()
        );

        table
            .table_view_mut()
            .header
            .as_mut()
            .unwrap()
            .column_widths = vec![Some(132)].into();
        let resized = frames.prepare(Rc::new(table.clone()), size, &input, prepare);
        assert_eq!(resized.preparation(), FramePreparation::LaidOut);
        assert_eq!(resized.layout().as_ref(), &prepare(Rc::new(table)).1);
        assert_ne!(
            resized.layout().table.as_ref().unwrap().columns[0].width,
            first.layout().table.as_ref().unwrap().columns[0].width
        );
    }

    #[test]
    fn timer_rebinding_reuses_layout_and_replaces_the_scheduled_callback() {
        use xrack_runtime::{
            ItemMounts, PaintComparison, TimerConfig, TimerSlot, WindowRegistrations,
        };
        let mounts = ItemMounts::default();
        let timer = TimerSlot::default();
        let mut root = Node::new("Window", None);
        root.set_item_mount(&mounts, "clock");
        let register = |ms| timer.register(TimerConfig::new(ms, true, false).unwrap(), |_| true);
        let original = register(16);
        root.set_window_registrations(WindowRegistrations {
            timers: vec![original.clone()],
            ..Default::default()
        });
        let size = Size::new(120., 90.);
        let input = Interaction::default();
        let mut cache = FrameCache::default();
        let first = cache.prepare(Rc::new(root.clone()), size, &input, |scene| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        });
        let retained = first.window_effects();
        assert_eq!(retained.timers().next(), Some(&original));
        let replacement = register(30);
        root.set_window_registrations(WindowRegistrations {
            timers: vec![replacement.clone()],
            ..Default::default()
        });
        assert_eq!(retained.timers().count(), 0);
        let next = cache.prepare(Rc::new(root.clone()), size, &input, |_| {
            panic!("timer rebind")
        });
        assert_eq!(next.preparation(), FramePreparation::Reused);
        assert!(Rc::ptr_eq(first.layout(), next.layout()));
        assert!(next.generation() > first.generation());
        assert!(
            first
                .scene()
                .same_paint_inputs(next.scene(), PaintComparison::CompositedLayer)
        );
        assert!(first.scene().changes_to(next.scene()).input);
        assert_eq!(next.window_effects().timers().next(), Some(&replacement));
        root.set_window_registrations(WindowRegistrations::default());
        let removed = cache.prepare(Rc::new(root), size, &input, |_| panic!("timer removal"));
        assert!(Rc::ptr_eq(first.layout(), removed.layout()));
        assert_eq!(removed.window_effects().timers().count(), 0);
    }

    #[test]
    fn input_rebinding_reuses_geometry_but_publishes_the_new_target() {
        use xrack_runtime::FocusHandle;
        let first_handle = FocusHandle::default();
        let next_handle = FocusHandle::default();
        let mut editor = Node::new("TextInput", Some("editor"));
        editor.set_focus_handle(&first_handle);
        let mut root = Node::builder("Window", None).child(editor).build();
        root.set_natural_paint_order();
        let size = Size::new(120.0, 90.0);
        let input = Interaction::default();
        let mut cache = FrameCache::default();
        let first = cache.prepare(Rc::new(root.clone()), size, &input, |scene| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        });
        root.edit(|edit| edit.child(0, |child| child.set_focus_handle(&next_handle)));
        let next = cache.prepare(Rc::new(root), size, &input, |_| panic!("input only"));
        assert_eq!(next.preparation(), FramePreparation::Reused);
        assert!(Rc::ptr_eq(first.layout(), next.layout()));
        assert!(next.generation() > first.generation());
        let before = first.item_at(&[0]).unwrap().node;
        let after = next.item_at(&[0]).unwrap().node;
        assert_ne!(before.focus_target_id(), after.focus_target_id());
        assert_eq!(before.focus_handle(), Some(first_handle));
        assert_eq!(after.focus_handle(), Some(next_handle));
    }

    #[test]
    fn prepared_frames_distinguish_reuse_projection_and_layout() {
        use xrack_runtime::{Color, update_profile};

        let mut window = Node::new("Window", None);
        let mut child = Node::new("Rectangle", None);
        child.mark_paint_only_background();
        child.write_input("width", Length(40.0));
        child.write_input("height", Length(32.0));
        window.push_child(child);
        let mut base = Rc::new(window);
        let mut cache = FrameCache::default();
        let size = Size::new(120.0, 90.0);
        let input = Interaction::default();
        let resolve = |base: Rc<Node>| {
            let geometry = layout_with_input(&base, size, &mut Metrics, &input);
            (base, geometry)
        };
        let first = cache.prepare(base.clone(), size, &input, resolve);
        assert_eq!(first.preparation(), FramePreparation::LaidOut);
        assert_eq!(first.reason(), FrameReason::Initial);
        let idle = cache.prepare(base.clone(), size, &input, |_| panic!("unchanged"));
        assert_eq!(idle.reason(), FrameReason::Unchanged);

        Rc::make_mut(&mut base).children_mut()[0].write_input("background", Color(0x123456ff));
        let mut paint_generation = first.generation();
        let profile = update_profile::measure(|| {
            let next = cache.prepare(base.clone(), size, &input, |_| panic!("paint only"));
            paint_generation = next.generation();
            assert_eq!(next.reason(), FrameReason::CompatibleScene);
            assert_eq!(next.preparation(), FramePreparation::Reused);
            assert!(Rc::ptr_eq(next.parts().1, first.parts().1));
            assert!(next.generation() > first.generation());
        })
        .unwrap();
        assert_eq!(
            (
                profile.layout_direct_reuses,
                profile.layout_reprojections,
                profile.layout_runs
            ),
            (1, 0, 0)
        );

        Rc::make_mut(&mut base).children_mut()[0].write_input("transform-rotation", 20.0);
        let profile = update_profile::measure(|| {
            let next = cache.prepare(base.clone(), size, &input, |_| panic!("transform only"));
            assert_eq!(next.preparation(), FramePreparation::Reprojected);
            assert_eq!(next.reason(), FrameReason::Reprojection);
            assert_eq!(next.parts().1.as_ref(), &resolve(base.clone()).1);
            assert!(next.generation() > paint_generation);
        })
        .unwrap();
        assert_eq!(
            (
                profile.layout_direct_reuses,
                profile.layout_reprojections,
                profile.layout_runs
            ),
            (0, 1, 0)
        );
        assert_eq!(profile.layout_reuses, 1);

        Rc::make_mut(&mut base).children_mut()[0].write_input("width", Length(64.0));
        let profile = update_profile::measure(|| {
            let next = cache.prepare(base.clone(), size, &input, resolve);
            assert_eq!(next.preparation(), FramePreparation::LaidOut);
            assert_eq!(next.reason(), FrameReason::SceneGeometry);
            assert_eq!(next.parts().1.as_ref(), &resolve(base.clone()).1);
        })
        .unwrap();
        assert_eq!(
            (
                profile.layout_direct_reuses,
                profile.layout_reprojections,
                profile.layout_runs
            ),
            (0, 0, 1)
        );
    }

    #[test]
    fn frame_reasons_cover_external_and_reactive_invalidations() {
        let mut cache = FrameCache::default();
        let input = Interaction::default();
        let scene = Rc::new(Node::new("Window", None));
        let changed = ChangeSignal::default();
        let prepare = |cache: &mut FrameCache, width| {
            let viewport = Size::new(width, 90.);
            cache
                .prepare(scene.clone(), viewport, &input, |scene| {
                    changed.track();
                    let layout = layout_with_input(&scene, viewport, &mut Metrics, &input);
                    (scene, layout)
                })
                .reason()
        };
        assert_eq!(prepare(&mut cache, 120.), FrameReason::Initial);
        cache.invalidate_geometry();
        assert_eq!(prepare(&mut cache, 120.), FrameReason::HostGeometry);
        cache.update_typography(Some(Rc::new(())));
        assert_eq!(prepare(&mut cache, 120.), FrameReason::Typography);
        changed.notify();
        assert_eq!(prepare(&mut cache, 120.), FrameReason::Dependency);
        assert_eq!(prepare(&mut cache, 140.), FrameReason::Viewport);
        assert_eq!(prepare(&mut cache, 140.), FrameReason::Unchanged);
    }

    #[test]
    fn recycling_keeps_shared_snapshots_and_returns_an_exclusive_older_layout() {
        let mut child = Node::new("Rectangle", None);
        child.write_input("width", Length(16.0));
        child.write_input("height", Length(16.0));
        let mut window = Node::new("Window", None);
        window.push_child(child);
        let mut scene = Rc::new(window);
        let mut cache = FrameCache::default();
        let viewport = Size::new(128.0, 96.0);
        let input = Interaction::default();

        let (_, held) = cache
            .prepare_reusing(scene.clone(), viewport, &input, |scene, previous| {
                assert!(previous.is_none());
                let fresh = layout_with_input(&scene, viewport, &mut Metrics, &input);
                (scene, fresh)
            })
            .into_parts();
        let saved = held.as_ref().clone();

        for step in 1..=4 {
            let width = 16 + step;
            Rc::make_mut(&mut scene).children_mut()[0]
                .write_input("width", Length(f64::from(width)));
            let (_, current) = cache
                .prepare_reusing(scene.clone(), viewport, &input, |scene, previous| {
                    assert_eq!(
                        previous
                            .as_ref()
                            .map(|layout| layout.children[0].bounds.width),
                        (step >= 3).then_some((width - 2) as f32),
                    );
                    let fresh = layout_with_input(&scene, viewport, &mut Metrics, &input);
                    (scene, fresh)
                })
                .into_parts();
            assert_eq!(current.children[0].bounds.width, width as f32);
        }
        assert_eq!(*held, saved);
    }
}
