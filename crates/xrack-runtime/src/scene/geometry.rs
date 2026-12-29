use super::{camera2d::Camera2DMapping, custom_item::CustomItemInstances};
use crate::{
    Hit3D, Length, Point2D, Point3D, Property, RenderStats3D, ScenePreloadRequests, VecModel,
    Vector3D, ViewportGpuStats,
    scene3d::{
        BodyObservation, SceneModel, SceneQueryPanel, SceneTextureContact, SceneTextureSources,
        camera::{CameraViewportMapping, SceneViewQuery},
        effect::PreloadTextures,
    },
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::BTreeMap,
    fmt,
    rc::{Rc, Weak as RcWeak},
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

thread_local! {
    static NEXT_SCROLL_TARGET: Cell<u64> = const { Cell::new(0) };
    static MODEL_BOUNDS_TARGETS: RefCell<BTreeMap<ModelBoundsTarget, RcWeak<Geometry>>> =
        RefCell::new(BTreeMap::new());
    static BODY_TARGETS: RefCell<BTreeMap<BodyStateTarget, RcWeak<Geometry>>> =
        RefCell::new(BTreeMap::new());
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum GeometryMetric {
    LayoutX,
    LayoutY,
    LayoutWidth,
    LayoutHeight,
    WindowX,
    WindowY,
    WindowWidth,
    WindowHeight,
    AvailableWidth,
    AvailableHeight,
    BaselineOffset,
}

impl GeometryMetric {
    #[doc(hidden)]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "layout-x" => Self::LayoutX,
            "layout-y" => Self::LayoutY,
            "layout-width" => Self::LayoutWidth,
            "layout-height" => Self::LayoutHeight,
            "window-bounds-x" => Self::WindowX,
            "window-bounds-y" => Self::WindowY,
            "window-bounds-width" => Self::WindowWidth,
            "window-bounds-height" => Self::WindowHeight,
            "available-width" => Self::AvailableWidth,
            "available-height" => Self::AvailableHeight,
            "baseline-offset" => Self::BaselineOffset,
            _ => return None,
        })
    }
}

#[derive(Default)]
struct ScrollInteraction {
    active: Property<bool>,
    pressed: Property<bool>,
    hovered: Property<bool>,
}

#[derive(Default)]
struct SceneViewObservation {
    touch_scope: u64,
    query: Property<SceneViewQuery>,
    raster: Property<Option<[u32; 2]>>,
    texture_sources: Option<Property<Option<Rc<SceneTextureSources>>>>,
}

#[derive(Default)]
struct SpatialObservation {
    pose: Property<crate::scene3d::SpatialPose>,
    camera: OnceCell<Box<Property<Option<CameraViewportMapping>>>>,
    reference: Property<Option<(crate::RowKey, Arc<str>)>>,
    bounds: OnceCell<Box<ModelBoundsObservation>>,
    world_bounds: OnceCell<Box<Property<crate::Bounds3D>>>,
}

/// A scene snapshot can identify an observer without holding its UI-thread handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ModelBoundsTarget(u64);

impl ModelBoundsTarget {
    pub(crate) fn resolve(self) -> Option<GeometryHandle> {
        MODEL_BOUNDS_TARGETS
            .with(|targets| targets.borrow().get(&self)?.upgrade().map(GeometryHandle))
    }
}

struct ModelBoundsObservation {
    target: ModelBoundsTarget,
    bounds: Property<crate::Bounds3D>,
}

impl Drop for ModelBoundsObservation {
    fn drop(&mut self) {
        let _ = MODEL_BOUNDS_TARGETS.try_with(|targets| targets.borrow_mut().remove(&self.target));
    }
}

/// The ID can travel with a shared scene model while its observer stays on the UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BodyStateTarget(u64);

impl BodyStateTarget {
    pub(crate) fn resolve(self) -> Option<GeometryHandle> {
        BODY_TARGETS.with(|targets| targets.borrow().get(&self)?.upgrade().map(GeometryHandle))
    }
}

struct BodyStateObservation {
    target: BodyStateTarget,
    body: Property<Option<BodyObservation>>,
}

impl Drop for BodyStateObservation {
    fn drop(&mut self) {
        let _ = BODY_TARGETS.try_with(|targets| targets.borrow_mut().remove(&self.target));
    }
}

