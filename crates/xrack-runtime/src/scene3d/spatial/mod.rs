//! Project declarative spatial items into the shared scene model.

mod model_bounds;
mod panel;
mod particles;
mod physics;
pub use panel::SpatialPanelPlane;
pub(super) use particles::SpatialParticleSystem;
pub use physics::SpatialPhysicsFrame;
pub(in crate::scene3d) fn scoped_id(owner: MountedItemId, name: &str) -> String {
    format!("{}\0{name}", owner.raw())
}

pub(crate) use physics::{PhysicsDeclarations, SpatialPhysicsPlan};

use std::{cell::RefCell, collections::BTreeMap, iter, rc::Rc, sync::Arc};

use crate::{
    Color, Component, GeometryHandle, GeometryTarget, ItemKind, MountedItem, MountedItemId, Node,
    Point3D, Quaternion3D, RecordList, RoutedEvent, Value, Vector3D, WeakComponent,
};

use super::{
    EnvironmentProbe, MeshAnimationBlend, MeshAsset, MeshPlayback, ReflectionProbe,
    ReflectionSource, SceneCameraSettings, SceneModel, TextureAsset3D, Transform3D,
    camera::{CameraMatrixCache, SpatialCameraLens},
    fog::{FogVolume3D, FogVolumeDefinition},
    hierarchy::{
        MAX_NODES, SceneAttachmentCache, SceneCollisionShape, SceneGeometryInput,
        SceneInspectionCollider, SceneInspectionDetails, SceneInspectionSource, SceneNode,
        SceneNodeDefinition, project_spatial_nodes, record_instance_data,
    },
    lighting::{SceneLightDefinition, ShadowProjectionSettings, SpatialLight},
    lightmap::{BakedLightmap, LightmapResolution},
};

/// An authored child of a viewport or spatial node, with its original scene path.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SpatialChild<'a> {
    pub node: &'a Node,
    slot: usize,
    repeat_row: Option<usize>,
}

impl SpatialChild<'_> {
    pub fn slots(self) -> impl Iterator<Item = usize> {
        iter::once(self.slot).chain(self.repeat_row)
    }

    pub fn name(self, parent: &str) -> String {
        let Some(row) = self.repeat_row else {
            return self.node.spatial_child_name(parent, self.slot);
        };
        // The declaration slot disambiguates separate loops over the same model.
        // The row key keeps retained rows named consistently when a model is edited.
        let key = self.node.routing_row_key().map_or_else(
            || row.to_string(),
            |key| format!("{:x}:{:x}:{:x}", key.model, key.row, key.scope),
        );
        let local = format!("@{}[{key}]", self.slot);
        if parent.is_empty() {
            local
        } else {
            format!("{parent}/{local}")
        }
    }
}

fn spatial_children(children: &[Node]) -> impl Iterator<Item = SpatialChild<'_>> {
    children.iter().enumerate().flat_map(|(slot, child)| {
        let (nodes, repeated) = if child.is_repeat_group() && child.is_visible() {
            (child.children.as_slice(), true)
        } else {
            (std::slice::from_ref(child), false)
        };
        nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind.is_spatial())
            .map(move |(row, node)| SpatialChild {
                node,
                slot,
                repeat_row: repeated.then_some(row),
            })
    })
}

/// The inputs needed to project a visual frame after spatial properties are sampled.
#[derive(Debug)]
pub(crate) struct SpatialFrameProjection {
    model: Option<Arc<SceneModel>>,
    particles: super::ParticleInputs,
    meshes: BTreeMap<String, MeshAsset>,
    environments: BTreeMap<String, Arc<EnvironmentProbe>>,
    textures: BTreeMap<String, TextureAsset3D>,
    follow_authored_model: bool,
}

impl PartialEq for SpatialFrameProjection {
    fn eq(&self, other: &Self) -> bool {
        self.model == other.model
            && self.particles == other.particles
            && self.meshes == other.meshes
            && self.environments == other.environments
            && self.follow_authored_model == other.follow_authored_model
            && self.textures.len() == other.textures.len()
            && self.textures.iter().zip(&other.textures).all(
                |((name, asset), (other_name, other_asset))| {
                    name == other_name
                        && match (asset, other_asset) {
                            (TextureAsset3D::Image(first), TextureAsset3D::Image(second)) => {
                                Arc::ptr_eq(first, second)
                            }
                            (TextureAsset3D::Cubemap(first), TextureAsset3D::Cubemap(second)) => {
                                Arc::ptr_eq(first, second)
                            }
                            _ => false,
                        }
                },
            )
    }
}

fn capture_projection_asset<T: Clone>(
    assets: &RefCell<BTreeMap<String, T>>,
    read: &impl Fn(&str) -> Option<T>,
    key: &str,
) -> Option<T> {
    if let Some(asset) = assets.borrow().get(key).cloned() {
        return Some(asset);
    }
    let asset = read(key)?;
    assets.borrow_mut().insert(key.to_owned(), asset.clone());
    Some(asset)
}

fn has_spatial_animation(view: &Node) -> bool {
    matches!(view.properties.get("model"), Some(crate::PropertyRef::SceneObjects(model)) if model.has_mounted_motion())
        || matches!(view.properties.get("scene-model"), Some(crate::PropertyRef::SceneObjects(model)) if model.has_mounted_motion() || model.has_unplaced_motion())
        || view
            .spatial_children()
            .any(|SpatialChild { node: child, .. }| {
                !child.common.animations().is_empty()
                    || !child.common.state_timings().is_empty()
                    || has_spatial_animation(child)
            })
}

/// Prepare a Model3D list using the shared scene record readers.
#[doc(hidden)]
pub fn prepare_spatial_model_list(
    id: crate::PropertyId,
    records: &RecordList,
) -> Option<crate::PropertyValue> {
    use super::{
        ImportedCameraOverride, ImportedLightOverride, MeshAnimationLayer,
        MeshAnimationNodeOverride, SceneMeshInputs, SceneSkinJoint, prepare_animation_layers,
        prepare_animation_node_overrides, prepare_imported_node_overrides,
        prepare_scene_skin_joints,
    };
    let inputs = SceneMeshInputs::default();
    let model = records.model();
    use crate::PropertyId as P;
    Some(match id {
        P::ANIMATION_LAYERS => crate::PropertyValue::SpatialAnimationLayers(
            prepare_animation_layers(&inputs, model, MeshAnimationLayer::from_record),
        ),
        P::ANIMATION_NODE_OVERRIDES => {
            crate::PropertyValue::SpatialAnimationOverrides(prepare_animation_node_overrides(
                &inputs,
                model,
                MeshAnimationNodeOverride::from_record,
            ))
        }
        P::SKIN_JOINTS => crate::PropertyValue::SpatialSkinJoints(prepare_scene_skin_joints(
            &inputs,
            model,
            SceneSkinJoint::from_record,
        )),
        P::IMPORTED_CAMERA_OVERRIDES => crate::PropertyValue::SpatialImportedCameras(
            prepare_imported_node_overrides(&inputs, model, ImportedCameraOverride::from_record)
                .into(),
        ),
        P::IMPORTED_LIGHT_OVERRIDES => crate::PropertyValue::SpatialImportedLights(
            prepare_imported_node_overrides(&inputs, model, ImportedLightOverride::from_record)
                .into(),
        ),
        _ => return None,
    })
}

thread_local! {
    // SceneModel can be shared with background jobs. The controls and their
    // input route stay on the thread that owns the loaded component.
    static SPATIAL_PANELS: RefCell<BTreeMap<MountedItemId, MountedItem>> = const { RefCell::new(BTreeMap::new()) };
}