#[derive(Default)]
struct ScenePreloadObservation {
    requested: RefCell<PreloadRequest>,
    ready: Property<bool>,
    observed: Cell<bool>,
}

#[derive(Default)]
struct PreloadRequest {
    model: Option<Weak<SceneModel>>,
    meshes: Option<Weak<SceneModel>>,
    textures: Option<Weak<PreloadTextures>>,
}

#[derive(Default)]
struct CustomItemState {
    instances: CustomItemInstances,
    placement: Cell<crate::CustomItemPlacement>,
    mounted: Cell<bool>,
    paint: Property<i64>,
    layout: Property<i64>,
    queued: Cell<bool>,
}

/// A weak reference to a native control's update queue.
#[derive(Clone)]
pub struct CustomItemUpdater(RcWeak<Geometry>);

impl CustomItemUpdater {
    /// Schedule an update on the owning UI thread. Returns false after release.
    pub fn request(&self, update: crate::CustomItemUpdate) -> bool {
        let Some(handle) = self.0.upgrade() else {
            return false;
        };
        GeometryHandle(handle).request_custom_item_update(update)
    }
}

#[derive(Default)]
struct Geometry {
    values: [Property<Length>; 11],
    text: OnceCell<Box<crate::TextView>>,
    ready: Property<bool>,
    custom_item: OnceCell<Box<CustomItemState>>,
    scene_view: Option<Box<SceneViewObservation>>,
    scene_texture_size: OnceCell<Box<[Property<u32>; 2]>>,
    spatial_pose: OnceCell<Box<SpatialObservation>>,
    camera2d: OnceCell<Box<Property<Option<Camera2DMapping>>>>,
    body_state: OnceCell<Box<BodyStateObservation>>,
    scene_preload: OnceCell<ScenePreloadObservation>,
    render_stats: OnceCell<Box<Property<RenderStats3D>>>,
    scroll_target_id: OnceCell<u64>,
    scroll_thumb: [Property<f64>; 2],
    scroll_interaction: OnceCell<ScrollInteraction>,
}

/// Identity and independently tracked geometry of one mounted element.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct GeometryHandle(Rc<Geometry>);

/// A scene's non-owning link to its mounted element's geometry.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct GeometryTarget(RcWeak<Geometry>);

impl PartialEq for GeometryTarget {
    fn eq(&self, other: &Self) -> bool {
        RcWeak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for GeometryTarget {}

impl GeometryTarget {
    #[doc(hidden)]
    pub fn identity(&self) -> usize {
        self.0.as_ptr() as usize
    }

    pub fn resolve(&self) -> Option<GeometryHandle> {
        self.0.upgrade().map(GeometryHandle)
    }

    pub(crate) fn custom_item_updater(&self) -> CustomItemUpdater {
        CustomItemUpdater(self.0.clone())
    }
}

impl PartialEq for GeometryHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for GeometryHandle {}

impl fmt::Debug for GeometryHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeometryHandle").finish_non_exhaustive()
    }
}

#[doc(hidden)]
pub struct SceneTouchRequest {
    pub view: GeometryTarget,
    pub source: String,
    pub position: Point2D,
    pub id: i64,
    pub pressed: bool,
    pub kind: SceneTouchKind,
}

#[doc(hidden)]
#[derive(PartialEq, Eq)]
pub enum SceneTouchKind {
    Named,
    PanelHit,
    TextureHit(SceneTextureContact),
    Miss,
}

impl GeometryHandle {
    #[doc(hidden)]
    pub fn with_camera_2d(self) -> Self {
        self.0.camera2d.get_or_init(Box::default);
        self
    }

    #[doc(hidden)]
    pub fn publish_camera_2d(&self, mapping: Option<Camera2DMapping>) {
        if let Some(observation) = self.0.camera2d.get() {
            observation.set_if_changed(mapping);
        }
    }

    fn camera_2d(&self) -> Option<Camera2DMapping> {
        self.0.camera2d.get()?.get(Default::default)
    }

    #[doc(hidden)]
    pub fn camera_2d_center(&self) -> Point2D {
        self.camera_2d()
            .map_or_else(Point2D::default, Camera2DMapping::center)
    }

    #[doc(hidden)]
    pub fn camera_2d_map(&self, point: Point2D, to_world: bool, fallback: Point2D) -> Point2D {
        self.camera_2d()
            .and_then(|mapping| mapping.map(point, to_world))
            .unwrap_or(fallback)
    }
    pub(crate) fn target(&self) -> GeometryTarget {
        GeometryTarget(Rc::downgrade(&self.0))
    }

    pub fn request_scene_touch(&self, source: String, position: Point2D, id: i64, pressed: bool) {
        self.enqueue_scene_touch(source, position, id, pressed, SceneTouchKind::Named);
    }

    /// Send the hit to the view that produced it, retaining the exact surface.
    #[doc(hidden)]
    pub fn request_scene_hit_touch(&self, hit: Hit3D, id: i64, pressed: bool) {
        let item = self
            .0
            .scene_view
            .as_ref()
            .and_then(|view| hit.item_in_view(view.touch_scope));
        if let Some((item, source)) = item {
            let kind = item
                .texture
                .clone()
                .map_or(SceneTouchKind::PanelHit, SceneTouchKind::TextureHit);
            self.enqueue_scene_touch(source.to_owned(), item.position, id, pressed, kind);
        } else {
            self.enqueue_scene_touch(
                String::new(),
                Point2D::default(),
                id,
                false,
                SceneTouchKind::Miss,
            );
        }
    }

    fn enqueue_scene_touch(
        &self,
        source: String,
        position: Point2D,
        id: i64,
        pressed: bool,
        kind: SceneTouchKind,
    ) {
        crate::focus::FocusHandle::enqueue(crate::QueuedFocusRequest::SceneTouch(
            SceneTouchRequest {
                view: self.target(),
                source,
                position,
                id,
                pressed,
                kind,
            },
        ));
    }

    pub fn for_scene_view(observe_texture_sources: bool) -> Self {
        static NEXT_TOUCH_SCOPE: AtomicU64 = AtomicU64::new(1);
        Self(Rc::new(Geometry {
            scene_view: Some(Box::new(SceneViewObservation {
                touch_scope: NEXT_TOUCH_SCOPE.fetch_add(1, Ordering::Relaxed),
                texture_sources: observe_texture_sources.then(Property::default),
                ..Default::default()
            })),
            ..Geometry::default()
        }))
    }

    pub fn with_text_view(self, needs: crate::text_query::Requirements) -> Self {
        self.0
            .text
            .get_or_init(|| Box::new(crate::TextView::new(needs)));
        self
    }

    pub fn observed_text(&self) -> Option<&crate::TextView> {
        self.0.text.get().map(Box::as_ref)
    }

    pub fn text_view(&self) -> &crate::TextView {
        self.0
            .text
            .get_or_init(|| Box::new(crate::TextView::new(crate::text_query::Requirements::MAX)))
    }

    pub fn with_scene_texture_size(self) -> Self {
        self.0.scene_texture_size.get_or_init(Box::default);
        self
    }

    pub fn observes_scene_texture_size(&self) -> bool {
        self.0.scene_texture_size.get().is_some()
    }

    pub fn with_spatial_pose(self) -> Self {
        self.0.spatial_pose.get_or_init(Box::default);
        self
    }

    pub(crate) fn observes_spatial_pose(&self) -> bool {
        self.0.spatial_pose.get().is_some()
    }

    #[doc(hidden)]
    pub fn with_character_state(self) -> Self {
        self.with_physics_body_state()
    }

    #[doc(hidden)]
    pub fn with_physics_body_state(self) -> Self {
        self.0.body_state.get_or_init(|| {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let target = BodyStateTarget(NEXT.fetch_add(1, Ordering::Relaxed));
            BODY_TARGETS.with(|targets| {
                targets.borrow_mut().insert(target, Rc::downgrade(&self.0));
            });
            Box::new(BodyStateObservation {
                target,
                body: Property::default(),
            })
        });
        self
    }

    pub(crate) fn body_state_target(&self) -> Option<BodyStateTarget> {
        Some(self.0.body_state.get()?.target)
    }

    pub(crate) fn publish_body_state(&self, body: Option<BodyObservation>) {
        if let Some(character) = self.0.body_state.get() {
            character.body.set_if_changed(body);
        }
    }