type PanelRoute = dyn Fn(&RoutedEvent<'_>, &[usize], &Node) -> bool;

pub(crate) struct SpatialPanelSource {
    panel: Node,
    route: Rc<PanelRoute>,
}

pub(crate) fn unregister_spatial_panel(item: MountedItemId) {
    let _ = SPATIAL_PANELS.try_with(|panels| panels.borrow_mut().remove(&item));
}

fn spatial_panel(item: MountedItemId) -> Option<MountedItem> {
    SPATIAL_PANELS.with(|panels| panels.borrow().get(&item).cloned())
}

fn publish_spatial_panels<T: Component + 'static>(
    parent: &Node,
    path: &mut Vec<usize>,
    component: &WeakComponent<T>,
) {
    for child in parent.spatial_children() {
        let node = child.node;
        if node.text("__xr-spatial-name").is_none() {
            continue;
        }
        let depth = path.len();
        path.extend(child.slots());
        if node.kind != ItemKind::Item2D {
            publish_spatial_panels(node, path, component);
        } else if node.mounted_spatial_reference().is_none()
            && let Some(item) = node.mounted_item()
            && let Some(owner) = item.owner()
        {
            let prefix = path.clone();
            let component = component.clone();
            let id = item.id();
            let route: Rc<PanelRoute> = Rc::new(move |event, tail, panel| {
                let Some(mut component) = component.upgrade() else {
                    return false;
                };
                let mut source = component.render_shared().as_ref().clone();
                let Some(original) = prefix
                    .iter()
                    .try_fold(&mut source, |node, &slot| node.child_at_mut(slot))
                else {
                    return false;
                };
                if original.mounted_item().map(MountedItem::id) != Some(id)
                    || !original.is_visible()
                    || !original.enables_children()
                {
                    return false;
                }
                // Keep the controls materialized by the destination layout.
                // The source component still validates its own event path.
                *original = panel.clone();
                let path: Vec<_> = prefix.iter().chain(tail).copied().collect();
                event.deliver_input(&mut component, &source, &path)
            });
            let value = SpatialPanelSource {
                panel: node.clone(),
                route,
            };
            if let Some(panel) = owner.spatial_panel.get() {
                panel.replace(value);
            } else {
                let _ = owner.spatial_panel.set(Box::new(RefCell::new(value)));
                SPATIAL_PANELS.with(|panels| panels.borrow_mut().insert(id, item.clone()));
            }
        }
        path.truncate(depth);
    }
}

/// A node's origin, rotation and full affine basis from the prepared scene.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialPose {
    ready: bool,
    position: Point3D,
    orientation: Quaternion3D,
    basis: [Vector3D; 3],
}

impl Default for SpatialPose {
    fn default() -> Self {
        Self {
            ready: false,
            position: Point3D::default(),
            orientation: Quaternion3D::IDENTITY,
            basis: [
                Vector3D::new(1.0, 0.0, 0.0),
                Vector3D::new(0.0, 1.0, 0.0),
                Vector3D::new(0.0, 0.0, 1.0),
            ],
        }
    }
}

impl SpatialPose {
    pub(super) fn new(
        position: nalgebra::Vector3<f64>,
        orientation: Quaternion3D,
        basis: nalgebra::Matrix3<f64>,
    ) -> Self {
        Self {
            ready: true,
            position: Point3D::new(position.x, position.y, position.z),
            orientation,
            basis: std::array::from_fn(|axis| {
                let vector = basis.column(axis);
                Vector3D::new(vector.x, vector.y, vector.z)
            }),
        }
    }

    pub fn world_pose_ready(self) -> bool {
        self.ready
    }
    pub fn world_position(self) -> Point3D {
        self.position
    }
    pub fn world_orientation(self) -> Quaternion3D {
        self.orientation
    }
    pub fn world_scale(self) -> Vector3D {
        let [x, y, z] = self
            .basis
            .map(|axis| (axis.x * axis.x + axis.y * axis.y + axis.z * axis.z).sqrt());
        Vector3D::new(x, y, z)
    }
    pub fn world_basis_x(self) -> Vector3D {
        self.basis[0]
    }
    pub fn world_basis_y(self) -> Vector3D {
        self.basis[1]
    }
    pub fn world_basis_z(self) -> Vector3D {
        self.basis[2]
    }
    pub fn forward(self) -> Vector3D {
        self.orientation.rotate(Vector3D::new(0.0, 0.0, -1.0))
    }
    pub fn right(self) -> Vector3D {
        self.orientation.rotate(Vector3D::new(1.0, 0.0, 0.0))
    }
    pub fn up(self) -> Vector3D {
        self.orientation.rotate(Vector3D::new(0.0, 1.0, 0.0))
    }

    pub fn world_transform(self) -> Transform3D {
        let [x, y, z] = self.basis;
        Transform3D::from_basis(self.position, x, y, z)
    }

    pub fn map_position_to_world(self, point: Point3D) -> Option<Point3D> {
        if !self.ready {
            return None;
        }
        let point = self.world_transform().map_point(point);
        [point.x, point.y, point.z]
            .into_iter()
            .all(f64::is_finite)
            .then_some(point)
    }

    pub fn map_position_from_world(self, point: Point3D) -> Option<Point3D> {
        self.ready
            .then(|| self.world_transform().unmap_point(point))
            .flatten()
    }

    pub fn map_vector_to_world(self, vector: Vector3D) -> Option<Vector3D> {
        if !self.ready {
            return None;
        }
        let vector = self.world_transform().map_vector(vector);
        [vector.x, vector.y, vector.z]
            .into_iter()
            .all(f64::is_finite)
            .then_some(vector)
    }

    pub fn map_vector_from_world(self, vector: Vector3D) -> Option<Vector3D> {
        self.ready
            .then(|| self.world_transform().unmap_vector(vector))
            .flatten()
    }

    pub fn map_direction_to_world(self, vector: Vector3D) -> Option<Vector3D> {
        self.map_direction(self.orientation, vector)
    }

    pub fn map_direction_from_world(self, vector: Vector3D) -> Option<Vector3D> {
        self.map_direction(self.orientation.inverse(), vector)
    }

    fn map_direction(self, rotation: Quaternion3D, vector: Vector3D) -> Option<Vector3D> {
        if !self.ready {
            return None;
        }
        let direction = rotation.rotate(vector);
        [direction.x, direction.y, direction.z]
            .into_iter()
            .all(f64::is_finite)
            .then_some(direction)
    }

    pub fn map(self, method: &str, inputs: &[Value]) -> Option<Value> {
        let (value, fallback) = match inputs {
            [value] => (value, value),
            [value, fallback] => (value, fallback),
            _ => return None,
        };
        let result = match (method, value, fallback) {
            ("map-position-to-world", Value::Point3D(value), Value::Point3D(_)) => {
                self.map_position_to_world(*value).map(Value::from)
            }
            ("map-position-from-world", Value::Point3D(value), Value::Point3D(_)) => {
                self.map_position_from_world(*value).map(Value::from)
            }
            ("map-vector-to-world", Value::Vector3D(value), Value::Vector3D(_)) => {
                self.map_vector_to_world(*value).map(Value::from)
            }
            ("map-vector-from-world", Value::Vector3D(value), Value::Vector3D(_)) => {
                self.map_vector_from_world(*value).map(Value::from)
            }
            ("map-direction-to-world", Value::Vector3D(value), Value::Vector3D(_)) => {
                self.map_direction_to_world(*value).map(Value::from)
            }
            ("map-direction-from-world", Value::Vector3D(value), Value::Vector3D(_)) => {
                self.map_direction_from_world(*value).map(Value::from)
            }
            _ => return None,
        };
        Some(result.unwrap_or_else(|| fallback.clone()))
    }

    pub fn read(self, name: &str) -> Option<Value> {
        Some(match name {
            "world-pose-ready" => self.world_pose_ready().into(),
            "world-position" => self.world_position().into(),
            "world-orientation" => self.world_orientation().into(),
            "world-transform" => self.world_transform().into(),
            "world-scale" => self.world_scale().into(),
            "world-basis-x" => self.world_basis_x().into(),
            "world-basis-y" => self.world_basis_y().into(),
            "world-basis-z" => self.world_basis_z().into(),
            "forward" => self.forward().into(),
            "right" => self.right().into(),
            "up" => self.up().into(),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpatialPoseTarget {
    name: String,
    row: u32,
    camera: bool,
    target: GeometryTarget,
}

impl Node {
    #[doc(hidden)]
    pub fn publish_spatial_poses(
        &self,
        viewport: [f64; 2],
        mut visit: impl FnMut(&GeometryTarget, &GeometryHandle),
    ) {
        let Some(targets) = &self.metadata.spatial.spatial_pose_targets else {
            return;
        };
        let model = match self.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(scene)) => Some(scene),
            _ => None,
        };
        for target in targets.iter() {
            if let Some(handle) = target.target.resolve() {
                let pose =
                    model.and_then(|scene| scene.spatial_pose_at_row(target.row, &target.name));
                handle.publish_spatial_pose(pose.unwrap_or_default());
                handle.publish_spatial_world_bounds(pose.and(model).map(Arc::as_ref), target.row);
                handle.publish_spatial_reference(
                    pose.and(model)
                        .and_then(|scene| scene.node_key(target.row))
                        .map(|(key, namespace)| (key, namespace.clone())),
                );
                if target.camera {
                    let camera = model
                        .and_then(|scene| {
                            scene.spatial_camera_at_row(target.row, &target.name, viewport)
                        })
                        .and_then(|camera| {
                            super::camera::CameraViewportMapping::new(camera, viewport)
                        });
                    handle.publish_spatial_camera(camera);
                }
                visit(&target.target, &handle);
            }
        }
    }
    /// Expand reusable environment values after evaluating local bindings.
    #[doc(hidden)]
    pub fn apply_scene_environment_settings(
        &mut self,
        environment: impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
        texture: impl Fn(&str) -> Option<TextureAsset3D>,
    ) {
        let Some(Value::Record(record)) = self
            .properties
            .get("environment-settings")
            .and_then(crate::PropertyRef::to_value)
        else {
            return;
        };
        for &(name, _) in xrack_syntax::builtins::SCENE_ENVIRONMENT_FIELDS {
            if self.properties.contains_key(name) {
                continue;
            }
            let Some(value) = record.field(name) else {
                continue;
            };
            let value = match (name, value) {
                ("environment" | "skybox-source", Value::String(key)) => {
                    crate::PropertyValue::SceneEnvironment(environment(key))
                }
                ("skybox-texture", Value::String(key)) => crate::PropertyValue::SceneCubemap(
                    texture(key).and_then(TextureAsset3D::into_cubemap),
                ),
                _ => value.property_ref().to_input(),
            };
            self.write_input(name, value);
        }
    }

    /// Collect a root SceneView3D as a reusable, uncommitted scene.
    #[doc(hidden)]
    pub fn export_spatial_scene(&self) -> Option<Arc<SceneModel>> {
        if self.kind != ItemKind::SceneView3D {
            return None;
        }
        if let Some(plan) = &self.metadata.spatial.spatial_physics {
            return Some(plan.source.clone());
        }
        if let Some(source) = &self.metadata.spatial.mounted_physics_source {
            return Some(source.clone());
        }
        match self.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(model)) => Some(model.clone()),
            _ => Some(Arc::default()),
        }
    }