    fn read_body_state<T: Default>(&self, read: impl FnOnce(&BodyObservation) -> T) -> T {
        self.0
            .body_state
            .get()
            .and_then(|state| state.body.get(Default::default))
            .as_ref()
            .map_or_else(T::default, read)
    }

    #[doc(hidden)]
    pub fn trigger_overlap_count(&self) -> i64 {
        self.read_body_state(BodyObservation::overlap_count)
    }

    #[doc(hidden)]
    pub fn trigger_overlap_handles(&self) -> VecModel<i64> {
        self.read_body_state(BodyObservation::overlap_handles)
            .into()
    }

    #[doc(hidden)]
    pub fn character_body_handle(&self) -> i64 {
        self.read_body_state(BodyObservation::handle)
    }

    #[doc(hidden)]
    pub fn character_collisions(&self) -> i64 {
        self.read_body_state(BodyObservation::collisions)
    }

    #[doc(hidden)]
    pub fn character_grounded(&self) -> bool {
        self.read_body_state(BodyObservation::grounded)
    }

    #[doc(hidden)]
    pub fn character_support_body(&self) -> i64 {
        self.read_body_state(BodyObservation::support)
    }

    #[doc(hidden)]
    pub fn character_carried_motion(&self) -> Vector3D {
        self.read_body_state(BodyObservation::carried_motion)
    }

    #[doc(hidden)]
    pub fn character_air_jumps_left(&self) -> i64 {
        self.read_body_state(BodyObservation::air_jumps_left)
    }

    #[doc(hidden)]
    pub fn character_air_jump_count(&self) -> i64 {
        self.read_body_state(BodyObservation::air_jump_count)
    }

    #[doc(hidden)]
    pub fn with_spatial_bounds(self, local: bool, world: bool) -> Self {
        let observation = self.0.spatial_pose.get_or_init(Box::default);
        if local {
            observation.bounds.get_or_init(|| {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                let target = ModelBoundsTarget(NEXT.fetch_add(1, Ordering::Relaxed));
                MODEL_BOUNDS_TARGETS.with(|targets| {
                    targets.borrow_mut().insert(target, Rc::downgrade(&self.0));
                });
                Box::new(ModelBoundsObservation {
                    target,
                    bounds: Property::default(),
                })
            });
        }
        if world {
            observation.world_bounds.get_or_init(Box::default);
        }
        self
    }

    pub(crate) fn model_bounds_target(&self) -> Option<ModelBoundsTarget> {
        Some(self.0.spatial_pose.get()?.bounds.get()?.target)
    }

    #[doc(hidden)]
    pub fn spatial_bounds(&self, world: bool) -> crate::Bounds3D {
        self.0
            .spatial_pose
            .get()
            .and_then(|spatial| {
                if world {
                    spatial.world_bounds.get().map(Box::as_ref)
                } else {
                    spatial.bounds.get().map(|observation| &observation.bounds)
                }
            })
            .map_or_else(Default::default, |bounds| bounds.get(Default::default))
    }

    #[doc(hidden)]
    pub fn publish_model_bounds(&self, value: crate::Bounds3D) {
        if let Some(bounds) = self
            .0
            .spatial_pose
            .get()
            .and_then(|spatial| spatial.bounds.get())
        {
            bounds.bounds.set_if_changed(value);
        }
    }

    pub(crate) fn publish_spatial_world_bounds(&self, scene: Option<&SceneModel>, row: u32) {
        if let Some(bounds) = self
            .0
            .spatial_pose
            .get()
            .and_then(|spatial| spatial.world_bounds.get())
        {
            bounds.set_if_changed(scene.map_or_else(Default::default, |scene| {
                scene.subtree_bounds_at(row, Some(-1))
            }));
        }
    }

    pub fn spatial_pose(&self) -> crate::scene3d::SpatialPose {
        self.0
            .spatial_pose
            .get()
            .map_or_else(Default::default, |spatial| {
                spatial.pose.get(Default::default)
            })
    }

    pub(crate) fn publish_spatial_pose(&self, snapshot: crate::scene3d::SpatialPose) {
        if let Some(spatial) = self.0.spatial_pose.get() {
            spatial.pose.set_if_changed(snapshot);
        }
    }

    pub(crate) fn publish_spatial_reference(&self, reference: Option<(crate::RowKey, Arc<str>)>) {
        if let Some(spatial) = self.0.spatial_pose.get() {
            spatial.reference.set_if_changed(reference);
        }
    }

    #[doc(hidden)]
    pub fn spatial_node_reference(&self) -> String {
        self.0
            .spatial_pose
            .get()
            .and_then(|spatial| spatial.reference.get(Default::default))
            .map_or_else(String::new, |(key, namespace)| {
                crate::scene3d::hierarchy::format_node_reference(key, &namespace)
            })
    }

    pub(crate) fn publish_spatial_camera(&self, snapshot: Option<CameraViewportMapping>) {
        if let Some(spatial) = self.0.spatial_pose.get() {
            spatial
                .camera
                .get_or_init(Box::default)
                .set_if_changed(snapshot);
        }
    }

    fn spatial_camera(&self) -> Option<CameraViewportMapping> {
        self.0
            .spatial_pose
            .get()?
            .camera
            .get_or_init(Box::default)
            .get(Default::default)
    }

    #[doc(hidden)]
    pub fn map_to_viewport(&self, world: crate::Point3D) -> Option<crate::Point3D> {
        self.spatial_camera()?.map_to_viewport(world)
    }

    #[doc(hidden)]
    pub fn map_from_viewport(&self, point: crate::Point3D) -> Option<crate::Point3D> {
        self.spatial_camera()?.map_from_viewport(point)
    }

    #[doc(hidden)]
    pub fn clear_spatial_pose(&self) {
        self.publish_spatial_pose(Default::default());
        self.publish_spatial_reference(None);
        self.publish_spatial_world_bounds(None, 0);
        if let Some(camera) = self
            .0
            .spatial_pose
            .get()
            .and_then(|spatial| spatial.camera.get())
        {
            camera.set_if_changed(None);
        }
    }

    pub fn with_render_stats(self) -> Self {
        self.0.render_stats.get_or_init(Box::default);
        self
    }

    pub fn render_stats(&self) -> RenderStats3D {
        self.0
            .render_stats
            .get()
            .map_or_else(Default::default, |stats| stats.get(Default::default))
    }

    pub fn needs_render_stats(&self, revision: i64) -> bool {
        self.0.render_stats.get().is_some_and(|stats| {
            let previous = stats.cached_value().unwrap_or_default();
            if revision > 0 {
                !previous.valid || previous.revision != revision
            } else {
                previous.valid
            }
        })
    }

    pub fn publish_render_stats(&self, sample: RenderStats3D) -> bool {
        let Some(stats) = self.0.render_stats.get() else {
            return false;
        };
        if stats.cached_value().unwrap_or_default() == sample {
            return false;
        }
        stats.set_if_changed(sample);
        true
    }

    pub fn publish_render_stats_gpu(
        &self,
        revision: i64,
        frame: u64,
        gpu: &ViewportGpuStats,
        truncated: bool,
    ) -> bool {
        let current = self
            .0
            .render_stats
            .get()
            .and_then(|stats| stats.cached_value());
        let Some(current) = current.filter(|sample| sample.matches(revision, frame)) else {
            return false;
        };
        self.publish_render_stats(current.completed(gpu, truncated))
    }

    pub fn scene_texture_size(&self, axis: usize) -> i64 {
        i64::from(
            self.0
                .scene_texture_size
                .get()
                .and_then(|size| size.get(axis))
                .map_or(0, |side| side.get(|| 0)),
        )
    }

    pub fn publish_scene_texture_size(&self, size: [u32; 2]) -> bool {
        let Some(properties) = self.0.scene_texture_size.get() else {
            return false;
        };
        let mut changed = false;
        for (property, side) in properties.iter().zip(size) {
            if property.cached_value().unwrap_or(0) != side {
                property.set_if_changed(side);
                changed = true;
            }
        }
        changed
    }

    pub fn preload_ready(&self) -> bool {
        let observation = self.0.scene_preload.get_or_init(Default::default);
        observation.observed.set(true);
        observation.ready.get(|| false)
    }