    /// Export the model and publish the authored controls with the component
    /// that owns their generated or interpreted input paths.
    #[doc(hidden)]
    pub fn export_live_spatial_scene<T: Component + 'static>(
        &self,
        component: WeakComponent<T>,
    ) -> Option<Arc<SceneModel>> {
        if self.boolean("__xr-spatial-ui", false) {
            publish_spatial_panels(self, &mut Vec::new(), &component);
        }
        self.export_spatial_scene()
    }

    /// Materialize the loaded controls into a freshly rendered viewport.
    /// Physics may reproject its model later using the same panel references.
    #[doc(hidden)]
    pub fn append_mounted_spatial_panels(&mut self) {
        let Some(crate::PropertyRef::SceneObjects(model)) = self.properties.get("model") else {
            return;
        };
        let mut panels = Vec::new();
        for &(row, item) in model.mounted_spatial_panels() {
            let Some(owner) = spatial_panel(item).and_then(|item| item.owner()) else {
                continue;
            };
            let Some(source) = owner.spatial_panel.get() else {
                continue;
            };
            let reference = model.node_reference(i64::from(row));
            if reference.is_empty() {
                continue;
            }
            let mut panel = source.borrow().panel.clone();
            if let Some(name) = panel
                .properties
                .get("__xr-spatial-name")
                .map(crate::PropertyRef::to_input)
            {
                panel.write_input("__xr-spatial-source-name", name);
            }
            panel.write_input("__xr-spatial-name", reference);
            panel.write_input("__xr-mounted-spatial-panel", true);
            panels.push(panel);
        }
        if !panels.is_empty() {
            self.extend_children(panels);
            self.write_input("__xr-spatial-ui", true);
        }
    }

    pub(crate) fn deliver_mounted_spatial_input(
        &self,
        event: &RoutedEvent<'_>,
        path: &[usize],
    ) -> Option<bool> {
        self.mounted_spatial_reference()?;
        let route = self
            .mounted_item()
            .and_then(MountedItem::owner)
            .and_then(|owner| Some(owner.spatial_panel.get()?.borrow().route.clone()));
        let mut panel = self.clone();
        panel.remove_input("__xr-mounted-spatial-panel");
        Some(route.is_some_and(|route| route(event, path, &panel)))
    }

    #[doc(hidden)]
    pub fn mounted_spatial_reference(&self) -> Option<&str> {
        self.boolean("__xr-mounted-spatial-panel", false)
            .then(|| self.text("__xr-spatial-name"))?
    }

    /// The path used for a spatial child in its viewport's prepared model.
    #[doc(hidden)]
    pub fn spatial_child_name(&self, parent: &str, index: usize) -> String {
        let local = match (self.element_id(), self.routing_row_key()) {
            (Some(id), Some(row)) => format!("{id}[{row:?}]"),
            (Some(id), None) => id.to_owned(),
            (None, _) => format!("@{index}"),
        };
        if parent.is_empty() {
            local
        } else {
            format!("{parent}/{local}")
        }
    }

    /// Spatial children in declaration order, passing through ordinary repeat groups.
    #[doc(hidden)]
    pub fn spatial_children(&self) -> impl Iterator<Item = SpatialChild<'_>> {
        spatial_children(&self.children)
    }

    #[doc(hidden)]
    pub fn prepare_spatial_view(
        &mut self,
        follow_authored_model: bool,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        (environment, texture): (
            impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
            impl Fn(&str) -> Option<TextureAsset3D>,
        ),
    ) {
        if has_spatial_animation(self) {
            let model = self.field(crate::fields::scene_view_3d::MODEL).cloned();
            let particles = super::ParticleInputs::capture(self);
            let meshes = RefCell::new(BTreeMap::new());
            let environments = RefCell::new(BTreeMap::new());
            let textures = RefCell::new(BTreeMap::new());
            self.prepare_spatial_children(
                |key| capture_projection_asset(&meshes, &imported, key),
                (
                    |key| capture_projection_asset(&environments, &environment, key),
                    |key| capture_projection_asset(&textures, &texture, key),
                ),
            );
            self.spatial_mut().spatial_frame_projection = Some(Rc::new(SpatialFrameProjection {
                model,
                particles,
                meshes: meshes.into_inner(),
                environments: environments.into_inner(),
                textures: textures.into_inner(),
                follow_authored_model,
            }));
        } else {
            self.prepare_spatial_children(imported, (environment, texture));
        }
        self.prepare_scene_view(follow_authored_model);
        self.append_mounted_spatial_panels();
    }

    pub(crate) fn reproject_spatial_frame(&mut self) {
        let Some(source) = self.metadata.spatial.spatial_frame_projection.clone() else {
            return;
        };
        // A sampled panel already contains its own 2D transitions. Reuse it
        // after resolving that mount's new spatial pose.
        let mut panels = BTreeMap::new();
        self.retain_children(|child| {
            if let Some(reference) = child.mounted_spatial_reference() {
                panels.insert(reference.to_owned(), child.clone());
                false
            } else {
                true
            }
        });
        self.restore_spatial_frame_inputs(&source);
        {
            self.spatial_mut().spatial_physics = None;
        }
        self.spatial_mut().mounted_physics_source = None;
        self.prepare_spatial_children(
            |key| source.meshes.get(key).cloned(),
            (
                |key| source.environments.get(key).cloned(),
                |key| source.textures.get(key).cloned(),
            ),
        );
        self.prepare_scene_view(source.follow_authored_model);
        let authored_children = self.children.len();
        self.append_mounted_spatial_panels();
        for child in &mut self.children_mut()[authored_children..] {
            if let Some(reference) = child.mounted_spatial_reference()
                && let Some(sampled) = panels.remove(reference)
            {
                *child = sampled;
            }
        }
    }

    pub(crate) fn apply_mounted_motion_sample(&mut self, model: Arc<SceneModel>) {
        let source = self.metadata.spatial.spatial_frame_projection.clone();
        if let Some(source) = &source {
            self.restore_spatial_frame_inputs(source);
        }
        self.spatial_mut().mounted_physics_source = None;
        self.write_input("model", crate::PropertyValue::SceneObjects(model));
        self.prepare_scene_view(source.is_some_and(|source| source.follow_authored_model));
    }

    fn restore_spatial_frame_inputs(&mut self, source: &SpatialFrameProjection) {
        self.restore_input(crate::PropertyId::MODEL, source.model.clone());
        source.particles.restore(self);
    }

    #[doc(hidden)]
    pub fn prepare_spatial_children(
        &mut self,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        (environment, texture): (
            impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
            impl Fn(&str) -> Option<TextureAsset3D>,
        ),
    ) {
        if self.spatial_children().next().is_none() {
            if self.metadata.spatial.spatial_pose_targets.is_some() {
                self.spatial_mut().spatial_pose_targets = None;
            }
            return;
        }
        let owner = self.mounted_item().map(crate::MountedItem::id);
        // Repeated rows otherwise cause multiple reallocations of large SceneNodes.
        let capacity = self
            .children
            .iter()
            .map(|n| {
                if n.is_repeat_group() {
                    n.children.len()
                } else {
                    1
                }
            })
            .sum::<usize>()
            .min(MAX_NODES);
        let mut collected = SpatialChildren {
            nodes: Vec::with_capacity(capacity),
            ..Default::default()
        };
        let has_items = collect(
            self.children_mut().as_mut_slice(),
            "",
            owner,
            &imported,
            &mut collected,
        );
        let SpatialChildren {
            nodes,
            attachments,
            sections,
            mut pose_targets,
        } = collected;
        if has_items {
            self.write_input("__xr-spatial-ui", true);
        }
        let declarations = PhysicsDeclarations::collect(self, &imported);
        let mount = self.mounted_item().and_then(MountedItem::owner);
        let history = mount
            .as_ref()
            .map(|m| m.spatial_samples.get_or_init(Box::default).as_ref());
        let mut spatial = project_spatial_nodes(nodes, declarations.clone(), history);
        SceneModel::set_model_bounds_targets(
            &mut spatial,
            model_bounds::collect(&self.children, &imported),
        );
        let mut particles = Vec::new();
        SpatialParticleSystem::collect(&self.children, &mut particles);
        SceneModel::set_spatial_particles(&mut spatial, particles);
        let mut lights = Vec::new();
        let mut probes = Vec::new();
        let mut fog = Vec::new();
        collect_lighting_and_fog(
            &self.children,
            &environment,
            &texture,
            &mut lights,
            &mut probes,
            &mut fog,
        );
        SceneModel::set_spatial_lights(&mut spatial, lights);
        SceneModel::set_spatial_reflections(&mut spatial, probes);
        SceneModel::set_spatial_fog(&mut spatial, fog);
        let model_prefix = match self.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(model)) => model.section_rank_span(),
            _ => 0,
        };
        SceneModel::set_spatial_sections(&mut spatial, sections, model_prefix);
        let (mut model, spatial_offset) = match self.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(authored)) => (
                SceneModel::combine(authored, &spatial),
                authored.source_row_count(),
            ),
            _ => (spatial.clone(), 0),
        };
        for target in &mut pose_targets {
            target.row += spatial_offset;
        }
        if !pose_targets.is_empty() || self.metadata.spatial.spatial_pose_targets.is_some() {
            self.spatial_mut().spatial_pose_targets =
                (!pose_targets.is_empty()).then(|| Rc::from(pose_targets));
        }
        for (parent, child, mounted) in attachments {
            // Resolve against the declarative rows before adding record-model
            // offsets. A same-named record must never capture this binding.
            let Some(row) = spatial
                .named_row(&parent)
                .and_then(|row| u32::try_from(row).ok())
                .and_then(|row| row.checked_add(spatial_offset))
            else {
                continue;
            };
            model = if let Some((item, owner)) = mounted
                .as_ref()
                .and_then(|item| Some((item, item.owner()?)))
            {
                let key = format!("node-{:x}", item.id().raw());
                owner
                    .scene_attachment
                    .get_or_init(Box::default)
                    .borrow_mut()
                    .attach_at_row(&model, row, &child, &key, false)
            } else {
                let key = format!("node-{parent}");
                SceneAttachmentCache::default().attach_at_row(&model, row, &child, &key, false)
            };
        }
        let plan = match (owner, self.properties.get("physics-world")) {
            (Some(owner), Some(crate::PropertyRef::PhysicsWorld3D(world))) => {
                declarations.map(|declarations| {
                    std::rc::Rc::new(SpatialPhysicsPlan::new(
                        owner,
                        world.clone(),
                        model.clone(),
                        &declarations,
                    ))
                })
            }
            _ => None,
        };
        if plan.is_some() {
            self.spatial_mut().spatial_physics = plan;
        }
        self.write_input("model", crate::PropertyValue::SceneObjects(model));
    }
}

fn collect_lighting_and_fog(
    children: &[Node],
    environment: &impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
    texture: &impl Fn(&str) -> Option<TextureAsset3D>,
    lights: &mut Vec<SpatialLight>,
    probes: &mut Vec<ReflectionProbe>,
    fog: &mut Vec<FogVolume3D>,
) {
    for SpatialChild { node: child, .. } in spatial_children(children) {
        let Some(name) = child.text("__xr-spatial-name") else {
            continue;
        };
        let number = |name, default| child.number(name).unwrap_or(default);
        if child.kind == ItemKind::Light3D {
            let text = |name| child.text(name).unwrap_or_default();
            let scalar = |name| child.number(name);
            let light = SceneLightDefinition {
                kind: child.text("kind").unwrap_or("point"),
                position: [0.0; 3],
                yaw: 0.0,
                elevation: 0.0,
                intensity: number("intensity", 1.0),
                color: child.color("color").unwrap_or(Color(0xffffffff)),
                ambient_color: child.color("ambient-color").unwrap_or(Color(0x000000ff)),
                range: number("range", 0.0),
                falloff: xrack_syntax::builtins::SCENE_LIGHT_FALLOFF_FIELDS.map(scalar),
                inner_angle: number("inner-angle", 20.0),
                outer_angle: number("outer-angle", 35.0),
                casts_shadow: child.boolean("casts-shadow", false),
                shadow_filter: text("shadow-filter"),
                shadow_sampling: text("shadow-sampling"),
                shadow_strength: number("shadow-strength", 1.0),
                shadow_radius: number("shadow-radius", 1.0),
                shadow_world_radius: scalar("shadow-world-radius"),
                shadow_bias: scalar("shadow-bias"),
                shadow_projection: ShadowProjectionSettings::new(
                    scalar("shadow-map-far"),
                    child.int("shadow-map-size"),
                    text("shadow-map-precision"),
                    child.int("shadow-cascades"),
                    ["shadow-split-1", "shadow-split-2", "shadow-split-3"].map(scalar),
                    scalar("shadow-cascade-blend"),
                    scalar("shadow-split-balance"),
                    match child.properties.get("shadow-lock-texels") {
                        Some(crate::PropertyRef::Bool(lock)) => Some(lock),
                        _ => None,
                    },
                ),
                bake_mode: text("bake-mode"),
                layers: child.int("layers").unwrap_or(-1) as u64,
            }
            .prepare();
            lights.extend(light.map(|light| SpatialLight {
                light,
                node: name.into(),
                scope: text("scope").into(),
            }));
        } else if child.kind == ItemKind::ReflectionProbe3D {
            let text = |name| child.text(name).unwrap_or("");
            let vector = |name, default| match child.properties.get(name) {
                Some(crate::PropertyRef::Vector3D(value)) => *value,
                _ => default,
            };
            if let Some(source) = ReflectionSource::resolve(
                (text("texture"), text("source")),
                (
                    child.int("capture-size").unwrap_or(128),
                    text("refresh-mode"),
                    child.int("capture-revision").unwrap_or(0),
                    text("time-slicing"),
                ),
                environment,
                texture,
            ) && let Some(probe) = ReflectionProbe::prepare(
                source,
                Point3D::default(),
                vector("box-size", Vector3D::new(6.0, 6.0, 6.0)),
                vector("box-offset", Vector3D::default()),
                [0.0; 3],
                number("intensity", 1.0),
                child.boolean("parallax-correction", false),
            ) {
                probes.push(
                    probe
                        .with_spatial_owner(child.mounted_item().map(crate::MountedItem::id), name)
                        .with_parent(name.to_owned(), String::new())
                        .with_layers(child.int("layers").unwrap_or(-1) as u64)
                        .with_debug_view(child.boolean("debug-view", false))
                        .with_capture_background(
                            child.color("clear-color"),
                            child.boolean("capture-skybox", true),
                        )
                        .with_capture_sections(child.boolean("capture-sections", true)),
                );
            }
        } else if child.kind == ItemKind::FogVolume3D {
            fog.extend(spatial_fog(child, name));
        }
        if child.kind != ItemKind::Item2D {
            collect_lighting_and_fog(&child.children, environment, texture, lights, probes, fog);
        }
    }
}

fn spatial_fog(child: &Node, name: &str) -> Option<FogVolume3D> {
    let number = |key, default| child.number(key).unwrap_or(default);
    let vector = |key, default| match child.properties.get(key) {
        Some(crate::PropertyRef::Vector3D(value)) => *value,
        _ => default,
    };
    let volume = FogVolumeDefinition {
        position: Point3D::default(),
        size: vector("size", Vector3D::new(1.0, 1.0, 1.0)),
        density: number("density", 0.25),
        color: child.color("color").unwrap_or(Color(0xffffffff)),
        shape: child.text("fog-shape").unwrap_or_default(),
        layers: child.int("layers").unwrap_or(-1) as u64,
        angles: [0.0; 3],
        height: child.boolean("fog-height-enabled", false).then(|| {
            [
                number("fog-height-start", 10.0),
                number("fog-height-end", 0.0),
            ]
        }),
        noise: super::FogNoise::prepare(
            number("fog-noise-amount", 0.0),
            number("fog-noise-scale", 0.8),
            vector("fog-noise-offset", Vector3D::default()),
        ),
    };
    volume
        .prepare()
        .map(|fog| fog.with_parent(name.to_owned(), String::new()))
}