    pub fn publish_preload_request(&self, requests: ScenePreloadRequests<'_>) {
        let ScenePreloadRequests {
            model,
            meshes,
            textures,
        } = requests;
        let observation = if model.is_some() || meshes.is_some() || textures.is_some() {
            self.0.scene_preload.get_or_init(Default::default)
        } else if let Some(observation) = self.0.scene_preload.get() {
            observation
        } else {
            return;
        };
        let mut requested = observation.requested.borrow_mut();
        let same_model = requested.model.as_ref().map(Weak::as_ptr) == model.map(Arc::as_ptr);
        let meshes = meshes.map(|meshes| &meshes.model);
        let same_meshes = requested.meshes.as_ref().map(Weak::as_ptr) == meshes.map(Arc::as_ptr);
        let same_textures = match (&requested.textures, textures) {
            (Some(old), Some(new)) => {
                old.as_ptr() == Arc::as_ptr(new) || old.upgrade().is_some_and(|old| old == *new)
            }
            (None, None) => true,
            _ => false,
        };
        if !same_model || !same_meshes || !same_textures {
            *requested = PreloadRequest {
                model: model.map(Arc::downgrade),
                meshes: meshes.map(Arc::downgrade),
                textures: textures.map(Arc::downgrade),
            };
            observation.ready.set_if_changed(false);
        }
    }

    pub fn publish_preload_ready(&self, requests: ScenePreloadRequests<'_>, ready: bool) -> bool {
        self.publish_preload_request(requests);
        let Some(observation) = self.0.scene_preload.get() else {
            return false;
        };
        // Equivalent descriptors can be rebuilt by different views. Observe the
        // shared request held by the renderer across geometry publications.
        observation.requested.borrow_mut().textures = requests.textures.map(Arc::downgrade);
        if observation.ready.cached_value().unwrap_or(false) == ready {
            return false;
        }
        observation.ready.set_if_changed(ready);
        observation.observed.get()
    }

    pub fn publish_scene_view(
        &self,
        node: &crate::Node,
        viewport: [f64; 2],
        texture_sources: impl FnOnce() -> Option<Rc<SceneTextureSources>>,
        spatial_panels: impl FnOnce() -> Vec<SceneQueryPanel>,
    ) {
        if let Some(view) = &self.0.scene_view {
            let query = SceneViewQuery::for_view(node, viewport);
            if let Some(sources) = &view.texture_sources {
                sources.set_if_changed(texture_sources());
                view.query
                    .set_if_changed(query.with_panels(spatial_panels()));
            } else {
                view.query.set_if_changed(query);
            }
        }
    }

    pub fn scene_view(&self) -> SceneViewQuery {
        self.0
            .scene_view
            .as_ref()
            .map_or_else(Default::default, |view| {
                view.query
                    .get(Default::default)
                    .with_raster(view.raster.get(|| None))
            })
    }

    pub fn publish_scene_raster(&self, size: [u32; 2]) {
        if let Some(view) = &self.0.scene_view {
            view.raster.set_if_changed(Some(size));
        }
    }

    pub fn scene_item_hit(&self, point: Point2D) -> Hit3D {
        self.query_item(|view, sources, scope| view.hit_item(point, sources, scope))
    }

    pub fn scene_item_ray_hit(&self, origin: Point3D, direction: Vector3D, max: f64) -> Hit3D {
        self.query_item(|view, sources, scope| {
            view.ray_hit_item(origin, direction, max, sources, scope)
        })
    }

    pub fn scene_hit(&self, point: Point2D) -> Hit3D {
        self.query_scene_hit(|view, sources, scope| view.hit_scene(point, sources, scope))
    }

    pub fn scene_ray_hit(&self, origin: Point3D, direction: Vector3D, max: f64) -> Hit3D {
        self.query_scene_hit(|view, sources, scope| {
            view.ray_hit_scene(origin, direction, max, sources, scope)
        })
    }

    pub fn scene_hit_all(&self, point: Point2D) -> VecModel<Hit3D> {
        self.query_scene_hit(|view, sources, scope| view.hit_scene_all(point, sources, scope))
    }

    pub fn scene_ray_hit_all(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
    ) -> VecModel<Hit3D> {
        self.query_scene_hit(|view, sources, scope| {
            view.ray_hit_scene_all(origin, direction, max, sources, scope)
        })
    }

    fn query_item(
        &self,
        query: impl FnOnce(SceneViewQuery, Option<&SceneTextureSources>, u64) -> Hit3D,
    ) -> Hit3D {
        self.query_scene_hit(|view, sources, scope| {
            if sources.is_none() && !view.has_controller_panels() {
                Hit3D::default()
            } else {
                query(view, sources, scope)
            }
        })
    }