type SpatialAttachment = (String, Arc<SceneModel>, Option<crate::MountedItem>);

#[derive(Default)]
struct SpatialChildren {
    nodes: Vec<SceneNode>,
    attachments: Vec<SpatialAttachment>,
    sections: Vec<super::section::SpatialSectionPlane>,
    pose_targets: Vec<SpatialPoseTarget>,
}

fn collect(
    children: &mut [Node],
    parent: &str,
    owner: Option<MountedItemId>,
    imported: &impl Fn(&str) -> Option<MeshAsset>,
    collected: &mut SpatialChildren,
) -> bool {
    let mut has_items = false;
    for (slot, child) in children.iter_mut().enumerate() {
        if child.is_repeat_group() && child.is_visible() {
            // Pure model rows have no descendants that need a published path.
            // Borrow the repeater as-is so writing a private path does not copy
            // the entire group and every frozen property map on each tick.
            if child.children.iter().all(is_model_leaf) {
                for (row, leaf) in child.children.iter().enumerate() {
                    if collected.nodes.len() == MAX_NODES {
                        break;
                    }
                    if leaf.is_visible() {
                        let name = SpatialChild {
                            node: leaf,
                            slot,
                            repeat_row: Some(row),
                        }
                        .name(parent);
                        collect_model_leaf(leaf, &name, parent, imported, collected);
                    }
                }
                continue;
            }
            for (row, child) in child.children_mut().iter_mut().enumerate() {
                has_items |=
                    collect_child(child, (slot, Some(row)), parent, owner, imported, collected);
            }
        } else {
            has_items |= collect_child(child, (slot, None), parent, owner, imported, collected);
        }
    }
    has_items
}

/// Cache only repeatedly observed immutable leaves. A clone-on-write
/// detaches the weak identity even when there is just one strong reference.
/// Nothing is retained after the owning snapshot leaves the scene.
#[derive(Default)]
pub(crate) struct SpatialLeafCache {
    seen: std::cell::Cell<bool>,
    cached: std::cell::OnceCell<Box<PreparedLeaf>>,
}

impl Clone for SpatialLeafCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for SpatialLeafCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpatialLeafCache")
            .field("ready", &self.cached.get().is_some())
            .finish()
    }
}

struct PreparedLeaf {
    source: crate::SharedNodeIdentity,
    name: String,
    parent: String,
    mesh: MeshAsset,
    node: SceneNode,
}

fn same_asset(old: &MeshAsset, new: &MeshAsset) -> bool {
    match (old, new) {
        (
            MeshAsset::Static(super::Mesh3D::Imported(a)),
            MeshAsset::Static(super::Mesh3D::Imported(b)),
        ) => Arc::ptr_eq(a, b),
        _ => old == new,
    }
}

fn is_model_leaf(child: &Node) -> bool {
    child.kind == ItemKind::Model3D
        && child.children.is_empty()
        && child.geometry_targets().next().is_none()
        && !child.properties.contains_key("scene-model")
}

fn collect_model_leaf(
    child: &Node,
    name: &str,
    parent: &str,
    imported: &impl Fn(&str) -> Option<MeshAsset>,
    collected: &mut SpatialChildren,
) {
    // A missing or replaced live asset must be sampled just once, including
    // the fall-through to normal preparation after a cache miss.
    let sampled = std::cell::OnceCell::new();
    let read = |key: &str| sampled.get_or_init(|| imported(key)).clone();
    if let Some(node) = cached_model(child, name, parent, &read).or_else(|| {
        spatial_node(child, name, parent, None, |key| {
            if child.text("mesh") == Some(key) {
                read(key)
            } else {
                imported(key)
            }
        })
    }) {
        collected.nodes.push(node);
    }
}

fn cached_model(
    child: &Node,
    name: &str,
    parent: &str,
    imported: &impl Fn(&str) -> Option<MeshAsset>,
) -> Option<SceneNode> {
    if !child.has_shared_storage() || !child.spatial_leaf_cache().seen.replace(true) {
        return None;
    }
    let mesh = child.text("mesh").filter(|v| !v.is_empty())?;
    let entry = &child.spatial_leaf_cache().cached;
    if let Some(last) = entry.get() {
        if last.source.matches(child) && last.name == name && last.parent == parent {
            // Re-resolve a live asset even when its authored path is stable.
            let resolved = MeshAsset::resolve(mesh, imported)?;
            if same_asset(&last.mesh, &resolved) {
                return Some(last.node.clone());
            }
        }
        return None;
    }
    // Only leaf models with inert inputs can bypass collection. Animated
    // bindings, attachments, observers and live nested models take the full path.
    if !child.common.animations().is_empty()
        || !child.common.state_timings().is_empty()
        || child.text("lod-of").is_some_and(|v| !v.is_empty())
        || child.text("instance-of").is_some_and(|v| !v.is_empty())
        || child.properties.iter().any(|(_, v)| {
            if let crate::PropertyRef::MeshAsset3D(asset) = v {
                return asset.is_loaded();
            }
            !matches!(
                v,
                crate::PropertyRef::SpatialMaterial(None)
                    | crate::PropertyRef::Int(_)
                    | crate::PropertyRef::Float(_)
                    | crate::PropertyRef::Bool(_)
                    | crate::PropertyRef::Length(_)
                    | crate::PropertyRef::String(_)
                    | crate::PropertyRef::Color(_)
                    | crate::PropertyRef::Point3D(_)
                    | crate::PropertyRef::Vector3D(_)
                    | crate::PropertyRef::Quaternion3D(_)
            )
        })
    {
        return None;
    }
    let asset = MeshAsset::resolve(mesh, imported)?;
    let node = spatial_node(child, name, parent, None, |_| Some(asset.clone()))?;
    let _ = entry.set(Box::new(PreparedLeaf {
        source: child.snapshot_identity(),
        name: name.into(),
        parent: parent.into(),
        mesh: asset,
        node: node.clone(),
    }));
    Some(node)
}

fn collect_child(
    child: &mut Node,
    (slot, repeat_row): (usize, Option<usize>),
    parent: &str,
    owner: Option<MountedItemId>,
    imported: &impl Fn(&str) -> Option<MeshAsset>,
    collected: &mut SpatialChildren,
) -> bool {
    if !child.kind.is_spatial() || !child.is_visible() || collected.nodes.len() == MAX_NODES {
        return false;
    }
    let name = SpatialChild {
        node: child,
        slot,
        repeat_row,
    }
    .name(parent);
    if matches!(
        child.kind,
        ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D
    ) {
        child.write_input("__xr-spatial-name", name);
        return false;
    }
    if is_model_leaf(child) {
        collect_model_leaf(child, &name, parent, imported, collected);
        return false;
    }
    let physics_id = matches!(
        child.kind,
        ItemKind::RigidBody3D | ItemKind::CharacterController3D | ItemKind::Trigger3D
    )
    .then(|| owner.map_or_else(|| name.clone(), |owner| scoped_id(owner, &name)));
    let Some(node) = spatial_node(child, &name, parent, physics_id.as_deref(), imported) else {
        return false;
    };
    let scope = child.text("scope").unwrap_or("scene");
    if child.kind == ItemKind::SectionPlane3D
        && matches!(scope, "scene" | "parent")
        && let Some(anchor) =
            super::hierarchy::SceneNodeAttachment::new(name.clone(), String::new())
    {
        let normal = match child.properties.get("normal") {
            Some(crate::PropertyRef::Vector3D(normal)) => *normal,
            _ => Vector3D::default(),
        };
        collected
            .sections
            .push(super::section::SpatialSectionPlane {
                anchor,
                row: collected.nodes.len() as u32,
                layers: child.int("layers").unwrap_or(-1) as u64,
                normal,
                color: child.color("cap-color"),
                parent_scope: scope == "parent",
                root_prefix: 0,
            });
    }
    let row = collected.nodes.len() as u32;
    collected
        .pose_targets
        .extend(child.geometry_targets().filter_map(|target| {
            target
                .resolve()
                .filter(GeometryHandle::observes_spatial_pose)
                .map(|_| SpatialPoseTarget {
                    name: name.clone(),
                    row,
                    camera: child.kind == ItemKind::Camera3D,
                    target: target.clone(),
                })
        }));
    collected.nodes.push(node);
    if matches!(child.kind, ItemKind::Node3D | ItemKind::Model3D)
        && let Some(crate::PropertyRef::SceneObjects(scene)) = child.properties.get("scene-model")
    {
        collected
            .attachments
            .push((name.clone(), scene.clone(), child.mounted_item().cloned()));
    }
    // A replacement contributes mesh data to its primary, rather than a scene subtree.
    if child
        .text("lod-of")
        .is_some_and(|target| !target.is_empty())
    {
        return false;
    }
    child.write_input("__xr-spatial-name", name.clone());
    child.kind == ItemKind::Item2D
        || collect(
            child.children_mut().as_mut_slice(),
            &name,
            owner,
            imported,
            collected,
        )
}

fn custom_spatial_camera_settings(node: &Node) -> Option<SceneCameraSettings> {
    thread_local! {
        static MATRICES: CameraMatrixCache = const { CameraMatrixCache::new() };
    }
    let crate::PropertyRef::Record(matrix) = node.properties.get("camera-projection")? else {
        return None;
    };
    let space = node.text("camera-clip-space").unwrap_or_default();
    Some(
        MATRICES
            .with(|cache| SceneCameraSettings::custom_from_record(matrix, space, cache))?
            .with_reverse_depth(node.boolean("camera-reverse-depth", false))
            .with_frustum_culling(SpatialCameraLens::frustum_culling(node)),
    )
}

// Moving model leaves typically have only pose, color and clip inputs.
// Inspect their small property set once. Unknown fields, child colliders
// and materials continue through the full authoring projection below.
fn plain_model<'a>(child: &'a Node, name: &str, parent: &str) -> Option<SceneNodeDefinition<'a>> {
    if child.kind != ItemKind::Model3D || !child.children.is_empty() {
        return None;
    }
    let mut spec = SceneNodeDefinition {
        scale: [1.; 3],
        visible: true,
        opacity: 1.,
        color: Color(0xffffffff),
        layers: u64::MAX,
        pickable: true,
        casts_shadow: true,
        receives_shadow: true,
        receives_reflections: true,
        casts_reflections: true,
        instance_count_override: -1,
        lod_bias: 1.,
        camera_lod_bias: 1.,
        motion_vector_enabled: true,
        motion_vector_scale: 1.,
        instancing_lod_range: [0., -1.],
        instancing_lod_factor: -1.,
        lightmap_resolution: LightmapResolution::from_settings(0, 0.),
        ..Default::default()
    };
    for (key, value) in &child.properties {
        match (key, value) {
            ("visible", crate::PropertyRef::Bool(true))
            | ("__xr-spatial-name", crate::PropertyRef::String(_)) => {}
            ("mesh", crate::PropertyRef::String(v)) => spec.mesh = v,
            ("mesh-asset", crate::PropertyRef::MeshAsset3D(asset)) => spec.mesh_asset = Some(asset),
            ("material", crate::PropertyRef::SpatialMaterial(style)) => {
                spec.material = style.as_deref().cloned()
            }
            ("position", crate::PropertyRef::Point3D(v)) => spec.position = [v.x, v.y, v.z],
            ("scale", crate::PropertyRef::Vector3D(v)) => spec.scale = [v.x, v.y, v.z],
            ("pivot", crate::PropertyRef::Point3D(v)) => spec.pivot = [v.x, v.y, v.z],
            ("orientation", crate::PropertyRef::Quaternion3D(v)) => spec.orientation = Some(*v),
            ("animation", crate::PropertyRef::String(v)) => spec.animation.from.clip.clone_from(v),
            ("animation-time", crate::PropertyRef::Float(v)) if v.is_finite() => {
                spec.animation.from.time = v
            }
            ("animation-loop", crate::PropertyRef::Bool(v)) => spec.animation.from.looping = v,
            ("animation-to", crate::PropertyRef::String(v)) => spec.animation.to.clip.clone_from(v),
            ("animation-to-time", crate::PropertyRef::Float(v)) if v.is_finite() => {
                spec.animation.to.time = v
            }
            ("animation-to-loop", crate::PropertyRef::Bool(v)) => spec.animation.to.looping = v,
            ("animation-blend", crate::PropertyRef::Float(v)) if v.is_finite() => {
                spec.animation.weight = v
            }
            ("opacity", crate::PropertyRef::Float(v)) if v.is_finite() => spec.opacity = v,
            ("receives-reflections", crate::PropertyRef::Bool(v)) => spec.receives_reflections = v,
            ("casts-reflections", crate::PropertyRef::Bool(v)) => spec.casts_reflections = v,
            ("casts-shadow", crate::PropertyRef::Bool(v)) => spec.casts_shadow = v,
            ("receives-shadow", crate::PropertyRef::Bool(v)) => spec.receives_shadow = v,
            ("pickable", crate::PropertyRef::Bool(v)) => spec.pickable = v,
            ("color", crate::PropertyRef::Color(v)) => spec.color = v,
            _ => return None,
        }
    }
    if spec.mesh.is_empty() && spec.mesh_asset.is_none() {
        return None;
    }
    spec.id = name.to_owned();
    spec.parent = parent.to_owned();
    Some(spec)
}