    fn query_scene_hit<T: Default>(
        &self,
        query: impl FnOnce(SceneViewQuery, Option<&SceneTextureSources>, u64) -> T,
    ) -> T {
        let Some(observation) = self.0.scene_view.as_ref() else {
            return T::default();
        };
        let sources = observation
            .texture_sources
            .as_ref()
            .and_then(|sources| sources.get(|| None));
        query(
            self.scene_view(),
            sources.as_deref(),
            observation.touch_scope,
        )
    }

    pub fn identity(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
    // A queued request can outlive the target's scene node. A fresh handle
    // never inherits an old request even when its allocation reuses an address.
    #[expect(
        clippy::expect_used,
        reason = "scroll target IDs must stay unique even if the counter reaches its limit"
    )]
    pub fn scroll_target_id(&self) -> u64 {
        *self.0.scroll_target_id.get_or_init(|| {
            NEXT_SCROLL_TARGET.with(|next| {
                let id = next.get();
                next.set(id.checked_add(1).expect("scroll target ID exhausted"));
                id
            })
        })
    }

    pub fn matches_scroll_target(&self, id: u64) -> bool {
        self.0.scroll_target_id.get() == Some(&id)
    }

    pub fn read(&self, metric: GeometryMetric) -> Length {
        self.0.values[metric as usize].get(Length::default)
    }

    pub fn ready(&self) -> bool {
        self.0.ready.get(|| false)
    }

    pub fn publish(&self, layout: [f32; 4], window: [f32; 4], ready: bool) {
        self.publish_with_content(layout, window, [0.0; 2], ready);
    }

    pub fn publish_with_content(
        &self,
        layout: [impl Into<f64>; 4],
        window: [f32; 4],
        available: [f32; 2],
        ready: bool,
    ) {
        let values = layout
            .map(Into::into)
            .into_iter()
            .chain(window.map(f64::from))
            .chain(available.map(f64::from));
        for (property, value) in self.0.values.iter().zip(values) {
            let value = if value.is_finite() { value } else { 0.0 };
            property.set_if_changed(Length(value));
        }
        if !ready {
            self.publish_camera_2d(None);
        }
        self.0.ready.set_if_changed(ready);
    }

    pub(crate) fn request_custom_item_update(&self, update: crate::CustomItemUpdate) -> bool {
        let Some(state) = self.0.custom_item.get().filter(|state| state.mounted.get()) else {
            return false;
        };
        let property = match update {
            crate::CustomItemUpdate::Layout => &state.layout,
            crate::CustomItemUpdate::Paint => &state.paint,
        };
        property.set(property.cached_value().unwrap_or(0).wrapping_add(1));
        if !state.queued.replace(true) && crate::invoke_from_event_loop(|| {}).is_err() {
            state.queued.set(false);
        }
        true
    }

    fn custom_item_state(&self) -> &CustomItemState {
        self.0.custom_item.get_or_init(Default::default)
    }

    pub(super) fn custom_item_instances(&self) -> &CustomItemInstances {
        &self.custom_item_state().instances
    }

    pub(crate) fn custom_item_revisions(&self) -> [i64; 2] {
        let state = self.custom_item_state();
        state.queued.set(false);
        [state.paint.get(|| 0), state.layout.get(|| 0)]
    }

    #[doc(hidden)]
    pub fn publish_custom_item_placement(&self, placement: crate::CustomItemPlacement) {
        let state = self.custom_item_state();
        state.placement.set(placement);
        state.mounted.set(true);
    }

    #[doc(hidden)]
    pub fn release_custom_item(&self) {
        if let Some(state) = self.0.custom_item.get() {
            state.mounted.set(false);
            state.placement.set(Default::default());
            state.instances.polished.take();
            state.instances.paint.release();
        }
    }

    pub(crate) fn custom_item_placement(&self) -> crate::CustomItemPlacement {
        self.0
            .custom_item
            .get()
            .map_or_else(Default::default, |state| state.placement.get())
    }

    pub fn publish_baseline(&self, offset: f32) {
        self.0.values[GeometryMetric::BaselineOffset as usize]
            .set_if_changed(Length(f64::from(offset)));
    }

    pub fn publish_scroll_thumb(&self, position: f64, size: f64) {
        self.0.scroll_thumb[0].set_if_changed(position);
        self.0.scroll_thumb[1].set_if_changed(size);
    }

    pub fn scroll_visual_position(&self) -> f64 {
        self.0.scroll_thumb[0].get(|| 0.0)
    }

    pub fn scroll_visual_size(&self) -> f64 {
        self.0.scroll_thumb[1].get(|| 0.0)
    }

    pub fn observes_scroll_interaction(&self) -> bool {
        self.0.scroll_interaction.get().is_some()
    }

    pub fn publish_scroll_interaction(&self, active: bool, pressed: bool, hovered: bool) {
        if let Some(state) = self.0.scroll_interaction.get() {
            state.active.set_if_changed(active);
            state.pressed.set_if_changed(pressed);
            state.hovered.set_if_changed(hovered);
        }
    }

    pub fn scroll_active(&self) -> bool {
        self.0
            .scroll_interaction
            .get_or_init(Default::default)
            .active
            .get(|| false)
    }

    pub fn scroll_pressed(&self) -> bool {
        self.0
            .scroll_interaction
            .get_or_init(Default::default)
            .pressed
            .get(|| false)
    }

    pub fn scroll_hovered(&self) -> bool {
        self.0
            .scroll_interaction
            .get_or_init(Default::default)
            .hovered
            .get(|| false)
    }

    pub fn clear(&self) {
        if let Some(text) = self.observed_text() {
            text.clear();
        }
        if let Some(view) = &self.0.scene_view {
            view.query.set_if_changed(Default::default());
            if let Some(sources) = &view.texture_sources {
                sources.set_if_changed(None);
            }
        }
        self.publish_preload_request(ScenePreloadRequests::default());
        self.publish_baseline(0.0);
        self.publish_scene_texture_size([0; 2]);
        if let Some(view) = &self.0.scene_view {
            view.raster.set_if_changed(None);
        }
        self.publish_render_stats(RenderStats3D::default());
        self.publish_scroll_interaction(false, false, false);
        self.publish_scroll_thumb(0.0, 0.0);
        self.publish([0.0; 4], [0.0; 4], false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_stats_readback_is_scoped_to_the_committed_revision_and_frame() {
        let handle = GeometryHandle::default().with_render_stats();
        assert!(handle.needs_render_stats(1));
        assert!(!handle.render_stats().valid);
        assert!(
            handle.publish_render_stats(RenderStats3D::from_data(crate::RenderStats3DData {
                revision: 1,
                frame: 2,
                valid: true,
                ..Default::default()
            },))
        );
        let gpu = ViewportGpuStats {
            path: Vec::new(),
            id: None,
            gpu_nanos: 123,
            passes: Vec::new(),
        };
        assert!(!handle.publish_render_stats_gpu(1, 1, &gpu, false));
        assert!(!handle.publish_render_stats_gpu(2, 2, &gpu, false));
        assert!(handle.publish_render_stats_gpu(1, 2, &gpu, false));
        assert_eq!(handle.render_stats().gpu_nanos, 123);
        assert!(!handle.needs_render_stats(1));
        assert!(handle.needs_render_stats(2));
        handle.clear();
        assert!(!handle.render_stats().valid);
        assert!(!handle.publish_render_stats_gpu(1, 2, &gpu, false));
    }

    #[test]
    fn each_geometry_field_invalidates_only_its_readers() {
        let geometry = GeometryHandle::default();
        geometry.publish([1.0, 2.0, 100.0, 40.0], [1.0, 2.0, 100.0, 40.0], true);
        let local = Property::default();
        let window = Property::default();
        let read_local = || local.get(|| geometry.read(GeometryMetric::LayoutWidth));
        let read_window = || window.get(|| geometry.read(GeometryMetric::WindowWidth));
        assert_eq!(
            (read_local(), read_window()),
            (Length(100.0), Length(100.0))
        );
        geometry.publish([1.0, 2.0, 100.0, 40.0], [5.0, 6.0, 40.0, 100.0], true);
        assert!(!local.is_dirty());
        assert!(window.is_dirty());
        assert_eq!(read_window(), Length(40.0));
        geometry.clear();
        assert!(!geometry.ready());
        assert_eq!(read_local(), Length(0.0));
    }
}