fn spatial_node(
    child: &Node,
    name: &str,
    parent: &str,
    physics_id: Option<&str>,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Option<SceneNode> {
    if physics_id.is_none()
        && let Some(spec) = plain_model(child, name, parent)
    {
        let mut node = spec.prepare(imported, true)?;
        node.record_spatial_motion(child, None);
        return Some(finish_node(node, child, Vec::new()));
    }
    let point = |name| match child.properties.get(name) {
        Some(crate::PropertyRef::Point3D(Point3D { x, y, z })) => [*x, *y, *z],
        _ => [0.0; 3],
    };
    let scale = match child.properties.get("scale") {
        Some(crate::PropertyRef::Vector3D(Vector3D { x, y, z })) => [*x, *y, *z],
        _ => [1.0; 3],
    };
    let (camera, camera_lens) = if child.kind != ItemKind::Camera3D {
        (None, None)
    } else if child.text("camera-kind") == Some("custom") {
        (custom_spatial_camera_settings(child), None)
    } else {
        let lens = SpatialCameraLens::from_node(child);
        (lens.as_ref().and_then(|lens| lens.settings(|_| None)), lens)
    };
    let mesh = child.text("mesh").unwrap_or("");
    let mesh_asset = match child.properties.get("mesh-asset") {
        Some(crate::PropertyRef::MeshAsset3D(asset)) => Some(asset),
        _ => None,
    };
    let playback = |clip, time, looping| MeshPlayback {
        clip: child.text(clip).unwrap_or("").to_owned(),
        time: child.number(time).unwrap_or(0.0),
        looping: child.boolean(looping, false),
    };
    let morph_weights = match child.properties.get("morph-weights") {
        Some(crate::PropertyRef::Record(record)) => record
            .fields()
            .filter_map(|(name, value)| match value {
                Value::Float(weight) => Some((name, *weight)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let mut colliders: Vec<_> = child
        .spatial_children()
        .filter(|child| child.node.kind == ItemKind::CollisionShape3D)
        .map(|child| {
            let node = child.node;
            SceneInspectionCollider {
                name: child.name(""),
                shape: node.text("shape").unwrap_or("box").to_owned(),
                mesh: node.text("mesh").unwrap_or_default().to_owned(),
                position: match node.properties.get("position") {
                    Some(crate::PropertyRef::Point3D(point)) => *point,
                    _ => Point3D::default(),
                },
                size: match node.properties.get("size") {
                    Some(crate::PropertyRef::Vector3D(size)) => *size,
                    _ => Vector3D::new(1.0, 1.0, 1.0),
                },
                orientation: match node.properties.get("orientation") {
                    Some(crate::PropertyRef::Quaternion3D(rotation)) => *rotation,
                    _ => Quaternion3D::IDENTITY,
                },
                visible: node.is_visible(),
                source: SceneInspectionSource::from_node(node),
            }
        })
        .collect();
    let collision_shapes = (matches!(child.kind, ItemKind::Node3D | ItemKind::Model3D)
        && !colliders.is_empty())
    .then(|| {
        colliders
            .iter()
            .filter(|shape| shape.visible)
            .take(MAX_NODES)
            .filter_map(|shape| {
                SceneCollisionShape::with_rotation(
                    &shape.shape,
                    shape.position,
                    shape.size,
                    shape.orientation.rotation_f32(),
                    &shape.mesh,
                    &imported,
                )
            })
            .collect::<Vec<_>>()
            .into()
    });
    colliders.truncate(MAX_NODES);
    let path = if child.kind == ItemKind::Path3D
        && let Some(crate::PropertyRef::ScenePathPoints(points)) =
            child.properties.get("path-points")
        && let interpolation @ ("" | "linear" | "catmull-rom") =
            child.text("interpolation").unwrap_or_default()
    {
        Some(Box::new(super::path::ScenePath {
            points: points.clone(),
            closed: child.boolean("closed", false),
            smooth: interpolation == "catmull-rom",
        }))
    } else {
        None
    };
    let color = child.color("color").unwrap_or(Color(0xffffffff));
    use super::path::{PathMeshStyle, Sweep};
    let sweep = path.as_ref().and_then(|path| {
        let up = match child.properties.get("sweep-up") {
            Some(crate::PropertyRef::Vector3D(up)) => *up,
            _ => Vector3D::new(0.0, 1.0, 0.0),
        };
        let style = Sweep::new(
            child.text("sweep-profile").unwrap_or_default(),
            child.number("sweep-width").unwrap_or(1.0),
            up,
            child.int("sweep-sides").unwrap_or(12),
            child.boolean("sweep-capped", true),
        )?;
        path.mesh(PathMeshStyle::Sweep(style))
    });
    let has_surface = sweep.is_some();
    let guide = path
        .as_ref()
        .filter(|_| !has_surface && child.boolean("debug-view", false))
        .and_then(|path| path.mesh(PathMeshStyle::Guide(color)));
    let object_color = if guide.is_some() {
        Color(0xffffffff)
    } else {
        color
    };
    let position = point("position");
    let decal = if child.kind == ItemKind::Decal3D {
        let size = match child.properties.get("size") {
            Some(crate::PropertyRef::Vector3D(size)) => *size,
            _ => Vector3D::new(1.0, 1.0, 0.5),
        };
        super::decal::DecalVolume::new(
            size,
            child.number("normal-angle").unwrap_or(75.0),
            child.number("surface-offset").unwrap_or(0.001),
        )
        .map(|volume| {
            Box::new(super::decal::Decal {
                target: child.text("decal-target").unwrap_or_default().into(),
                volume,
            })
        })
    } else {
        None
    };
    let material = match child.properties.get("material") {
        Some(crate::PropertyRef::SpatialMaterial(Some(style)))
            if child.kind != ItemKind::Path3D || has_surface =>
        {
            Some(style.as_ref().clone())
        }
        _ => None,
    };
    let material = if decal.is_some() {
        let mut style = material.unwrap_or_default();
        style.alpha_mode = Some(super::MeshAlphaMode::Blend);
        style.depth_draw_mode = Some(super::MeshDepthDraw::Never);
        style.unlit.get_or_insert(true);
        Some(style)
    } else {
        material
    };
    let definition = SceneNodeDefinition {
        id: name.to_owned(),
        collidable: child.boolean("collidable", collision_shapes.is_some()),
        trigger: child.boolean("trigger", false),
        collision_shapes,
        physics_body: physics_id.unwrap_or_default(),
        geometry: match child.properties.get("geometry") {
            Some(crate::PropertyRef::SpatialGeometry(Some(geometry))) => Some(geometry.input()),
            _ => sweep
                .or(guide)
                .map(|mesh| SceneGeometryInput::Authored(Some(mesh))),
        },
        skin_joints: match child.properties.get("skin-joints") {
            Some(crate::PropertyRef::SpatialSkinJoints(joints)) => joints.clone(),
            _ => None,
        },
        animation: MeshAnimationBlend {
            from: playback("animation", "animation-time", "animation-loop"),
            to: playback("animation-to", "animation-to-time", "animation-to-loop"),
            weight: child.number("animation-blend").unwrap_or(0.0),
            layers: match child.properties.get("animation-layers") {
                Some(crate::PropertyRef::SpatialAnimationLayers(layers)) => layers.clone(),
                _ => Arc::default(),
            },
            node_overrides: match child.properties.get("animation-node-overrides") {
                Some(crate::PropertyRef::SpatialAnimationOverrides(overrides)) => overrides.clone(),
                _ => Arc::default(),
            },
        },
        morph_weights: &morph_weights,
        instance_of: child.text("instance-of").unwrap_or_default().to_owned(),
        instance_root: child.text("instance-root").unwrap_or_default().to_owned(),
        instance_template: child.boolean("instance-template", false),
        instance_data: record_instance_data(child.properties.get("instance-data")),
        instance_shadow_bounds: match (
            child.properties.get("instance-shadow-bounds-min"),
            child.properties.get("instance-shadow-bounds-max"),
        ) {
            (Some(crate::PropertyRef::Vector3D(min)), Some(crate::PropertyRef::Vector3D(max))) => {
                Some([*min, *max])
            }
            _ => None,
        },
        instance_table: ["instance-table", "random-instances"]
            .into_iter()
            .find_map(|name| match child.properties.get(name) {
                Some(crate::PropertyRef::InstanceTable3D(table)) if table.is_loaded() => {
                    Some(table.clone())
                }
                _ => None,
            })
            .unwrap_or_default(),
        instance_start_index: child.int("instance-start-index").unwrap_or(0),
        instance_has_transparency: child.boolean("instance-has-transparency", false),
        instance_depth_sorting: child.boolean("instance-depth-sorting", false),
        parent: parent.to_owned(),
        parent_node: if child.kind.is_spatial_visual() {
            child.text("parent-node").unwrap_or_default().to_owned()
        } else {
            String::new()
        },
        mesh,
        material_variant: child.text("material-variant").unwrap_or_default(),
        model_blend: super::particles::model_blend::model_blend_from_fields(|name| {
            child.properties.get(name)
        }),
        imported_camera_overrides: match child.properties.get("imported-camera-overrides") {
            Some(crate::PropertyRef::SpatialImportedCameras(overrides)) => overrides.to_vec(),
            _ => Vec::new(),
        },
        imported_light_overrides: match child.properties.get("imported-light-overrides") {
            Some(crate::PropertyRef::SpatialImportedLights(overrides)) => overrides.to_vec(),
            _ => Vec::new(),
        },
        mesh_asset,
        position,
        pivot: point("pivot"),
        scale,
        orientation: match child.properties.get("orientation") {
            Some(crate::PropertyRef::Quaternion3D(rotation)) => Some(*rotation),
            _ => None,
        },
        camera,
        aim_target: if child.kind.is_spatial_visual() {
            child.text("look-at").unwrap_or_default()
        } else {
            ""
        },
        aim_point: match child.properties.get("look-at-point") {
            Some(crate::PropertyRef::Point3D(point)) => Some(*point),
            _ => None,
        },
        aim_up: match child.properties.get("look-at-up") {
            Some(crate::PropertyRef::Vector3D(up)) => Some(*up),
            _ => None,
        },
        visible: true,
        opacity: child.number("opacity").unwrap_or(1.0),
        color: object_color,
        layers: child.int("layers").unwrap_or(-1) as u64,
        pickable: (child.kind != ItemKind::Path3D || has_surface)
            && child.boolean("pickable", true),
        casts_shadow: (child.kind != ItemKind::Path3D || has_surface)
            && child.boolean("casts-shadow", true),
        receives_shadow: (child.kind != ItemKind::Path3D || has_surface)
            && child.boolean("receives-shadow", true),
        receives_reflections: child.boolean("receives-reflections", true),
        casts_reflections: child.boolean("casts-reflections", true),
        lightmap: child.properties.get("lightmap").and_then(|image| {
            BakedLightmap::from_input(
                image,
                child.text("lightmap-mode").unwrap_or_default(),
                child.number("lightmap-intensity").unwrap_or(1.0),
                [
                    child.number("lightmap-u").unwrap_or(0.0),
                    child.number("lightmap-v").unwrap_or(0.0),
                    child.number("lightmap-width").unwrap_or(1.0),
                    child.number("lightmap-height").unwrap_or(1.0),
                ],
            )
        }),
        bake_role: child.text("bake-role").unwrap_or_default(),
        lightmap_resolution: LightmapResolution::from_settings(
            child.int("lightmap-size").unwrap_or(0),
            child.number("lightmap-texels-per-unit").unwrap_or(0.0),
        ),
        material,
        material_slots: match child.properties.get("material-slots") {
            Some(crate::PropertyRef::SpatialMaterialSlots(slots)) => slots.to_vec(),
            _ => Vec::new(),
        },
        instance_count_override: child.int("instance-count-override").unwrap_or(-1),
        lod_switch: child.boolean("lod-switch", false),
        lod_camera: child.text("lod-camera").unwrap_or_default().to_owned(),
        lod_fade_distance: child.number("lod-fade-distance"),
        lod_of: child.text("lod-of").unwrap_or_default().to_owned(),
        lod_max_size: match child.properties.get("lod-max-size") {
            Some(crate::PropertyRef::Length(length)) => length.0,
            _ => 0.0,
        },
        lod_min_distance: child.number("lod-min-distance").unwrap_or_default(),
        lod_bias: child.number("lod-bias").unwrap_or(1.0),
        camera_lod_bias: child.number("camera-lod-bias").unwrap_or(1.0),
        depth_bias: child.number("depth-bias").unwrap_or_default(),
        motion_vector_enabled: child.boolean("motion-vector-enabled", true),
        motion_vector_scale: child.number("motion-vector-scale").unwrap_or(1.0),
        instancing_lod_range: [
            child.number("instancing-lod-min").unwrap_or(0.0),
            child.number("instancing-lod-max").unwrap_or(-1.0),
        ],
        instancing_lod_factor: child.number("instancing-lod-factor").unwrap_or(-1.0),
        ..Default::default()
    };
    let mut node = definition.prepare(imported, true)?;
    node.record_spatial_motion(child, camera_lens);
    node.path = path;
    node.decal = decal;
    if child.kind == ItemKind::PlanarReflection3D {
        let bias = child.number("reflection-clip-bias").unwrap_or(0.001);
        if bias.is_finite() {
            node.reflection_clip_bias = Some(bias.clamp(0.0, 1.0) as f32);
        }
    }
    if child.kind == ItemKind::PathFollower3D
        && let Some(target) = child.text("path").filter(|target| !target.is_empty())
    {
        node.follow = Some(Box::new(super::path::PathFollower {
            target: target.into(),
            progress: child.number("progress").unwrap_or_default(),
            offset: position.map(|coordinate| coordinate as f32).into(),
            orient: child.boolean("orient-to-path", false),
            up: match child.properties.get("path-up") {
                Some(crate::PropertyRef::Vector3D(up)) => Some(*up),
                _ => Some(crate::Vector3D::new(0.0, 1.0, 0.0)),
            },
        }));
    }
    Some(finish_node(node, child, colliders))
}

fn finish_node(
    mut node: SceneNode,
    child: &Node,
    colliders: Vec<SceneInspectionCollider>,
) -> SceneNode {
    node.inspection_kind = Some(child.kind.name());
    node.spatial_row_key = child.mounted_item().map(|item| crate::RowKey {
        // Zero distinguishes authored spatial slots from allocated model IDs.
        model: 0,
        row: item.id().raw(),
        scope: 0,
    });
    let source = SceneInspectionSource::from_node(child);
    if source.is_some() || !colliders.is_empty() {
        node.inspection = Some(Arc::new(SceneInspectionDetails { source, colliders }));
    }
    node
}

#[test]
fn plain_model_matches_authoring_defaults_and_falls_back_before_import() {
    let mut child = Node::new("Model3D", None);
    child.write_input("mesh", "asset:actor.glb".to_owned());
    for (key, value) in [
        (
            "position",
            crate::PropertyValue::from(Point3D::new(2., -1., 3.)),
        ),
        (
            "scale",
            crate::PropertyValue::from(Vector3D::new(0.8, 2., 1.)),
        ),
        (
            "orientation",
            crate::PropertyValue::from(Quaternion3D::IDENTITY),
        ),
        ("color", crate::PropertyValue::Color(Color(0xAB12CDFF))),
        ("animation", crate::PropertyValue::from("Run")),
        ("animation-loop", crate::PropertyValue::Bool(true)),
        ("animation-time", crate::PropertyValue::Float(0.35)),
        ("animation-to", crate::PropertyValue::from("Idle")),
        ("animation-to-time", crate::PropertyValue::Float(0.7)),
        ("animation-to-loop", crate::PropertyValue::Bool(true)),
        ("animation-blend", crate::PropertyValue::Float(0.25)),
        ("opacity", crate::PropertyValue::Float(0.75)),
        ("casts-shadow", crate::PropertyValue::Bool(false)),
        ("casts-reflections", crate::PropertyValue::Bool(false)),
        ("receives-reflections", crate::PropertyValue::Bool(false)),
        (
            "mesh-asset",
            crate::PropertyValue::from(crate::MeshAsset3D::default()),
        ),
        (
            "material",
            crate::PropertyValue::SpatialMaterial(Some(Arc::new(Default::default()))),
        ),
    ] {
        child.write_input(key, value);
        assert!(plain_model(&child, "unit", "team").is_some());
        let mut full = child.clone();
        full.write_input("lod-bias", 1.);
        assert!(plain_model(&full, "unit", "team").is_none());
        let load = |_: &str| Some(MeshAsset::Static(super::Mesh3D::Box));
        let a = spatial_node(&child, "unit", "team", None, load).unwrap();
        let b = spatial_node(&full, "unit", "team", None, load).unwrap();
        assert_eq!(a, b);
    }
    child.write_input("collidable", true);
    assert!(plain_model(&child, "unit", "team").is_none());
}

#[test]
fn frozen_model_projection_tracks_source_placement_and_live_asset() {
    use super::Mesh3D;
    let mut original = Node::new(ItemKind::Model3D, None);
    original.write_input("mesh", "live.glb".to_string());
    let mut original = original.into_shared();
    let draw = |source: &Node, slot, asset: Option<MeshAsset>| {
        let mut rows = SpatialChildren::default();
        let mut child = source.clone();
        let calls = std::cell::Cell::new(0);
        collect_child(
            &mut child,
            (slot, None),
            "root",
            None,
            &|_| {
                calls.set(calls.get() + 1);
                asset.clone()
            },
            &mut rows,
        );
        assert_eq!(calls.get(), 1);
        (child, rows.nodes)
    };
    let cube = Some(MeshAsset::Static(Mesh3D::Box));
    let (_, initial) = draw(&original, 0, cube.clone());
    let (second, repeat) = draw(&original, 0, cube.clone());
    let (third, hit) = draw(&original, 0, cube.clone());
    assert_eq!(initial, repeat);
    assert_eq!(initial, hit);
    assert!(second.shares_storage_with(&third));
    assert_ne!(initial, draw(&original, 1, cube.clone()).1);
    assert_ne!(
        initial,
        draw(&original, 0, Some(MeshAsset::Static(Mesh3D::Sphere))).1
    );
    assert!(draw(&original, 0, None).1.is_empty());
    original.write_input("position", Point3D::new(2., 0., 0.));
    assert_ne!(initial, draw(&original, 0, cube).1);
}

#[test]
fn repeated_models_reuse_unedited_snapshots_without_hiding_asset_changes() {
    use super::Mesh3D;
    let leaf = |x| {
        let mut node = Node::new(ItemKind::Model3D, None);
        node.write_input("mesh", "live.glb".to_owned());
        node.write_input("mesh-asset", crate::MeshAsset3D::default());
        node.write_input("material", crate::PropertyValue::SpatialMaterial(None));
        node.write_input("animation-time", x);
        node.write_input("position", Point3D::new(x, 0., 0.));
        node.into_shared()
    };
    let first = leaf(0.);
    let second = leaf(1.);
    let group = crate::repeat_scene(vec![first.clone(), second.clone()], false).into_shared();
    let prepare = |group: &Node, mesh: Mesh3D| {
        let mut rows = SpatialChildren::default();
        let mut children = [group.clone()];
        let calls = std::cell::Cell::new(0);
        assert!(!collect(
            &mut children,
            "parent",
            None,
            &|_| {
                calls.set(calls.get() + 1);
                Some(MeshAsset::Static(mesh.clone()))
            },
            &mut rows
        ));
        assert_eq!(calls.get(), 2);
        assert!(children[0].shares_storage_with(group));
        assert_eq!(rows.nodes.len(), 2);
        rows.nodes
    };
    let expected = prepare(&group, Mesh3D::Box);
    assert_eq!(expected, prepare(&group, Mesh3D::Box));
    assert!(first.spatial_leaf_cache().cached.get().is_some());
    let edited = crate::repeat_scene(vec![first.clone(), leaf(2.)], false).into_shared();
    let next = prepare(&edited, Mesh3D::Box);
    assert_eq!(next[0], expected[0]);
    assert_ne!(next[1], expected[1]);
    assert_ne!(next, prepare(&edited, Mesh3D::Sphere));
    assert_eq!(expected, prepare(&group, Mesh3D::Box));

    // The prepared leaf keeps a weak snapshot identity. With the other
    // snapshots released, the next edit moves the allocation without cloning.
    drop(edited);
    drop(group);
    let mut first = first;
    assert!(first.owns_storage());
    first.write_input("position", Point3D::new(5., 0., 0.));
    assert!(first.spatial_leaf_cache().cached.get().is_none());
    let moved = crate::repeat_scene(vec![first.clone(), second], false).into_shared();
    let fresh = prepare(&moved, Mesh3D::Box);
    assert_ne!(fresh[0], expected[0]);
    assert_eq!(fresh, prepare(&moved, Mesh3D::Box));
    assert!(first.spatial_leaf_cache().cached.get().is_some());
}
