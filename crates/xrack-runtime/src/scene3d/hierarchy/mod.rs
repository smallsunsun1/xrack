//! Local-to-world scene transforms shared by both UI backends and ray queries.
mod aim;
mod composition;
pub(crate) mod delegate_events;
pub(crate) mod delegates;
mod loaded_physics;
mod motion;
mod repeat;
mod retained;
pub(super) use retained::RetainedHierarchy;
mod subtree_lod;
mod table_stream;
pub use table_stream::TableProjection;

use super::spatial::{PhysicsDeclarations, SpatialParticleSystem};
use composition::SceneComposition;
pub(in crate::scene3d) use loaded_physics::LoadedPhysics;
use loaded_physics::LoadedPhysicsKey;
pub(crate) use motion::MotionProperty;
use motion::SpatialMotion;
pub use repeat::FragmentPlacementRow;
pub(super) use repeat::RepeatProjectionCache;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    ops::{Deref, Range},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use subtree_lod::{ExternalLodCameras, SubtreeLods};

use nalgebra::{Matrix3, Matrix4, Quaternion, Rotation3, UnitQuaternion, Vector3};
use rapier3d::prelude::Pose as RigidPose;

use crate::{
    Color, Instance3D, MeshNode3D, MountedItemId, Node, PhysicsWorld3D, Point2D, Point3D,
    Quaternion3D, RecordList, RecordValue, Value, VecModel, Vector3D,
    scene::geometry::ModelBoundsTarget,
    scene3d::bounds::Bounds3D,
    scene3d::camera::{
        CameraMatrixCache, CameraNode, LodProjection, SceneCamera, SceneCameraSettings,
    },
    scene3d::effect::{CaptureModels, CaptureRenderables},
    scene3d::instance_table::{InstancePlacements, InstanceRange, InstanceTable3D},
    scene3d::lighting::{
        ImportedLightOverride, MAX_SCENE_LIGHTS, SceneLight, SceneLightScope, SpatialLight,
    },
    scene3d::lightmap::{BakeRole, BakedLightmap, LightmapResolution},
    scene3d::mesh::animation::{
        AnimatedMesh, ImportedCameraOverride, MeshAnimationBlend, MeshAnimationLayer,
        MeshAnimationNodeOverride, MeshInstanceSpace, MeshPlacement, MeshPlayback, MeshPose,
        MeshSampleOptions, SampledMesh, matrix_orientation, prepare_animation_layers,
        prepare_animation_node_overrides,
    },
    scene3d::mesh::authored::{
        SceneMeshIndices, SceneMeshInputs, SceneMeshSubset, SceneMeshVertex, SceneSkinWeight,
        record_morph_delta,
    },
    scene3d::mesh::geometry::{GeometryStatus, PreparedGeometry},
    scene3d::mesh::nodes::{MeshNodeCatalog, prepare_imported_node_overrides},
    scene3d::mesh::skin::{JointPalette, SceneSkinJoint, joint_rows, prepare_scene_skin_joints},
    scene3d::pick::BoundsSegment,
    scene3d::random_instances::{InstancePlacement, SceneRandomInstances},
    scene3d::visibility::{Frustum, INDEX_THRESHOLD, SceneVisibility, VisibilityIndex},
    scene3d::{
        CaptureMaterial, FogVolume3D, InstanceOrder, InstancingLodRange, MAIN_LAYER, Mesh3D,
        MeshAsset, ReflectionProbe, SceneObject, SceneParametricGeometry,
    },
};

/// Zero is the unscoped rank. Lighting and section ranks occupy independent
/// 16-bit lanes in the instance record and the GPU light-scope bounds.
pub const MAX_SCENE_NODES: usize = u16::MAX as usize;
pub(super) use MAX_SCENE_NODES as MAX_NODES;
const NODE_REFERENCE_PREFIX: &str = "@xrack-node/";

pub(crate) fn format_node_reference(key: crate::RowKey, namespace: &str) -> String {
    format!(
        "{NODE_REFERENCE_PREFIX}{:016x}/{:016x}/{namespace}",
        key.model, key.row
    )
}

fn scene_placement_namespace(key: &str) -> Arc<str> {
    if key.contains(['%', '/']) {
        key.replace('%', "%25").replace('/', "%2F").into()
    } else {
        Arc::from(key)
    }
}

pub(super) fn parse_node_reference(reference: &str) -> Option<(crate::RowKey, &str)> {
    let reference = reference.strip_prefix(NODE_REFERENCE_PREFIX)?;
    let (model, rest) = reference.split_once('/')?;
    let (row, namespace) = rest.split_once('/')?;
    Some((
        crate::RowKey {
            model: u64::from_str_radix(model, 16).ok()?,
            row: u64::from_str_radix(row, 16).ok()?,
            scope: 0,
        },
        namespace,
    ))
}
pub(crate) const NO_MESH_NODE: u32 = u32::MAX;

mod placement;
pub(super) use placement::{
    MAX_AUTHORED_POSITION, MAX_AUTHORED_SCALE, MAX_LOCAL_OFFSET, MIN_AUTHORED_SCALE,
};
pub(crate) use placement::{SceneTransform, euler_rotation};

#[doc(hidden)]
pub enum SceneGeometryInput<'a> {
    Parametric(SceneParametricGeometry<'a>),
    Authored(Option<Mesh3D>),
    Outline(PreparedGeometry),
    Disabled,
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub enum SpatialGeometry {
    Mesh(Option<Mesh3D>),
    Outline(PreparedGeometry),
    Disabled,
}

impl SceneGeometryInput<'_> {
    pub fn into_spatial(self) -> Option<SpatialGeometry> {
        Some(match self {
            Self::Authored(mesh) => SpatialGeometry::Mesh(mesh),
            Self::Outline(outline) => SpatialGeometry::Outline(outline),
            Self::Disabled => SpatialGeometry::Disabled,
            Self::Parametric(geometry) if geometry.is_disabled_axis_grid() => {
                SpatialGeometry::Disabled
            }
            Self::Parametric(geometry) if geometry.shape.is_empty() => return None,
            Self::Parametric(geometry) => SpatialGeometry::Mesh(geometry.mesh()),
        })
    }
}

impl SpatialGeometry {
    pub(super) fn input(&self) -> SceneGeometryInput<'static> {
        match self {
            Self::Mesh(mesh) => SceneGeometryInput::Authored(mesh.clone()),
            Self::Outline(outline) => SceneGeometryInput::Outline(outline.clone()),
            Self::Disabled => SceneGeometryInput::Disabled,
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneCollisionShape {
    asset: MeshAsset,
    local: SceneTransform,
}

impl SceneCollisionShape {
    pub fn new(
        shape: &str,
        position: Point3D,
        size: Vector3D,
        angles: [f64; 3],
        mesh: &str,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let angles = angles.map(|value| value as f32);
        if !angles.into_iter().all(f32::is_finite) {
            return None;
        }
        Self::with_rotation(
            shape,
            position,
            size,
            euler_rotation(angles),
            mesh,
            imported,
        )
    }

    pub(super) fn with_rotation(
        shape: &str,
        position: Point3D,
        size: Vector3D,
        rotation: Rotation3<f32>,
        mesh: &str,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let extent = [size.x, size.y, size.z];
        let (asset, scale) = match shape {
            "box" => (MeshAsset::Static(Mesh3D::Box), extent),
            "sphere" => (
                MeshAsset::Static(Mesh3D::Sphere),
                extent.map(|value| value * 0.5),
            ),
            "cylinder" => (
                MeshAsset::Static(Mesh3D::builtin("primitive:cylinder")?),
                extent,
            ),
            "cone" => (
                MeshAsset::Static(Mesh3D::builtin("primitive:cone")?),
                extent,
            ),
            "capsule" => (
                MeshAsset::Static(
                    SceneParametricGeometry {
                        shape: "capsule",
                        radius: Some(size.x * 0.5),
                        height: Some(size.y),
                        ..SceneParametricGeometry::default()
                    }
                    .mesh()?,
                ),
                [1.0, 1.0, size.z / size.x],
            ),
            "mesh" if !mesh.is_empty() => (MeshAsset::resolve(mesh, imported)?, extent),
            _ => return None,
        };
        let (local, _) = SceneTransform::local_with_rotation(
            [position.x, position.y, position.z].map(|value| value as f32),
            scale.map(|value| value as f32),
            [0.0; 3],
            rotation,
        )?;
        Some(Self { asset, local })
    }

    fn from_record(
        row: &RecordValue,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let spec = CollisionShapeSpec::from_record(row)?;
        Self::new(
            spec.shape,
            spec.position,
            spec.size,
            spec.angles,
            spec.mesh,
            imported,
        )
    }
}

pub(crate) struct CollisionShapeSpec<'a> {
    pub shape: &'a str,
    pub position: Point3D,
    pub size: Vector3D,
    pub angles: [f64; 3],
    pub mesh: &'a str,
}

impl<'a> CollisionShapeSpec<'a> {
    pub(crate) fn from_record(row: &'a RecordValue) -> Option<Self> {
        let Value::String(shape) = row.field("shape")? else {
            return None;
        };
        let position = match row.field("position") {
            Some(Value::Point3D(position)) => *position,
            _ => Point3D::default(),
        };
        let size = match row.field("size") {
            Some(Value::Vector3D(size)) => *size,
            _ => Vector3D::new(1.0, 1.0, 1.0),
        };
        let angles = ["yaw", "pitch", "roll"].map(|name| match row.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        });
        let mesh = match row.field("mesh") {
            Some(Value::String(mesh)) => mesh.as_str(),
            _ => "",
        };
        Some(Self {
            shape: shape.as_str(),
            position,
            size,
            angles,
            mesh,
        })
    }
}

#[doc(hidden)]
pub fn prepare_collision_shapes<T: 'static>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    prepare: impl FnMut(&T) -> Option<SceneCollisionShape>,
) -> Option<Arc<[SceneCollisionShape]>> {
    inputs.remember(model);
    let (count, shapes) = model.inspect_rows(0, MAX_NODES, prepare);
    (count > 0).then(|| shapes.into_iter().flatten().collect::<Vec<_>>().into())
}

/// An authored row's local transform and renderable payload.
#[doc(hidden)]
#[derive(Default)]
pub struct SceneNodeDefinition<'a> {
    pub id: String,
    pub parent: String,
    pub parent_node: String,
    pub physics_body: &'a str,
    pub mesh: &'a str,
    pub mesh_asset: Option<&'a crate::MeshAsset3D>,
    pub geometry: Option<SceneGeometryInput<'a>>,
    pub skin_joints: Option<Arc<[SceneSkinJoint]>>,
    pub collision_shapes: Option<Arc<[SceneCollisionShape]>>,
    pub material_variant: &'a str,
    pub instance_of: String,
    pub instance_root: String,
    pub instance_data: Option<[f64; 4]>,
    pub instance_template: bool,
    pub random_instances: Option<SceneRandomInstances>,
    pub instance_table: InstanceTable3D,
    pub instance_start_index: i64,
    pub instance_count_override: i64,
    pub instance_has_transparency: bool,
    pub instance_depth_sorting: bool,
    pub instance_shadow_bounds: Option<[Vector3D; 2]>,
    pub animation: MeshAnimationBlend,
    pub imported_light_overrides: Vec<ImportedLightOverride>,
    pub imported_camera_overrides: Vec<ImportedCameraOverride>,
    pub model_blend: Option<crate::scene3d::ModelBlend>,
    pub morph_weights: &'a [(&'a str, f64)],
    pub position: [f64; 3],
    pub scale: [f64; 3],
    pub angles: [f64; 3],
    pub pivot: [f64; 3],
    pub orientation: Option<Quaternion3D>,
    pub visible: bool,
    pub opacity: f64,
    pub camera: Option<SceneCameraSettings>,
    pub look_at: String,
    pub look_at_point: Option<Point3D>,
    pub camera_up: Option<Vector3D>,
    pub aim_target: &'a str,
    pub aim_point: Option<Point3D>,
    pub aim_up: Option<Vector3D>,
    pub color: Color,
    pub depth_bias: f64,
    pub motion_vector_enabled: bool,
    pub motion_vector_scale: f64,
    pub instancing_lod_range: [f64; 2],
    pub instancing_lod_factor: f64,
    pub material: Option<crate::scene3d::SceneMaterial>,
    pub material_slots: Vec<crate::scene3d::SceneMaterialBinding>,
    pub lightmap: Option<BakedLightmap>,
    pub bake_role: &'a str,
    pub lightmap_resolution: LightmapResolution,
    pub casts_shadow: bool,
    pub receives_shadow: bool,
    pub receives_reflections: bool,
    pub casts_reflections: bool,
    pub layers: u64,
    pub pickable: bool,
    pub collidable: bool,
    pub trigger: bool,
    pub lod_switch: bool,
    pub lod_camera: String,
    pub lod_fade_distance: Option<f64>,
    pub lod_of: String,
    pub lod_max_size: f64,
    pub lod_min_distance: f64,
    pub lod_bias: f64,
    pub camera_lod_bias: f64,
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneNode {
    id: String,
    pub(super) inspection_kind: Option<&'static str>,
    pub(super) inspection: Option<Arc<SceneInspectionDetails>>,
    pub(super) spatial_row_key: Option<crate::RowKey>,
    parent: String,
    parent_node: Option<Box<str>>,
    local: SceneTransform,
    spatial_motion: Option<Box<SpatialMotion>>,
    position: Vector3<f32>,
    pivot: Vector3<f32>,
    rotation: Rotation3<f32>,
    quaternion_rotation: bool,
    aim: Option<Box<aim::NodeAim>>,
    pub(super) path: Option<Box<super::path::ScenePath>>,
    pub(super) follow: Option<Box<super::path::PathFollower>>,
    pub(super) decal: Option<Box<super::decal::Decal>>,
    pub(super) reflection_clip_bias: Option<f32>,
    authored_skin: Option<AuthoredSkin>,
    physics: Option<Arc<BodyAttachment>>,
    world_locked: bool,
    camera: Option<SceneCameraSettings>,
    look_at: String,
    look_at_point: Option<Point3D>,
    camera_up: Option<Vector3D>,
    visible: bool,
    opacity: f32,
    mesh: Option<MeshAsset>,
    geometry_status: GeometryStatus,
    node_catalog: Option<Arc<MeshNodeCatalog>>,
    collision_shapes: Option<Arc<[SceneCollisionShape]>>,
    animation: MeshAnimationBlend,
    imported_light_overrides: Option<Arc<BTreeMap<u32, ImportedLightOverride>>>,
    imported_camera_overrides: Option<Arc<BTreeMap<u32, ImportedCameraOverride>>>,
    model_blend: Option<Arc<crate::scene3d::ModelBlend>>,
    morph_weights: Arc<[(String, f64)]>,
    instance_of: String,
    instance_root: String,
    instance_data: Option<[f32; 4]>,
    instance_template: bool,
    placements: Option<InstancePlacements>,
    imported_instances: InstanceRange,
    instance_has_transparency: bool,
    instance_depth_sorting: bool,
    instance_shadow_bounds: Option<Bounds3D>,
    prototype_row: Option<u32>,
    color: Color,
    depth_bias: f64,
    motion_vector_enabled: bool,
    motion_vector_scale: f64,
    instancing_lod: InstancingLodRange,
    instancing_lod_factor: Option<f64>,
    appearance: Option<Arc<crate::scene3d::mesh::material::SceneAppearance>>,
    lightmap: Option<BakedLightmap>,
    bake_role: BakeRole,
    lightmap_resolution: LightmapResolution,
    casts_shadow: bool,
    receives_shadow: bool,
    receives_reflections: bool,
    casts_reflections: bool,
    layers: u64,
    pickable: bool,
    collidable: bool,
    trigger: bool,
    row: u32,
    lighting_index: u16,
    lod_switch: bool,
    lod_camera: String,
    lod_fade_distance: Option<f64>,
    lod_of: String,
    lod_max_size: f64,
    lod_min_distance: f64,
    lod_bias: f64,
    camera_lod_bias: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum AuthoredSkin {
    Joints(Arc<[SceneSkinJoint]>),
    Palette(JointPalette),
}

#[derive(Clone, Debug, PartialEq)]
struct BodyAttachment {
    id: String,
    offset: SceneTransform,
}

/// Resolve geometry with the same precedence for drawing and local bounds.
pub(super) fn resolve_scene_mesh(
    geometry: Option<SceneGeometryInput<'_>>,
    mesh_asset: Option<&crate::MeshAsset3D>,
    mesh: &str,
    renderables: bool,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Option<(Option<MeshAsset>, GeometryStatus)> {
    let mut status = GeometryStatus::Empty;
    let mesh = match geometry {
        Some(SceneGeometryInput::Disabled) => None,
        Some(SceneGeometryInput::Authored(mesh)) => {
            let mesh = mesh?;
            renderables.then_some(MeshAsset::Static(mesh))
        }
        Some(SceneGeometryInput::Outline(outline)) => {
            status = outline.status;
            outline.mesh.filter(|_| renderables).map(MeshAsset::Static)
        }
        Some(SceneGeometryInput::Parametric(geometry)) if geometry.is_outline() => {
            if renderables {
                let outline = geometry.prepare_geometry(None);
                status = outline.status;
                outline.mesh.map(MeshAsset::Static)
            } else {
                None
            }
        }
        Some(SceneGeometryInput::Parametric(geometry)) if geometry.is_disabled_axis_grid() => None,
        Some(SceneGeometryInput::Parametric(geometry)) if !geometry.shape.is_empty() => {
            if renderables {
                Some(MeshAsset::Static(geometry.mesh()?))
            } else if geometry.is_valid() {
                None
            } else {
                return None;
            }
        }
        _ if let Some(asset) = mesh_asset.and_then(crate::MeshAsset3D::asset) => {
            Some(asset.clone())
        }
        _ if mesh.is_empty() => None,
        _ => Some(MeshAsset::resolve(mesh, imported)?),
    };
    if mesh.is_some() {
        status = GeometryStatus::Ready;
    }
    Some((mesh, status))
}

impl SceneNodeDefinition<'_> {
    pub fn prepare(
        self,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        renderables: bool,
    ) -> Option<SceneNode> {
        let weighted = matches!(
            &self.geometry,
            Some(SceneGeometryInput::Authored(Some(mesh))) if mesh.influences().is_some()
        );
        if self.instance_of.is_empty() && weighted != self.skin_joints.is_some() {
            return None;
        }
        let narrow = |values: [f64; 3]| values.map(|value| value as f32);
        let (local, rotation) = if self.lod_of.is_empty() {
            if let Some(orientation) = self.orientation {
                SceneTransform::local_with_rotation(
                    narrow(self.position),
                    narrow(self.scale),
                    narrow(self.pivot),
                    orientation.rotation_f32(),
                )?
            } else {
                SceneTransform::local(
                    narrow(self.position),
                    narrow(self.scale),
                    narrow(self.angles),
                    narrow(self.pivot),
                )?
            }
        } else {
            // A replacement inherits the primary row's transform and appearance.
            (
                SceneTransform {
                    linear: Matrix3::identity(),
                    origin: Vector3::zeros(),
                    inverse: Matrix3::identity(),
                    reflected: false,
                },
                Rotation3::identity(),
            )
        };
        let (mesh, geometry_status) = if self.instance_of.is_empty() {
            resolve_scene_mesh(
                self.geometry,
                self.mesh_asset,
                self.mesh,
                renderables,
                imported,
            )?
        } else {
            (None, GeometryStatus::Empty)
        };
        let node_catalog = mesh.as_ref().and_then(MeshAsset::shared_node_catalog);
        let imported_light_overrides = node_catalog.as_ref().and_then(|catalog| {
            catalog.resolve_overrides(
                self.imported_light_overrides,
                |edit| &edit.node,
                |node| node.has_light,
            )
        });
        let imported_camera_overrides = node_catalog.as_ref().and_then(|catalog| {
            catalog.resolve_overrides(
                self.imported_camera_overrides,
                |edit| &edit.node,
                |node| node.has_camera,
            )
        });
        let mesh = mesh.map(|asset| asset.select_material_variant(self.material_variant));
        let owns_mesh = self.instance_of.is_empty();
        let appearance = if owns_mesh {
            crate::scene3d::mesh::material::SceneAppearance::new(self.material, self.material_slots)
        } else {
            None
        };
        let morph_weights = if owns_mesh {
            self.morph_weights
                .iter()
                .map(|&(name, weight)| (name.to_owned(), weight))
                .collect()
        } else {
            Arc::from([])
        };
        let physics = if renderables && !self.physics_body.is_empty() && self.lod_of.is_empty() {
            let (offset, _) =
                SceneTransform::local([0.0; 3], narrow(self.scale), [0.0; 3], narrow(self.pivot))?;
            Some(Arc::new(BodyAttachment {
                id: self.physics_body.into(),
                offset,
            }))
        } else {
            None
        };
        let range = InstanceRange::new(self.instance_start_index, self.instance_count_override);
        let placements = InstancePlacements::new(
            self.instance_table,
            self.random_instances,
            range,
            super::MAX_MESH_INSTANCES,
        );
        // A separate table selects outer placements of the entire model.
        let imported_instances = if placements.is_some() {
            InstanceRange::default()
        } else {
            range
        };
        Some(SceneNode {
            id: self.id,
            inspection_kind: None,
            inspection: None,
            spatial_row_key: None,
            spatial_motion: None,
            parent: self.parent,
            parent_node: (!self.parent_node.is_empty()).then(|| self.parent_node.into_boxed_str()),
            mesh,
            geometry_status,
            node_catalog,
            model_blend: self.model_blend.filter(|_| renderables).map(Arc::new),
            collision_shapes: self.collision_shapes,
            instance_of: self.instance_of,
            instance_root: self.instance_root,
            instance_data: self.instance_data.map(|data| {
                data.map(|value| {
                    let value = value as f32;
                    if value.is_finite() { value } else { 0.0 }
                })
            }),
            instance_template: self.instance_template,
            placements,
            imported_instances,
            instance_has_transparency: self.instance_has_transparency,
            instance_depth_sorting: self.instance_depth_sorting,
            instance_shadow_bounds: self.instance_shadow_bounds.and_then(|bounds| {
                let [min, max] = bounds.map(|v| narrow([v.x, v.y, v.z]));
                let bounds = Bounds3D { min, max };
                (bounds.is_finite() && (0..3).all(|axis| min[axis] < max[axis])).then_some(bounds)
            }),
            prototype_row: None,
            animation: self.animation,
            imported_light_overrides,
            imported_camera_overrides,
            morph_weights,
            visible: self.visible,
            opacity: local_scene_opacity(self.opacity),
            local,
            position: Vector3::from(narrow(self.position)),
            pivot: Vector3::from(narrow(self.pivot)),
            rotation,
            quaternion_rotation: self.orientation.is_some(),
            aim: aim::NodeAim::new(self.aim_target, self.aim_point, self.aim_up),
            path: None,
            follow: None,
            decal: None,
            reflection_clip_bias: None,
            authored_skin: self.skin_joints.map(AuthoredSkin::Joints),
            physics,
            world_locked: false,
            camera: self.camera,
            look_at: self.look_at,
            look_at_point: self.look_at_point,
            camera_up: self.camera_up,
            color: self.color,
            depth_bias: if self.depth_bias.is_finite() {
                self.depth_bias
            } else {
                0.0
            },
            motion_vector_enabled: self.motion_vector_enabled,
            motion_vector_scale: self.motion_vector_scale,
            instancing_lod: InstancingLodRange::from_limits(self.instancing_lod_range),
            instancing_lod_factor: (self.instancing_lod_factor.is_finite()
                && self.instancing_lod_factor >= 0.0)
                .then(|| self.instancing_lod_factor.min(1.0)),
            appearance,
            lightmap: self.lightmap,
            bake_role: BakeRole::from_name(self.bake_role),
            lightmap_resolution: self.lightmap_resolution,
            casts_shadow: self.casts_shadow,
            receives_shadow: self.receives_shadow,
            receives_reflections: self.receives_reflections,
            casts_reflections: self.casts_reflections,
            layers: self.layers,
            pickable: self.pickable,
            collidable: self.collidable,
            trigger: self.trigger,
            row: 0,
            lighting_index: 0,
            lod_switch: self.lod_switch,
            lod_camera: self.lod_camera,
            lod_fade_distance: self
                .lod_fade_distance
                .filter(|width| width.is_finite() && *width >= 0.0),
            lod_of: self.lod_of,
            lod_max_size: self.lod_max_size,
            lod_min_distance: self.lod_min_distance,
            lod_bias: lod_bias(self.lod_bias),
            camera_lod_bias: lod_bias(self.camera_lod_bias),
        })
    }
}

fn lod_bias(value: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SharedSampleKey {
    rig: usize,
    clip: Option<usize>,
    time: u32,
    instances: InstanceRange,
    retain_pose: bool,
    orientations: bool,
}

type Samples = HashMap<SharedSampleKey, (Arc<AnimatedMesh>, Arc<SampledMesh>)>;

/// The front map contains the last viewport traversal. A bounded second
/// generation stores exact phases of still-mounted rigs across animation loops.
#[derive(Debug, Default)]
pub(crate) struct SpatialSamples(
    std::cell::RefCell<Samples>,
    std::cell::RefCell<PhaseHistory>,
);

#[derive(Debug, Default)]
struct PhaseHistory {
    rigs: std::collections::HashSet<usize>,
    poses: Samples,
    order: std::collections::VecDeque<SharedSampleKey>,
    placements: usize,
}
impl PhaseHistory {
    // FIFO of immutable phases. A change of the current cast is the
    // only reason to scan old entries. A hot frame looks up just its keys.
    fn rotate(&mut self, last: Samples, current: &Samples) {
        if current.is_empty() {
            *self = Self::default();
            return;
        }
        let rigs: std::collections::HashSet<_> = current.keys().map(|key| key.rig).collect();
        if !self.rigs.is_subset(&rigs) {
            self.poses.retain(|key, (_, sample)| {
                if rigs.contains(&key.rig) {
                    return true;
                }
                self.placements -= sample.placements.len();
                false
            });
            self.order.retain(|key| self.poses.contains_key(key));
        }
        self.rigs = rigs;
        for (key, entry) in last {
            if key.clip.is_none()
                || !self.rigs.contains(&key.rig)
                || entry.1.placements.is_empty()
                || entry.1.placements.len() > 32
                || entry
                    .1
                    .pose
                    .as_ref()
                    .is_some_and(|p| p.matrices.len() > 128)
                || self.poses.contains_key(&key)
            {
                continue;
            }
            self.placements += entry.1.placements.len();
            self.poses.insert(key, entry);
            self.order.push_back(key);
        }
        while self.order.len() > 2048 || self.placements > 8192 {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some((_, sample)) = self.poses.remove(&old) {
                self.placements -= sample.placements.len();
            }
        }
    }
}

#[derive(Debug, Default)]
struct SceneMeshCache {
    previous: Samples,
    history: PhaseHistory,
    // Pin the rig so neither it nor the selected clip can reuse an address
    // during this traversal. Only local-space placements are shared.
    samples: Samples,
    styles: HashMap<(usize, usize, bool), Mesh3D>,
    poses: HashMap<(u32, usize, InstanceRange), SampledMesh>,
    // Cache local poses for the glTF assets referenced by child rows.
    socket_poses: HashMap<(u32, usize), Arc<MeshPose>>,
}

fn styled_mesh(
    styles: &mut HashMap<(usize, usize, bool), Mesh3D>,
    mesh: Mesh3D,
    appearance: Option<&Arc<crate::scene3d::mesh::material::SceneAppearance>>,
    instance_blending: bool,
) -> Mesh3D {
    if appearance.is_none() && !instance_blending {
        return mesh;
    }
    let source = match &mesh {
        Mesh3D::Box => 0,
        Mesh3D::Sphere => 1,
        Mesh3D::Imported(mesh) => Arc::as_ptr(mesh) as usize,
    };
    let style = appearance.map_or(0, |appearance| Arc::as_ptr(appearance) as usize);
    styles
        .entry((source, style, instance_blending))
        .or_insert_with(|| {
            let mesh = mesh.styled(appearance);
            if instance_blending {
                mesh.with_instance_blending()
            } else {
                mesh
            }
        })
        .clone()
}

impl SceneNode {
    fn shadow_bounds_in(&self, mount: MeshMount) -> Option<Arc<[[f32; 3]; 2]>> {
        let root = mount.root.unwrap_or(mount.world);
        let bounds = self.instance_shadow_bounds?.transform(root.rows());
        bounds
            .is_finite()
            .then(|| Arc::new([bounds.min, bounds.max]))
    }
    fn transform_parent(&self) -> &str {
        if self.parent.is_empty() && !self.instance_of.is_empty() {
            &self.instance_root
        } else {
            &self.parent
        }
    }

    fn mounts_asset_attachments(&self) -> bool {
        !self.instance_template && self.instance_of.is_empty()
    }

    fn automatic_levels(&self) -> Vec<LodLevel> {
        match self.mesh.as_ref() {
            Some(MeshAsset::Lods(lods)) => lods
                .levels()
                .iter()
                .map(|level| LodLevel {
                    threshold: LodThreshold::Projected(level.max_size),
                    mesh: lods.replacement(level),
                    posed: OnceLock::new(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn collision_row(
        &mut self,
        mount: MeshMount,
        cache: &mut SceneMeshCache,
        hidden_budget: &mut usize,
    ) -> Option<CollisionRow> {
        if self.instance_template {
            return None;
        }
        let geometry = if let Some(shapes) = self.collision_shapes.take() {
            CollisionRowGeometry::Authored(shapes)
        } else if self.opacity == 0.0 && (self.collidable || self.trigger) && *hidden_budget != 0 {
            // With no authored shapes, the posed render mesh also defines collision.
            let mut node = self.clone();
            node.opacity = 1.0;
            let asset = node.mesh.take()?;
            let mut objects = Vec::new();
            node.append_mesh(
                asset,
                mount,
                Some(&mut objects),
                ImportAttachments::default(),
                cache,
                None,
            );
            objects.truncate(*hidden_budget);
            *hidden_budget -= objects.len();
            CollisionRowGeometry::Resolved(objects)
        } else {
            return None;
        };
        Some(CollisionRow {
            row: self.row,
            id: self.id.clone(),
            world: mount.world,
            root: mount.root,
            placements: self.placements.clone(),
            geometry,
            layers: self.layers,
            collidable: self.collidable,
            trigger: self.trigger,
        })
    }

    fn append_scene(
        mut self,
        (world, mount): (WorldPose, Option<MeshMount>),
        objects: Option<&mut Vec<SceneObject>>,
        lights: Option<(&mut Option<Vec<SceneLight>>, usize)>,
        cameras: Option<(&mut ImportedCameras, bool)>,
        node_frame: Option<&mut Option<Box<AssetNodeFrame>>>,
        (cache, deferred): (&mut SceneMeshCache, Option<&mut Vec<TableBatch>>),
    ) {
        if self.instance_template {
            return;
        }
        let mounts_attachments = self.mounts_asset_attachments();
        if let Some(asset) = self.mesh.take() {
            let nodes = node_frame.and_then(|frame| {
                let catalog = self.node_catalog.take()?;
                let transform = mount?.world;
                *frame = Some(Box::new(AssetNodeFrame {
                    catalog,
                    transform,
                    pose: AssetNodePose::Rest,
                }));
                frame.as_deref_mut()
            });
            let attachments = ImportAttachments {
                nodes,
                rotation: world.rotation,
                lights: lights
                    .filter(|_| {
                        mounts_attachments && asset.has_lights() && world.rotation.is_some()
                    })
                    .map(|(lights, limit)| (lights.get_or_insert_with(Vec::new), limit)),
                cameras: cameras.filter(|_| {
                    mounts_attachments && asset.has_cameras() && world.rotation.is_some()
                }),
            };
            let objects = objects.filter(|_| mount.is_some() && self.opacity > 0.0);
            let mount = mount.unwrap_or_else(|| MeshMount::at(world.transform));
            self.append_mesh(asset, mount, objects, attachments, cache, deferred);
        }
    }

    fn append_mesh(
        self,
        asset: MeshAsset,
        mount: MeshMount,
        objects: Option<&mut Vec<SceneObject>>,
        attachments: ImportAttachments<'_>,
        cache: &mut SceneMeshCache,
        deferred: Option<&mut Vec<TableBatch>>,
    ) {
        let Some(table) = self.placements.clone() else {
            return self.append_mesh_base(asset, mount, objects, attachments, cache);
        };
        let row = self.row;
        let depth_sorting = self.instance_depth_sorting;
        let shadow_bounds = self.shadow_bounds_in(mount);
        let mut template = Vec::new();
        let sample = table.len() != 0
            && objects
                .as_ref()
                .is_some_and(|objects| objects.len() < MAX_NODES);
        self.append_mesh_base(
            asset,
            mount,
            sample.then_some(&mut template),
            attachments,
            cache,
        );
        let Some(objects) = objects.filter(|_| !template.is_empty()) else {
            return;
        };
        let batch = TableBatch {
            template,
            table,
            mount,
            row,
            depth_sorting,
            shadow_bounds,
        };
        if let Some(packets) = deferred {
            packets.push(batch);
        } else {
            Self::expand_table(batch, objects);
        }
    }

    fn expand_table(batch: TableBatch, objects: &mut Vec<SceneObject>) {
        let TableBatch {
            template,
            table,
            mount,
            row,
            depth_sorting,
            shadow_bounds,
        } = batch;
        let root = mount.root.unwrap_or(mount.world);
        let rigid_table = template.len() == 1 && table.len() >= 128;
        let parts: Vec<_> = template
            .into_iter()
            .filter_map(|object| {
                let part = object.relative_to(root)?;
                let direct = part.identity_placement();
                let identity = table_stream::identity(&part, &table, rigid_table && direct, root);
                Some((part, identity, direct))
            })
            .collect();
        if parts.is_empty() {
            return;
        }
        let count = table.len().min((MAX_NODES - objects.len()) / parts.len());
        // Whole-table movement changes only the origin of each immutable
        // placement. Do not multiply linear and inverse matrices for it.
        let translation_only = root.translation_only();
        let deferred = !translation_only && parts[0].1.as_ref().is_some_and(|s| s.parent.is_some());
        let basis_limit = if deferred {
            333_330.0 / root.linear.amax().max(root.inverse.amax())
        } else {
            0.0
        };
        let samples = table.indices().take(count).filter_map(|index| {
            let mut sample = table.sample(index)?;
            if translation_only {
                sample.transform.origin += root.origin;
                sample.transform = sample.transform.checked_origin()?;
            } else if deferred {
                sample.transform = root.place_rigid(sample.transform, basis_limit)?;
            } else {
                sample.transform = root.child(sample.transform)?;
            }
            Some((index as u32, sample))
        });
        let place = |(part, identity, direct): &(SceneObject, Option<_>, bool),
                     (index, sample): (u32, InstancePlacement)| {
            let mut object = if *direct {
                part.clone().at_placement(sample.transform)
            } else {
                part.clone().with_parent_transform(sample.transform)?
            };
            table_stream::stamp(
                &mut object,
                identity,
                row,
                mount.world,
                depth_sorting,
                &shadow_bounds,
                index,
                sample,
            );
            Some(object)
        };
        if let [part] = parts.as_slice() {
            objects.extend(samples.filter_map(|sample| place(part, sample)));
        } else {
            // Keep each part's copies contiguous so the GPU can draw them together.
            let samples: Vec<_> = samples.collect();
            for part in &parts {
                objects.extend(
                    samples
                        .iter()
                        .copied()
                        .filter_map(|sample| place(part, sample)),
                );
            }
        }
    }

    fn append_mesh_base(
        self,
        asset: MeshAsset,
        mount: MeshMount,
        objects: Option<&mut Vec<SceneObject>>,
        attachments: ImportAttachments<'_>,
        cache: &mut SceneMeshCache,
    ) {
        let renderables = objects
            .as_ref()
            .is_some_and(|objects| objects.len() < MAX_NODES);
        if !renderables
            && attachments.lights.is_none()
            && attachments.cameras.is_none()
            && attachments.nodes.is_none()
        {
            return;
        }
        let world = mount.world;
        let instance_blending =
            self.opacity < 1.0 || self.instance_has_transparency && self.placements.is_some();
        let object = |id, mesh: crate::scene3d::Mesh3D, transform| {
            let (mesh, transform) =
                mesh.with_model_blend(self.model_blend.as_deref(), transform, world);
            let moving = mesh.model_blend().is_some();
            let lightmap = self.lightmap.as_ref().filter(|_| {
                !mesh.lightmap_uvs().is_empty()
                    && mesh.skin_geometry().is_none()
                    && mesh.morph_geometry().is_none()
            });
            let mut object = SceneObject::from_transform(id, mesh, transform, self.color)
                .with_depth_bias(self.depth_bias)
                .with_motion_vectors(
                    self.motion_vector_enabled && !moving,
                    self.motion_vector_scale,
                )
                .with_shadows(self.casts_shadow, self.receives_shadow)
                .with_pickable(self.pickable)
                .with_collidable(self.collidable)
                .with_trigger(self.trigger)
                .with_source_row(self.row);
            object.receives_reflections = self.receives_reflections;
            object.opacity = self.opacity;
            object.casts_reflections = self.casts_reflections;
            object.layers = self.layers;
            object.lighting_index = self.lighting_index;
            object.instance_data = self.instance_data;
            object.instancing_lod = self.instancing_lod;
            object.lightmap = lightmap.cloned();
            object.bake_role = self.bake_role;
            object.lightmap_resolution = self.lightmap_resolution;
            object
        };
        match asset {
            MeshAsset::Lods(lods) => {
                self.append_mesh_base(lods.primary().clone(), mount, objects, attachments, cache)
            }
            MeshAsset::Variants(variants) => self.append_mesh_base(
                variants.primary().clone(),
                mount,
                objects,
                attachments,
                cache,
            ),
            MeshAsset::Static(mesh) => {
                if let Some(objects) = objects.filter(|_| renderables) {
                    let mut object = object(
                        self.id,
                        styled_mesh(
                            &mut cache.styles,
                            mesh,
                            self.appearance.as_ref(),
                            instance_blending,
                        ),
                        world,
                    );
                    if let Some(weights) = object
                        .mesh
                        .morph_geometry()
                        .and_then(|geometry| geometry.weights_from_rest(&self.morph_weights))
                    {
                        let Some(posed) = object.with_morph(weights) else {
                            return;
                        };
                        object = posed;
                    }
                    if let Some(AuthoredSkin::Palette(palette)) = self.authored_skin {
                        objects.extend(object.with_skin(palette));
                    } else {
                        objects.push(object);
                    }
                }
            }
            MeshAsset::Animated(rig) => {
                let shadow_bounds = if self.placements.is_none() {
                    self.shadow_bounds_in(mount)
                } else {
                    None
                };
                let retain_pose = attachments.nodes.is_some()
                    || (self.prototype_row.is_some() && self.node_catalog.is_some());
                let key = (
                    self.prototype_row.unwrap_or(self.row),
                    Arc::as_ptr(&rig) as usize,
                );
                let pose = cache.socket_poses.get(&key);
                let sample = |lights, cameras| {
                    let weights: Vec<_> = self
                        .morph_weights
                        .iter()
                        .filter(|_| renderables)
                        .map(|(name, weight)| (name.as_str(), *weight))
                        .collect();
                    let overrides = rig.morph_overrides(&weights);
                    rig.sample(
                        &self.animation,
                        MeshSampleOptions {
                            renderables,
                            retain_pose,
                            pose,
                            overrides: &overrides,
                            lights,
                            cameras,
                            instance_space: mount.instance_space.as_ref(),
                            instance_range: self.imported_instances,
                            light_overrides: self.imported_light_overrides.as_deref(),
                            camera_overrides: self.imported_camera_overrides.as_deref(),
                        },
                    )
                };
                let mut positioned_lights = Vec::new();
                let mut positioned_cameras = Vec::new();
                let collect_lights = attachments
                    .lights
                    .as_ref()
                    .is_some_and(|(lights, limit)| lights.len() < *limit);
                let shared = if renderables
                    && self.prototype_row.is_none()
                    && pose.is_none()
                    && mount.instance_space.is_none()
                    && self.morph_weights.is_empty()
                    && self.imported_camera_overrides.is_none()
                    && self.imported_light_overrides.is_none()
                {
                    rig.shared_sample_key(&self.animation)
                        .map(|(clip, time)| SharedSampleKey {
                            rig: key.1,
                            clip,
                            time,
                            instances: self.imported_instances,
                            retain_pose,
                            orientations: collect_lights || attachments.cameras.is_some(),
                        })
                } else {
                    None
                };
                let lights = collect_lights.then_some(&mut positioned_lights);
                let cameras = attachments
                    .cameras
                    .is_some()
                    .then_some(&mut positioned_cameras);
                let local_sample;
                let sampled: &SampledMesh = if self.prototype_row.is_some() {
                    cache
                        .poses
                        .entry((key.0, key.1, self.imported_instances))
                        .or_insert_with(|| sample(None, None))
                } else if let Some(key) = shared
                    && (cache.samples.len() < 256 || cache.samples.contains_key(&key))
                {
                    &cache
                        .samples
                        .entry(key)
                        .or_insert_with(|| {
                            cache
                                .previous
                                .remove(&key)
                                .or_else(|| cache.history.poses.get(&key).cloned())
                                .unwrap_or_else(|| (rig.clone(), Arc::new(sample(lights, cameras))))
                        })
                        .1
                } else {
                    local_sample = sample(lights, cameras);
                    &local_sample
                };
                if let Some((frame, matrices)) = attachments.nodes.zip(sampled.pose.as_ref()) {
                    frame.pose = AssetNodePose::Animated(matrices.clone());
                }
                if let Some(((lights, limit), rotation)) =
                    attachments.lights.zip(attachments.rotation)
                {
                    let remaining = limit.saturating_sub(lights.len());
                    lights.extend(
                        positioned_lights
                            .into_iter()
                            .filter_map(|mut light| {
                                light.layers = self.layers;
                                light.node_rank = self.lighting_index;
                                light.mounted_on(world.origin, world.linear, rotation)
                            })
                            .take(remaining),
                    );
                }
                if let Some(((cameras, named), rotation)) =
                    attachments.cameras.zip(attachments.rotation)
                {
                    for camera in positioned_cameras {
                        let mut pose = camera.pose;
                        pose.eye = world.origin + world.linear * pose.eye;
                        if !pose.eye.iter().all(|value| value.is_finite()) {
                            continue;
                        }
                        pose.rotation = rotation * pose.rotation;
                        pose.rotation.renormalize();
                        pose.lod_bias = self.camera_lod_bias;
                        pose.layers = self.layers;
                        let entry = CameraEntry {
                            row: self.row,
                            imported_node: Some(camera.source_node),
                            pose,
                        };
                        let selector = named.then(|| {
                            Arc::<str>::from(format!("{}/#{}", self.id, camera.source_node))
                        });
                        cameras.first.get_or_insert_with(|| AutomaticCamera {
                            entry,
                            name: selector.clone(),
                        });
                        if let Some(selector) = selector {
                            let keys = std::iter::once(selector).chain(
                                camera
                                    .name
                                    .map(|name| Arc::<str>::from(format!("{}/{name}", self.id))),
                            );
                            for key in keys {
                                cameras
                                    .named
                                    .entry(key)
                                    .and_modify(|old| *old = None)
                                    .or_insert(Some(entry));
                            }
                        }
                    }
                }
                let Some(objects) = objects else {
                    return;
                };
                for placement in &sampled.placements {
                    if objects.len() == MAX_NODES {
                        break;
                    }
                    if let Some(mut placed) =
                        placed_mesh(&rig, placement, world, |mesh, transform| {
                            let blend = instance_blending
                                || self.instance_has_transparency && placement.source.1.is_some();
                            let mesh = styled_mesh(
                                &mut cache.styles,
                                mesh,
                                self.appearance.as_ref(),
                                blend,
                            );
                            object(self.id.clone(), mesh, transform)
                        })
                    {
                        if let ((node, Some(ordinal)), Some(anchor)) =
                            (placement.source, placement.instance_anchor)
                        {
                            placed.instance_order = Some(InstanceOrder {
                                group: [self.row, node],
                                ordinal,
                                group_origin: (world.origin + world.linear * anchor).into(),
                                origin: placed.transform_rows().map(|row| row[3]),
                                depth_sorting: self.instance_depth_sorting,
                            });
                            placed.instance_shadow_bounds.clone_from(&shadow_bounds);
                        }
                        objects.push(placed);
                    }
                    if objects.len() == MAX_NODES {
                        break;
                    }
                }
            }
        }
    }
}

fn placed_mesh(
    rig: &AnimatedMesh,
    placement: &MeshPlacement,
    world: SceneTransform,
    make_object: impl FnOnce(Mesh3D, SceneTransform) -> SceneObject,
) -> Option<SceneObject> {
    // Uninstanced glTF skins use scene-space joints. The local placement
    // of the skinned mesh is identity, so the actor already has its inverse.
    let transform = if placement.skin.is_some() && placement.transform == Matrix4::identity() {
        world.checked()?
    } else {
        world.mesh_node(&placement.transform)?
    };
    let mesh = rig.meshes().get(placement.mesh)?.clone();
    let mut object = make_object(mesh, transform);
    object.imported_placement = Some(placement.source);
    if let Some(tint) = placement.tint {
        object.color = multiply_instance_tint(object.color, tint);
    }
    object.instance_data = object.instance_data.or(placement.instance_data);
    if let Some(weights) = &placement.morph {
        object = object.with_morph(weights.clone())?;
    }
    if placement.skin.is_some() {
        object = object.with_placement_skin(placement)?;
    }
    Some(object)
}

pub(crate) fn multiply_instance_tint(color: Color, tint: [f32; 4]) -> Color {
    if tint == [1.0; 4] {
        return color;
    }
    let linear = crate::scene3d::lighting::linear_color(color);
    let mut rgba = color.0.to_be_bytes();
    for channel in 0..3 {
        let value = linear[channel] * tint[channel];
        let encoded = if value <= 0.0031308 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        rgba[channel] = (encoded * 255.0).round() as u8;
    }
    rgba[3] = (f32::from(rgba[3]) * tint[3]).round() as u8;
    Color(u32::from_be_bytes(rgba))
}

pub(crate) fn rest_mesh_bounds(asset: &MeshAsset) -> crate::Bounds3D {
    match asset {
        MeshAsset::Lods(lods) => rest_mesh_bounds(lods.primary()),
        MeshAsset::Variants(variants) => rest_mesh_bounds(variants.primary()),
        MeshAsset::Static(mesh) => {
            let (min, max) = mesh.bounds();
            crate::Bounds3D::from_spatial(Some(Bounds3D { min, max }))
        }
        MeshAsset::Animated(rig) => *rig.rest_bounds.get_or_init(|| {
            crate::Bounds3D::from_spatial(
                rest_mesh_objects(asset)
                    .iter()
                    .map(SceneObject::world_bounds)
                    .filter(|bounds| bounds.is_finite())
                    .reduce(Bounds3D::union),
            )
        }),
    }
}

/// Primary geometry in the authored glTF rest pose, using the same node and
/// deformation transforms as a model drawn without an animation clip.
pub(crate) fn rest_mesh_objects(asset: &MeshAsset) -> Vec<SceneObject> {
    let identity = SceneTransform::identity();
    let object = |mesh, transform| {
        SceneObject::from_transform(String::new(), mesh, transform, Color(0xffffffff))
    };
    match asset {
        MeshAsset::Lods(lods) => rest_mesh_objects(lods.primary()),
        MeshAsset::Variants(variants) => rest_mesh_objects(variants.primary()),
        MeshAsset::Static(mesh) => vec![object(mesh.clone(), identity)],
        MeshAsset::Animated(rig) => rig
            .sample(
                &MeshAnimationBlend::default(),
                MeshSampleOptions {
                    renderables: true,
                    retain_pose: false,
                    pose: None,
                    overrides: &[],
                    lights: None,
                    cameras: None,
                    instance_space: None,
                    instance_range: InstanceRange::default(),
                    light_overrides: None,
                    camera_overrides: None,
                },
            )
            .placements
            .into_iter()
            .filter_map(|placement| placed_mesh(rig, &placement, identity, object))
            .collect(),
    }
}

#[derive(Default)]
struct ImportedCameras {
    named: BTreeMap<Arc<str>, Option<CameraEntry>>,
    first: Option<AutomaticCamera>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CameraEntry {
    row: u32,
    pub(super) imported_node: Option<usize>,
    pub(super) pose: CameraNode,
}

#[derive(Clone, Debug, PartialEq)]
struct AutomaticCamera {
    entry: CameraEntry,
    name: Option<Arc<str>>,
}

pub(super) struct SelectedCamera<'a> {
    pub(super) entry: &'a CameraEntry,
    pub(super) name: Option<&'a Arc<str>>,
    pub(super) row: u32,
}

#[derive(Default)]
struct ImportAttachments<'a> {
    nodes: Option<&'a mut AssetNodeFrame>,
    rotation: Option<UnitQuaternion<f32>>,
    lights: Option<(&'a mut Vec<SceneLight>, usize)>,
    cameras: Option<(&'a mut ImportedCameras, bool)>,
}

/// A reusable selection of renderable surfaces for a camera.
#[doc(hidden)]
#[derive(Debug)]
pub struct SceneGeometry {
    stream: OnceLock<retained::Stream>,
    // Only dependency discovery may skip repeated rows. Rendering,
    // picking and collision still see every object in its original order.
    material_inputs: Option<Box<[u32]>>,
    objects: Arc<[SceneObject]>,
    model_blends: Vec<u32>,
    material_probe_rows: Vec<u32>,
    visibility: OnceLock<Option<VisibilityIndex>>,
    bounds: Mutex<VecDeque<(BoundsQuery, crate::Bounds3D)>>,
    instance_addresses: OnceLock<HashMap<[i64; 3], usize>>,
    shared_layers: u64,
    raster_size: f32,
    trigger_layers: OnceLock<u64>,
    collision_debug: Mutex<VecDeque<(u64, crate::PhysicsDebugLines)>>,
    distance_lods: Vec<usize>,
    distance_selections: Mutex<DistanceSelections>,
    visibility_selections: Mutex<VecDeque<(VisibilityFilter, Arc<SceneVisibility>)>>,
    reflection_casters: OnceLock<Option<Arc<SceneVisibility>>>,
    capture_geometry: Mutex<VecDeque<CaptureGeometry>>,
    decal_geometry: Mutex<VecDeque<DecalGeometry>>,
    section_caps: Mutex<
        VecDeque<(
            super::object::section_cap::SectionCap,
            Option<Arc<SceneGeometry>>,
        )>,
    >,
    pub(super) has_section_caps: bool,
    lod_nodes: Option<Arc<LodSceneNodes>>,
    pub lod_objects: usize,
    pub lod_fade: bool,
}

#[derive(Debug)]
struct DecalGeometry {
    jobs: Vec<super::decal::DecalJob>,
    layers: u64,
    geometry: Option<Arc<SceneGeometry>>,
}

#[derive(Debug)]
struct LodSceneNodes {
    coverage: Box<[Option<u8>]>,
    visible: SceneVisibility,
    imported: Mutex<VecDeque<(u64, Arc<[SceneLight]>)>>,
}

impl LodSceneNodes {
    fn new(coverage: impl Into<Box<[Option<u8>]>>) -> Arc<Self> {
        let coverage = coverage.into();
        let excluded = coverage.iter().enumerate().filter_map(|(rank, value)| {
            let included = value.is_some_and(|value| match value {
                0 => true,
                value if value & 128 != 0 => (value & 127) < 32,
                value => value >= 32,
            });
            (!included).then_some(rank)
        });
        let visible = SceneVisibility::excluding(coverage.len(), excluded);
        Arc::new(Self {
            coverage,
            visible,
            imported: Mutex::default(),
        })
    }

    fn imported_lights(&self, sources: &[SceneLight], layers: u64) -> Arc<[SceneLight]> {
        let mut cache = self
            .imported
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, lights)) = cache.iter().find(|(mask, _)| *mask == layers) {
            return lights.clone();
        }
        let lights: Arc<[_]> = sources
            .iter()
            .copied()
            .filter(|light| {
                light.layers & layers != 0 && self.visible.contains(u32::from(light.node_rank))
            })
            .take(MAX_SCENE_LIGHTS)
            .collect();
        cache.truncate(3);
        cache.push_front((layers, lights.clone()));
        lights
    }
}

#[derive(Debug)]
struct CaptureGeometry {
    layers: u64,
    filter: CaptureRenderables,
    material: Option<Arc<CaptureMaterial>>,
    models: CaptureModels,
    geometry: Arc<SceneGeometry>,
}

#[derive(Debug, PartialEq)]
enum VisibilityFilter {
    Layers(u64),
    Models(CaptureModels),
}

#[derive(Debug, PartialEq, Eq)]
struct BoundsQuery {
    layers: u64,
    roots: Option<CaptureRoots>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CaptureRoots {
    rows: Vec<u32>,
    subtrees: Vec<[u16; 2]>,
}

impl CaptureRoots {
    fn normalize(&mut self) {
        self.rows.sort_unstable();
        self.subtrees.sort_unstable();
        // A range ending inside an enclosing range inherits its end, so
        // the last range starting before a rank also covers nested selections.
        let mut end = 0;
        for [_, last] in &mut self.subtrees {
            end = end.max(*last);
            *last = end;
        }
    }

    pub(super) fn contains(&self, object: &SceneObject) -> bool {
        self.contains_node(object.scene_row(), object.lighting_index)
    }

    pub(super) fn contains_node(&self, row: Option<u32>, rank: u16) -> bool {
        if row.is_some_and(|row| self.rows.binary_search(&row).is_ok()) {
            return true;
        }
        let end = self.subtrees.partition_point(|range| range[0] <= rank);
        self.subtrees[..end]
            .last()
            .is_some_and(|range| rank <= range[1])
    }
}

type DistanceSelections = VecDeque<([f32; 3], Arc<SceneVisibility>)>;

#[derive(Default)]
struct GeometrySummary {
    model_blends: Vec<u32>,
    material_probe_rows: Vec<u32>,
    shared_layers: u64,
    raster_size: f32,
    distance_lods: Vec<usize>,
    has_section_caps: bool,
    lod_fade: bool,
}

impl GeometrySummary {
    fn empty() -> Self {
        Self {
            shared_layers: u64::MAX,
            ..Default::default()
        }
    }

    fn include(&mut self, object: &SceneObject, indices: Range<usize>) {
        self.shared_layers &= object.layers;
        self.raster_size = self.raster_size.max(object.mesh.raster_size());
        self.lod_fade |= object.lod_coverage != 0;
        self.has_section_caps |= object.section_source.is_some();
        if object.has_instancing_lod_range() {
            self.distance_lods.extend(indices.clone());
        }
        if object.mesh.model_blend().is_some() {
            self.model_blends.extend(indices.clone().map(|i| i as u32));
        }
        if object.mesh.has_material_probe() {
            self.material_probe_rows.extend(indices.map(|i| i as u32));
        }
    }
}

impl SceneGeometry {
    fn new(objects: Vec<SceneObject>, lod_objects: usize) -> Arc<Self> {
        Self::with_lod_nodes(objects.into(), lod_objects, None)
    }

    fn with_lod_nodes(
        objects: Arc<[SceneObject]>,
        lod_objects: usize,
        lod_nodes: Option<Arc<LodSceneNodes>>,
    ) -> Arc<Self> {
        let mut summary = GeometrySummary::empty();
        for (index, object) in objects.iter().enumerate() {
            summary.include(object, index..index + 1);
        }
        Self::from_summary(objects, lod_objects, lod_nodes, summary, None)
    }

    fn from_summary(
        objects: Arc<[SceneObject]>,
        lod_objects: usize,
        lod_nodes: Option<Arc<LodSceneNodes>>,
        summary: GeometrySummary,
        material_inputs: Option<Box<[u32]>>,
    ) -> Arc<Self> {
        let GeometrySummary {
            model_blends,
            material_probe_rows,
            shared_layers,
            raster_size,
            distance_lods,
            has_section_caps,
            lod_fade,
        } = summary;
        Arc::new(Self {
            objects,
            material_inputs,
            model_blends,
            material_probe_rows,
            visibility: OnceLock::new(),
            stream: OnceLock::new(),
            bounds: Mutex::default(),
            instance_addresses: OnceLock::new(),
            shared_layers,
            raster_size,
            trigger_layers: OnceLock::new(),
            collision_debug: Mutex::default(),
            distance_lods,
            distance_selections: Mutex::default(),
            visibility_selections: Mutex::default(),
            reflection_casters: OnceLock::new(),
            capture_geometry: Mutex::default(),
            section_caps: Mutex::default(),
            decal_geometry: Mutex::default(),
            has_section_caps,
            lod_nodes,
            lod_objects,
            lod_fade,
        })
    }

    fn with_decals(self: Arc<Self>, model: &SceneModel, camera: &SceneCamera) -> Arc<Self> {
        if !model.has_decals() {
            return self;
        }
        let layers = camera.layer_mask();
        let mut jobs = Vec::new();
        model.collect_decals(0, 0, layers, &mut jobs);
        if jobs.is_empty() {
            return self;
        }
        let mut cache = self
            .decal_geometry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = cache
            .iter()
            .find(|entry| entry.layers == layers && entry.jobs == jobs)
        {
            return entry.geometry.clone().unwrap_or_else(|| self.clone());
        }
        let mut decals = Vec::new();
        for job in &jobs {
            job.append(&self, camera, &mut decals);
        }
        let geometry = (!decals.is_empty()).then(|| {
            let mut objects = Vec::with_capacity(self.objects.len() + decals.len());
            objects.extend(self.objects.iter().cloned());
            objects.extend(decals);
            Self::with_lod_nodes(objects.into(), self.lod_objects, self.lod_nodes.clone())
        });
        cache.truncate(2);
        cache.push_front(DecalGeometry {
            jobs,
            layers,
            geometry: geometry.clone(),
        });
        geometry.unwrap_or_else(|| self.clone())
    }

    #[doc(hidden)]
    pub fn with_section_caps(
        self: Arc<Self>,
        camera: &SceneCamera,
        renderables: CaptureRenderables,
    ) -> Arc<Self> {
        use super::object::section_cap::SectionCap;

        if !renderables.includes(false) || self.has_section_caps {
            return self;
        }
        let Some(section) = SectionCap::for_camera(camera) else {
            return self;
        };
        let mut cache = self
            .section_caps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, geometry)) = cache.iter().find(|(key, _)| *key == section) {
            return geometry.clone().unwrap_or_else(|| self.clone());
        }
        let mut budget = 192_000;
        let caps: Vec<_> = self
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| object.section_cap(section, index, &mut budget))
            .collect();
        let geometry = (!caps.is_empty()).then(|| {
            let mut objects = Vec::with_capacity(self.objects.len() + caps.len());
            objects.extend(self.objects.iter().cloned());
            objects.extend(caps);
            Self::with_lod_nodes(objects.into(), self.lod_objects, self.lod_nodes.clone())
        });
        cache.truncate(1);
        cache.push_front((section, geometry.clone()));
        geometry.unwrap_or_else(|| self.clone())
    }

    #[doc(hidden)]
    pub fn raster_size(&self) -> f32 {
        self.raster_size
    }

    pub(super) fn node_visible(&self, rank: u16) -> bool {
        rank == 0
            || self
                .lod_nodes
                .as_ref()
                .is_none_or(|nodes| nodes.visible.contains(u32::from(rank)))
    }

    fn node_coverage(&self, rank: u16) -> Option<u8> {
        if rank == 0 {
            return Some(0);
        }
        self.lod_nodes.as_ref().map_or(Some(0), |nodes| {
            nodes.coverage.get(usize::from(rank)).copied().flatten()
        })
    }

    #[doc(hidden)]
    pub fn allows_table_reuse(&self) -> bool {
        self.distance_lods.is_empty()
            && self.model_blends.is_empty()
            && self.material_probe_rows.is_empty()
            && !self.lod_fade
            && !self.has_section_caps
    }

    pub fn material_probe_rows(&self) -> &[u32] {
        &self.material_probe_rows
    }

    pub fn model_blends(&self) -> &[u32] {
        &self.model_blends
    }

    #[doc(hidden)]
    pub fn for_capture(
        self: Arc<Self>,
        model: &SceneModel,
        layers: u64,
        filter: CaptureRenderables,
        material: Option<&Arc<CaptureMaterial>>,
        models: &CaptureModels,
    ) -> Arc<Self> {
        if material.is_none() && models.is_default() {
            return self;
        }
        let mut captures = self
            .capture_geometry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = captures.iter().position(|entry| {
            entry.layers == layers
                && entry.filter == filter
                && entry.material.as_ref() == material
                && entry.models == *models
        }) && let Some(entry) = captures.remove(index)
        {
            let geometry = entry.geometry.clone();
            captures.push_front(entry);
            return geometry;
        }
        let selected = model.capture_model_filter(models);
        let objects = self
            .objects
            .iter()
            .filter(|object| object.layers & layers != 0 && selected(object))
            .filter_map(|object| {
                if object.projected_decal && material.is_some() {
                    return None;
                }
                let mut selected = object.clone().with_capture_scale(models.scale())?;
                if let Some(material) = material {
                    selected = selected.with_capture_mesh(material.project(&object.mesh, filter)?);
                }
                Some(selected)
            })
            .collect::<Arc<[_]>>();
        let geometry = Self::with_lod_nodes(objects, self.lod_objects, self.lod_nodes.clone());
        captures.truncate(3);
        captures.push_front(CaptureGeometry {
            layers,
            filter,
            material: material.cloned(),
            models: models.clone(),
            geometry: geometry.clone(),
        });
        geometry
    }

    pub fn objects(&self) -> &Arc<[SceneObject]> {
        &self.objects
    }

    pub(crate) fn instance_index(&self, address: [i64; 3]) -> Option<usize> {
        self.instance_addresses
            .get_or_init(|| {
                self.objects
                    .iter()
                    .enumerate()
                    .filter(|(_, object)| {
                        object.section_source.is_none() && !object.projected_decal
                    })
                    .filter_map(|(index, object)| Some((object.instance_address()?, index)))
                    .collect()
            })
            .get(&address)
            .copied()
    }

    pub(crate) fn instance(&self, address: [i64; 3]) -> Instance3D {
        self.instance_index(address)
            .map_or_else(Instance3D::default, |index| {
                Instance3D::from_object(&self.objects[index], address)
            })
    }

    /// True only when a retained geometry is known to contain no imported mesh.
    #[doc(hidden)]
    pub fn known_primitive_stream(&self) -> bool {
        self.stream.get().is_some_and(|stream| stream.imported == 0)
    }

    #[doc(hidden)]
    pub fn stream_revision(&self) -> Option<u64> {
        self.stream.get().map(|s| s.revision)
    }

    /// Only the exact predecessor can consume a differential upload.
    #[doc(hidden)]
    pub fn changed_objects_since(&self, previous: u64) -> Option<&[u32]> {
        let stream = self.stream.get()?;
        (stream.previous == Some(previous)).then_some(&stream.changed)
    }

    #[doc(hidden)]
    pub fn refitted_bvh_nodes(&self) -> usize {
        self.stream.get().map_or(0, |stream| stream.refitted)
    }

    /// Returns the shared mask and number of retested rows, or None for
    /// the count when this view required a full visibility query.
    #[doc(hidden)]
    pub fn retained_visibility(
        &self,
        camera: &SceneCamera,
    ) -> (Arc<SceneVisibility>, Option<usize>) {
        self.visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
            .as_ref()
            .map_or_else(
                || (Arc::new(SceneVisibility::all(self.len())), None),
                |index| index.retained_view(camera),
            )
    }

    pub fn visibility(&self, camera: &SceneCamera) -> SceneVisibility {
        if self.stream.get().is_some() {
            return self.retained_visibility(camera).0.as_ref().clone();
        }
        self.visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
            .as_ref()
            .map_or_else(
                || SceneVisibility::all(self.objects.len()),
                |index| index.visibility(camera),
            )
    }

    pub(crate) fn visit_ray(&self, span: BoundsSegment, mut visit: impl FnMut(usize, f64) -> f64) {
        let index = (self.len() >= INDEX_THRESHOLD)
            .then(|| {
                self.visibility
                    .get_or_init(|| VisibilityIndex::new(&self.objects))
            })
            .and_then(Option::as_ref);
        if let Some(index) = index {
            index.visit_sweep(span, visit);
        } else {
            let mut max = span.max;
            for index in 0..self.len() {
                max = visit(index, max);
            }
        }
    }

    pub(crate) fn visit_nearest(
        &self,
        point: Vector3<f64>,
        mut limit: f64,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        if self.is_empty() {
            return;
        }
        if let Some(bounds) = self
            .visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
        {
            bounds.visit_nearest(point, limit, visit);
        } else {
            for index in 0..self.len() {
                limit = visit(index, limit);
            }
        }
    }

    pub(crate) fn visit_selection(&self, frustum: &Frustum, mut visit: impl FnMut(usize, u16)) {
        if let Some(index) = self
            .visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
        {
            index.visit_selection(frustum, visit);
        } else {
            for (index, object) in self.objects.iter().enumerate() {
                if let Some(planes) = frustum.bounds_planes(object.world_bounds()) {
                    visit(index, planes);
                }
            }
        }
    }

    /// Restrict eligible instances without reallocating the shared instance set.
    #[doc(hidden)]
    pub fn distance_visibility(&self, eye: [f32; 3]) -> Option<Arc<SceneVisibility>> {
        if self.distance_lods.is_empty() {
            return None;
        }
        let mut entries = self
            .distance_selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = entries.iter().position(|(previous, _)| *previous == eye);
        let entry = index
            .and_then(|index| entries.remove(index))
            .unwrap_or_else(|| {
                let excluded = self
                    .distance_lods
                    .iter()
                    .copied()
                    .filter(|&index| !self.objects[index].visible_at_distance(eye));
                let selection = SceneVisibility::excluding(self.len(), excluded);
                let selection = entries
                    .iter()
                    .find(|(_, saved)| **saved == selection)
                    .map_or_else(|| Arc::new(selection), |(_, saved)| saved.clone());
                (eye, selection)
            });
        let visible = (entry.1.visible_count() != self.len()).then(|| entry.1.clone());
        entries.truncate(3);
        entries.push_front(entry);
        visible
    }

    /// A viewport layer filter shares the original instance indices and payloads.
    /// `None` is the fast path when every object is on a matching layer.
    pub fn layer_visibility(&self, layers: u64) -> Option<Arc<SceneVisibility>> {
        if self.is_empty() || self.shared_layers & layers != 0 {
            return None;
        }
        self.cached_visibility(VisibilityFilter::Layers(layers), || {
            SceneVisibility::from_layers(&self.objects, layers)
        })
    }

    /// Keep selected models in the original GPU instance order.
    #[doc(hidden)]
    pub fn model_visibility(
        &self,
        model: &SceneModel,
        models: &CaptureModels,
    ) -> Option<Arc<SceneVisibility>> {
        if self.is_empty() || models.is_default() {
            return None;
        }
        self.cached_visibility(VisibilityFilter::Models(models.clone()), || {
            SceneVisibility::matching(&self.objects, model.capture_model_filter(models))
        })
    }

    fn cached_visibility(
        &self,
        filter: VisibilityFilter,
        prepare: impl FnOnce() -> SceneVisibility,
    ) -> Option<Arc<SceneVisibility>> {
        let mut entries = self
            .visibility_selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = entries.iter().position(|(key, _)| *key == filter);
        let entry = index
            .and_then(|index| entries.remove(index))
            .unwrap_or_else(|| (filter, Arc::new(prepare())));
        let visible = (entry.1.visible_count() != self.len()).then(|| entry.1.clone());
        entries.truncate(3);
        entries.push_front(entry);
        visible
    }

    #[doc(hidden)]
    pub fn reflection_visibility(&self) -> Option<Arc<SceneVisibility>> {
        self.reflection_casters
            .get_or_init(|| {
                let visibility =
                    SceneVisibility::matching(&self.objects, |object| object.casts_reflections);
                (visibility.visible_count() != self.objects.len()).then(|| Arc::new(visibility))
            })
            .clone()
    }
}

impl Deref for SceneGeometry {
    type Target = [SceneObject];

    fn deref(&self) -> &Self::Target {
        &self.objects
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LodThreshold {
    Projected(f64),
    Distance(f64),
}

impl LodThreshold {
    /// Store choices from coarsest to finest in both coordinate systems.
    fn cutoff(self, bias: f64) -> f64 {
        match self {
            Self::Projected(size) => size * bias,
            Self::Distance(distance) => -distance,
        }
    }
}

#[derive(Debug)]
struct LodLevel {
    threshold: LodThreshold,
    mesh: MeshAsset,
    posed: OnceLock<Arc<[SceneObject]>>,
}

impl PartialEq for LodLevel {
    fn eq(&self, other: &Self) -> bool {
        self.threshold == other.threshold && self.mesh == other.mesh
    }
}

#[derive(Debug, PartialEq)]
struct LodGroup {
    range: Range<usize>,
    source: SceneNode,
    mount: MeshMount,
    levels: Vec<LodLevel>,
    fixed_level: Option<usize>,
    morph_error_scale: f64,
    // Maximum single-copy radius, independent of spacing across the table.
    instance_radius: Option<f64>,
    // Derived bounds of the primary posed renderables, independent of the replacement.
    bounds: Bounds3D,
}

// A deferred LOD group still needs the exact CPU bounds for camera
// selection, picking and the non-GPU path. Compute them directly from the
// compact poses without constructing any per-instance SceneObjects.
fn deferred_lod_bounds(batch: &TableBatch) -> Option<(Bounds3D, f64)> {
    let [object] = batch.template.as_slice() else {
        return None;
    };
    let root = batch.mount.root.unwrap_or(batch.mount.world);
    if !root.translation_only() || !object.clone().relative_to(root)?.identity_placement() {
        return None;
    }
    let samples = batch.table.translated_rows(root)?;
    let (min, max) = object.render_bounds();
    let local = Bounds3D { min, max };
    let mut union = None;
    let mut radius = 0.0_f64;
    for i in 0..samples.len() {
        let mut pose = samples[i].transform;
        pose.origin += root.origin;
        let bounds = local.transform(pose.rows());
        radius = radius.max(LodProjection::Orthographic(1.).size(bounds));
        union = Some(union.map_or(bounds, |old: Bounds3D| old.union(bounds)));
    }
    Some((union?, radius))
}

// Automatic simplification preserves the single rigid mesh's transforms, vertex
// attributes and materials. Authored, multi-part, styled and deforming assets
// still require the full pose/replacement path.
fn rigid_table_levels(
    rows: &mut [SceneObject],
    source: &SceneNode,
    levels: &[LodLevel],
    adaptive: bool,
    radius: f64,
    deferred: bool,
) -> Option<f64> {
    let [mesh] = source.mesh.as_ref()?.geometry_meshes() else {
        return None;
    };
    if (!deferred && rows.len() != source.placements.as_ref()?.len())
        || rows
            .iter()
            .any(|o| &o.mesh != mesh || o.skin_palette().is_some() || o.morph_weights().is_some())
    {
        return None;
    }
    let proxies: Arc<[_]> = levels
        .iter()
        .map(|level| {
            let [proxy] = level.mesh.geometry_meshes() else {
                return None;
            };
            Some((level.threshold.cutoff(source.lod_bias), proxy.clone()))
        })
        .collect::<Option<Vec<_>>>()?
        .into();
    if adaptive {
        for o in rows {
            o.instance_lods = Some(proxies.clone());
        }
    }
    Some(radius)
}

impl LodGroup {
    fn uses_distance(&self) -> bool {
        self.levels
            .first()
            .is_some_and(|level| matches!(level.threshold, LodThreshold::Distance(_)))
    }

    fn select(&self, view: &LodView) -> LodChoice {
        use LodChoice::Single;
        if let Some(level) = self.fixed_level {
            return Single(level);
        }
        let bias = self.source.lod_bias * view.bias;
        if bias <= 0.0 {
            return Single(0);
        }
        // Both metrics use a decreasing value as the demand for detail falls.
        let (value, fade, min, max) = if self.uses_distance() {
            let Some(eye) = view.eye else {
                return Single(0);
            };
            let squared_distance = eye
                .into_iter()
                .enumerate()
                .map(|(axis, eye)| {
                    let center =
                        f64::from(self.bounds.min[axis]).midpoint(f64::from(self.bounds.max[axis]));
                    (center - f64::from(eye)).powi(2)
                })
                .sum::<f64>();
            (
                -squared_distance.sqrt() * bias,
                view.distance_fade * bias,
                f64::NEG_INFINITY,
                0.0,
            )
        } else {
            let Some((projection, fade)) = view.projected else {
                return Single(0);
            };
            (
                match (projection, self.instance_radius) {
                    (LodProjection::Orthographic(scale), Some(radius)) => scale * radius,
                    _ => projection.size(self.bounds),
                } * self.morph_error_scale,
                fade,
                0.0,
                f64::INFINITY,
            )
        };
        select_lod(
            value,
            fade,
            [min, max],
            self.levels.iter().map(|level| level.threshold.cutoff(bias)),
        )
    }

    fn replacement(&self, selection: usize) -> Option<&[SceneObject]> {
        let level = self.levels.get(selection.checked_sub(1)?)?;
        let posed = level.posed.get_or_init(|| {
            let mut objects = Vec::new();
            self.source.clone().append_mesh(
                level.mesh.clone(),
                self.mount,
                Some(&mut objects),
                ImportAttachments::default(),
                &mut SceneMeshCache::default(),
                None,
            );
            objects.into()
        });
        (!posed.is_empty()).then_some(posed)
    }
}

/// Thresholds run from coarsest to finest. Level zero is the primary.
fn select_lod(
    value: f64,
    fade: f64,
    [min, max]: [f64; 2],
    thresholds: impl Iterator<Item = f64>,
) -> LodChoice {
    use LodChoice::Single;
    if !value.is_finite() {
        return Single(0);
    }
    let mut thresholds = thresholds.enumerate().peekable();
    let mut previous = min;
    while let Some((index, threshold)) = thresholds.next() {
        let coarse = index + 1;
        if fade > 0.0 && threshold.is_finite() {
            let next = thresholds.peek();
            let gap = next.map_or(max, |&(_, value)| value) - threshold;
            let half = 0.5 * fade.min(threshold - previous).min(gap);
            if half > 0.0 && (value - threshold).abs() < half {
                let coarse_steps =
                    ((0.5 + (threshold - value) / (2.0 * half)) * 64.0).round() as u8;
                let fine = next.map_or(0, |_| coarse + 1);
                return match coarse_steps {
                    0 => Single(fine),
                    64 => Single(coarse),
                    _ => LodChoice::Blend {
                        fine,
                        coarse,
                        coarse_steps,
                    },
                };
            }
        }
        if value <= threshold {
            return Single(coarse);
        }
        previous = threshold;
    }
    Single(0)
}

/// Tracks the mesh resources of one prepared scene across preload frames.
#[doc(hidden)]
#[derive(Default)]
pub struct ScenePreloadCursor {
    primary: usize,
    group: usize,
    level: usize,
    row: usize,
}

#[doc(hidden)]
pub enum ScenePreloadStep<'a> {
    Mesh(&'a Mesh3D),
    Skipped,
    Deferred,
}

impl ScenePreloadCursor {
    pub fn pending(&self, model: &SceneModel) -> bool {
        model.preload_object(self.primary).is_some() || self.lod_group(model).is_some()
    }

    fn lod_group<'a>(&self, model: &'a SceneModel) -> Option<&'a LodGroup> {
        match model.composition() {
            Some(parts) => parts.lod_group(self.group),
            None => model.lod_groups.get(self.group),
        }
    }

    pub fn advance<'a>(
        &mut self,
        model: &'a SceneModel,
        new_lod_poses: &mut usize,
    ) -> Option<ScenePreloadStep<'a>> {
        if let Some(object) = model.preload_object(self.primary) {
            self.primary += 1;
            return Some(ScenePreloadStep::Mesh(&object.mesh));
        }

        let group = self.lod_group(model)?;
        let selection = group.fixed_level.unwrap_or(self.level + 1);
        let Some(level) = selection
            .checked_sub(1)
            .and_then(|index| group.levels.get(index))
        else {
            self.group += 1;
            return Some(ScenePreloadStep::Skipped);
        };
        if level.posed.get().is_none() {
            if *new_lod_poses == 0 {
                return Some(ScenePreloadStep::Deferred);
            }
            *new_lod_poses -= 1;
        }

        // Use the same posed objects as drawing so the replacement's
        // deformation and per-slot material bindings share their GPU keys.
        let objects = group.replacement(selection).unwrap_or_default();
        let mesh = objects.get(self.row).map(|object| &object.mesh);
        self.row += 1;
        if self.row >= objects.len() {
            self.row = 0;
            self.level += 1;
            if group.fixed_level.is_some() || self.level == group.levels.len() {
                self.group += 1;
                self.level = 0;
            }
        }
        Some(mesh.map_or(ScenePreloadStep::Skipped, ScenePreloadStep::Mesh))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LodChoice {
    Single(usize),
    Blend {
        fine: usize,
        coarse: usize,
        coarse_steps: u8,
    },
}

impl LodChoice {
    fn dominant(self) -> usize {
        match self {
            Self::Single(level) => level,
            Self::Blend {
                fine,
                coarse,
                coarse_steps,
            } => {
                if coarse_steps >= 32 {
                    coarse
                } else {
                    fine
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LodView {
    projected: Option<(LodProjection, f64)>,
    eye: Option<[f32; 3]>,
    distance_fade: f64,
    allow_subtree_fade: bool,
    bias: f64,
    subtree_bias: f64,
}

/// Optional cross-fade widths for screen-size and world-distance LOD.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneLodFade {
    pub pixels: f64,
    pub distance: f64,
}

impl SceneLodFade {
    pub fn from_node(node: &crate::Node) -> Self {
        Self {
            pixels: f64::from(node.length("lod-fade-width").unwrap_or_default()),
            distance: node.number("lod-fade-distance").unwrap_or_default(),
        }
    }
}

impl From<f64> for SceneLodFade {
    fn from(pixels: f64) -> Self {
        Self {
            pixels,
            distance: 0.0,
        }
    }
}

#[derive(Debug, Default)]
struct ViewSelections {
    views: VecDeque<CachedLodView>,
    variants: VecDeque<(Vec<LodChoice>, Arc<SceneGeometry>)>,
}

#[derive(Debug)]
struct CachedLodView {
    view: LodView,
    // The same prepared part may be shared by different composed camera rigs.
    references: Option<Weak<ExternalLodCameras>>,
    geometry: Weak<SceneGeometry>,
}

impl ViewSelections {
    fn view(
        &mut self,
        view: &LodView,
        references: Option<&Arc<ExternalLodCameras>>,
    ) -> Option<Arc<SceneGeometry>> {
        let index = self.views.iter().position(|cached| {
            cached.view == *view
                && cached.references.as_ref().map(Weak::as_ptr) == references.map(Arc::as_ptr)
        })?;
        let entry = self.views.remove(index)?;
        let geometry = entry.geometry.upgrade()?;
        self.views.push_front(entry);
        if let Some(index) = self
            .variants
            .iter()
            .position(|(_, old)| Arc::ptr_eq(old, &geometry))
            && let Some(entry) = self.variants.remove(index)
        {
            self.variants.push_front(entry);
        }
        Some(geometry)
    }

    fn remember_view(
        &mut self,
        view: LodView,
        references: Option<&Arc<ExternalLodCameras>>,
        geometry: &Arc<SceneGeometry>,
    ) {
        // Views also reference the primary mesh. Their weak pointers do not
        // extend the existing budget of four retained alternate geometries.
        self.views.truncate(7);
        self.views.push_front(CachedLodView {
            view,
            references: references.map(Arc::downgrade),
            geometry: Arc::downgrade(geometry),
        });
    }
}

#[derive(Debug)]
enum SceneLodSelection {
    Primary,
    Fixed(OnceLock<Arc<SceneGeometry>>),
    Adaptive {
        cache: Mutex<ViewSelections>,
        uses_projected: bool,
        mesh_uses_distance: bool,
    },
}

impl SceneLodSelection {
    fn for_groups(groups: &[LodGroup], has_subtree_lods: bool) -> Self {
        let mut uses_projected = false;
        let mut mesh_uses_distance = false;
        for group in groups.iter().filter(|group| group.fixed_level.is_none()) {
            if group.uses_distance() {
                mesh_uses_distance = true;
            } else {
                uses_projected = true;
            }
        }
        if uses_projected || mesh_uses_distance || has_subtree_lods {
            Self::Adaptive {
                cache: Mutex::default(),
                uses_projected,
                mesh_uses_distance,
            }
        } else if groups.iter().any(|group| group.fixed_level != Some(0)) {
            Self::Fixed(OnceLock::new())
        } else {
            Self::Primary
        }
    }
}

#[derive(Debug, PartialEq)]
struct CollisionRow {
    row: u32,
    id: String,
    world: SceneTransform,
    root: Option<SceneTransform>,
    placements: Option<InstancePlacements>,
    geometry: CollisionRowGeometry,
    layers: u64,
    collidable: bool,
    trigger: bool,
}

#[derive(Debug, PartialEq)]
enum CollisionRowGeometry {
    Authored(Arc<[SceneCollisionShape]>),
    Resolved(Vec<SceneObject>),
}

impl CollisionRow {
    fn append(&self, colliders: &mut Vec<SceneObject>) {
        if !self.collidable && !self.trigger {
            return;
        }
        let shapes = match &self.geometry {
            CollisionRowGeometry::Authored(shapes) => shapes,
            CollisionRowGeometry::Resolved(objects) => {
                colliders.extend(
                    objects
                        .iter()
                        .take(MAX_NODES.saturating_sub(colliders.len()))
                        .cloned(),
                );
                return;
            }
        };
        let Some(table) = &self.placements else {
            return self.append_shapes(shapes, self.world, None, colliders);
        };
        let root = self.root.unwrap_or(self.world);
        let Some(relative) = self.world.relative_to(root) else {
            return;
        };
        for index in table.indices() {
            if colliders.len() >= MAX_NODES {
                break;
            }
            if let Some(world) = table
                .transform(index)
                .and_then(|placement| root.child(placement))
                .and_then(|placement| placement.child(relative))
            {
                self.append_shapes(shapes, world, Some(index as u32), colliders);
            }
        }
    }

    fn append_shapes(
        &self,
        shapes: &[SceneCollisionShape],
        mounted: SceneTransform,
        index: Option<u32>,
        colliders: &mut Vec<SceneObject>,
    ) {
        for shape in shapes {
            if colliders.len() >= MAX_NODES {
                break;
            }
            let Some(world) = mounted.child(shape.local) else {
                continue;
            };
            if let MeshAsset::Static(mesh) = &shape.asset {
                colliders.extend(self.collision_object(
                    SceneObject::from_transform(
                        String::new(),
                        mesh.clone(),
                        world,
                        Color(0xffffffff),
                    ),
                    index,
                ));
            } else {
                let remaining = MAX_NODES - colliders.len();
                colliders.extend(
                    rest_mesh_objects(&shape.asset)
                        .into_iter()
                        .filter_map(|mesh| {
                            self.collision_object(mesh.with_parent_transform(world)?, index)
                        })
                        .take(remaining),
                );
            }
        }
    }

    fn collision_object(&self, object: SceneObject, index: Option<u32>) -> Option<SceneObject> {
        let mut object = object
            .with_pickable(false)
            .with_collidable(self.collidable)
            .with_trigger(self.trigger)
            .with_source_row(self.row);
        // Open triangle surfaces cannot describe the interior of a trigger.
        if self.trigger && !object.is_trigger() {
            return None;
        }
        object.id.clone_from(&self.id);
        object.layers = self.layers;
        if let Some(index) = index {
            object.imported_placement = Some((NO_MESH_NODE, Some(index)));
        }
        Some(object)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[doc(hidden)]
pub enum ScenePreparation {
    Geometry,
    Fragment,
    Mountable,
}

#[derive(Clone, Debug, PartialEq)]
struct PlacementSource {
    nodes: Arc<[SceneNode]>,
    physics: Option<Arc<PhysicsDeclarations>>,
    transform: SceneTransform,
    rotation: Rotation3<f32>,
    appearance: BranchAppearance,
    authored_keys: Vec<Arc<str>>,
}

impl PlacementSource {
    fn authored(nodes: Arc<[SceneNode]>) -> Self {
        Self {
            nodes,
            physics: None,
            transform: SceneTransform::identity(),
            rotation: Rotation3::identity(),
            appearance: BranchAppearance::default(),
            authored_keys: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScenePlacement {
    transform: SceneTransform,
    rotation: Rotation3<f32>,
    appearance: BranchAppearance,
}

impl ScenePlacement {
    fn new(transform: SceneTransform, rotation: Rotation3<f32>) -> Self {
        Self {
            transform,
            rotation,
            appearance: BranchAppearance::default(),
        }
    }

    fn identity() -> Self {
        Self::new(SceneTransform::identity(), Rotation3::identity())
    }

    fn then_child(self, transform: SceneTransform, rotation: Rotation3<f32>) -> Option<Self> {
        Some(Self {
            transform: self.transform.child(transform)?,
            rotation: self.rotation * rotation,
            ..self
        })
    }

    fn at(scene: &SceneModel, frame: &NodeFrame) -> Self {
        Self {
            transform: frame.transform(),
            rotation: scene
                .node_rotation(frame)
                .cast::<f32>()
                .to_rotation_matrix(),
            appearance: BranchAppearance {
                opacity: frame.opacity,
                visible: frame.visible,
            },
        }
    }

    fn between(before: LocatedFrame<'_>, after: LocatedFrame<'_>) -> Option<Self> {
        let (old_scene, old, _) = before;
        let (new_scene, new, _) = after;
        let before = old.transform();
        let after = new.transform();
        let old_rotation = old_scene.node_rotation(old);
        let new_rotation = new_scene.node_rotation(new);
        if before == after && old_rotation == new_rotation && old.opacity == new.opacity {
            return None;
        }
        Some(Self {
            transform: if before == after {
                SceneTransform::identity()
            } else {
                after.displacement_from(before)?
            },
            rotation: if old_rotation == new_rotation {
                Rotation3::identity()
            } else {
                (new_rotation * old_rotation.inverse())
                    .cast::<f32>()
                    .to_rotation_matrix()
            },
            appearance: BranchAppearance {
                opacity: new.opacity.difference_from(old.opacity),
                visible: true,
            },
        })
    }
}

/// Transform applied to the root nodes owned by a Loader3D.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLoaderTransform {
    pub position: Point3D,
    pub orientation: Quaternion3D,
    pub scale: Vector3D,
    pub pivot: Point3D,
}

impl Default for SceneLoaderTransform {
    fn default() -> Self {
        Self {
            position: Point3D::default(),
            orientation: Quaternion3D::IDENTITY,
            scale: Vector3D::new(1.0, 1.0, 1.0),
            pivot: Point3D::default(),
        }
    }
}

/// The parent state of a loaded or repeated scene.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneMountPlacement {
    pub transform: SceneLoaderTransform,
    pub opacity: f64,
    pub visible: bool,
}

impl Default for SceneMountPlacement {
    fn default() -> Self {
        Self::from(SceneLoaderTransform::default())
    }
}

impl From<SceneLoaderTransform> for SceneMountPlacement {
    fn from(transform: SceneLoaderTransform) -> Self {
        Self {
            transform,
            opacity: 1.0,
            visible: true,
        }
    }
}

impl SceneMountPlacement {
    fn resolve(self) -> Option<ScenePlacement> {
        let pose = self.transform;
        let (transform, rotation) = SceneTransform::local_with_rotation(
            pose.position.narrow()?,
            [
                pose.scale.x as f32,
                pose.scale.y as f32,
                pose.scale.z as f32,
            ],
            pose.pivot.narrow()?,
            pose.orientation.rotation_f32(),
        )?;
        Some(ScenePlacement {
            transform,
            rotation,
            appearance: BranchAppearance {
                opacity: WorldOpacity::local(local_scene_opacity(self.opacity)),
                visible: self.visible,
            },
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct SceneLoaderCache {
    source: Weak<SceneModel>,
    placement: Option<(Option<ScenePlacement>, Arc<SceneModel>)>,
    physics_owners: BTreeMap<LoadedPhysicsKey, MountedItemId>,
    meshes: SceneMeshCache,
}

impl SceneLoaderCache {
    pub fn project(
        &mut self,
        scene: &Arc<SceneModel>,
        mount: u64,
        placement: SceneMountPlacement,
    ) -> Arc<SceneModel> {
        let placement = placement.resolve();
        if self.source.as_ptr() == Arc::as_ptr(scene) {
            if let Some((old, projected)) = &self.placement
                && *old == placement
            {
                return projected.clone();
            }
        } else {
            self.source = Arc::downgrade(scene);
            self.meshes = SceneMeshCache::default();
        }
        let projected = placement
            .and_then(|placement| {
                let namespace: Arc<str> = format!("loader-{mount:x}").into();
                scene.place_loaded_scene(
                    (&namespace, &namespace, None),
                    placement,
                    &mut self.meshes,
                    Some(&mut self.physics_owners),
                )
            })
            .unwrap_or_default();
        if !self.physics_owners.is_empty() {
            let mut active = BTreeSet::new();
            projected.visit_loaded_physics(&mut |loaded| {
                active.insert(loaded.owner);
            });
            self.physics_owners
                .retain(|_, owner| active.contains(owner));
        }
        self.placement = Some((placement, projected.clone()));
        projected
    }
}

struct SceneAttachment {
    key: Arc<str>,
    authored: bool,
    parent: String,
    row: u32,
    base: Weak<SceneModel>,
    child: Weak<SceneModel>,
    pose: Option<ScenePlacement>,
    placed: Option<Arc<SceneModel>>,
    combined: Option<Arc<SceneModel>>,
    meshes: SceneMeshCache,
    physics_owners: BTreeMap<LoadedPhysicsKey, MountedItemId>,
}

#[derive(Default)]
pub(crate) struct SceneAttachmentCache {
    entries: VecDeque<SceneAttachment>,
}

impl SceneAttachmentCache {
    pub(super) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub(super) fn attach(
        &mut self,
        base: &Arc<SceneModel>,
        parent: &str,
        child: &Arc<SceneModel>,
        key: &str,
        active: bool,
    ) -> Arc<SceneModel> {
        if !active {
            return base.clone();
        }
        let Some(row) = base
            .named_row(parent)
            .and_then(|row| u32::try_from(row).ok())
        else {
            return base.clone();
        };
        self.attach_at_row(base, row, child, key, true)
    }

    pub(super) fn attach_at_row(
        &mut self,
        base: &Arc<SceneModel>,
        row: u32,
        child: &Arc<SceneModel>,
        key: &str,
        authored: bool,
    ) -> Arc<SceneModel> {
        if key.is_empty() || key.len() > 256 || child.source_rows == 0 {
            return base.clone();
        }
        let Some((scene, frame, _)) = base.frame_at_row(row).filter(|(_, frame, _)| frame.visible)
        else {
            return base.clone();
        };
        let parent = base.node_reference(i64::from(row));
        let index = self.entries.iter().position(|entry| {
            entry.key.as_ref() == key
                && entry.authored == authored
                && entry.parent == parent
                && (!parent.is_empty()
                    || (entry.row == row && entry.base.as_ptr() == Arc::as_ptr(base)))
        });
        let mut entry = index
            .and_then(|index| self.entries.remove(index))
            .unwrap_or_else(|| SceneAttachment {
                key: key.into(),
                authored,
                parent,
                row,
                base: Weak::new(),
                child: Weak::new(),
                pose: None,
                placed: None,
                combined: None,
                meshes: SceneMeshCache::default(),
                physics_owners: BTreeMap::new(),
            });
        let source_changed = entry.child.as_ptr() != Arc::as_ptr(child);
        let pose = ScenePlacement::at(scene, frame);
        if source_changed || entry.pose != Some(pose) {
            if source_changed {
                entry.child = Arc::downgrade(child);
                entry.meshes = SceneMeshCache::default();
            }
            entry.pose = Some(pose);
            let namespace = scene_placement_namespace(&entry.key);
            entry.placed = child.place_loaded_scene(
                (&namespace, &namespace, authored.then_some(&namespace)),
                pose,
                &mut entry.meshes,
                Some(&mut entry.physics_owners),
            );
            let mut active = BTreeSet::new();
            if let Some(placed) = &entry.placed {
                placed.visit_loaded_physics(&mut |loaded| {
                    active.insert(loaded.owner);
                });
            }
            entry
                .physics_owners
                .retain(|_, owner| active.contains(owner));
            entry.combined = None;
        }
        if entry.base.as_ptr() != Arc::as_ptr(base) || entry.row != row || entry.combined.is_none()
        {
            entry.row = row;
            entry.base = Arc::downgrade(base);
            entry.combined = entry.placed.as_ref().map(|placed| {
                SceneModel::from_parts_with_parents([
                    (base.clone(), None),
                    (placed.clone(), Some(row)),
                ])
            });
        }
        let result = entry.combined.clone().unwrap_or_else(|| base.clone());
        self.entries.push_front(entry);
        // A published scene keeps its placement and solver owners. Bound the
        // history of idle results separately from currently used attachments.
        let mut idle = 0;
        self.entries.retain(|entry| {
            if entry
                .combined
                .as_ref()
                .is_some_and(|scene| Arc::strong_count(scene) > 1)
            {
                true
            } else {
                idle += 1;
                idle <= 6
            }
        });
        result
    }
}

/// Renderables and named camera poses resolved from the same authored rows.
#[derive(Debug)]
pub struct SceneModel {
    geometry: ModelGeometry,
    pub(super) scene_particle_surfaces: crate::scene3d::particles::surface::SceneSurfaceCache,
    collision_rows: Vec<CollisionRow>,
    collision_geometry: OnceLock<Arc<SceneGeometry>>,
    cameras: BTreeMap<Arc<str>, CameraEntry>,
    first_camera: Option<AutomaticCamera>,
    imported_lights: Option<Arc<[SceneLight]>>,
    frames: HashMap<String, NodeFrame>,
    spatial_panels: Box<[(u32, MountedItemId)]>,
    model_bounds_targets: Option<Arc<[(ModelBoundsTarget, crate::Bounds3D)]>>,
    lod_groups: Vec<LodGroup>,
    subtree_lods: Option<Box<SubtreeLods>>,
    lod_selection: SceneLodSelection,
    physics: Option<Box<PhysicsScene>>,
    loaded_physics: Option<Box<LoadedPhysics>>,
    spatial_particles: Option<Arc<[SpatialParticleSystem]>>,
    spatial_lights: Option<Arc<[SpatialLight]>>,
    spatial_reflections: Option<Arc<[ReflectionProbe]>>,
    spatial_fog: Option<Arc<[FogVolume3D]>>,
    decals: Option<Arc<[super::decal::PlacedDecal]>>,
    spatial_sections: Option<Arc<[super::section::SpatialSectionPlane]>>,
    source_rows: u32,
    row_keys: Arc<[Option<crate::RowKey>]>,
    node_namespace: Arc<str>,
    fragment: Option<Arc<[SceneNode]>>,
    placement_source: Option<Box<PlacementSource>>,
    scope_span: u16,
}

/// One immutable source mesh and a shared local table. In particular, a
/// changing parent pose does not allocate a world-space object per instance
/// when the model is subsequently composed into another viewport.
#[derive(Clone, Debug, PartialEq)]
struct TableBatch {
    template: Vec<SceneObject>,
    table: InstancePlacements,
    mount: MeshMount,
    row: u32,
    depth_sorting: bool,
    shadow_bounds: Option<Arc<[[f32; 3]; 2]>>,
}

#[derive(Debug)]
struct TableScene {
    projected: OnceLock<Option<Arc<TableProjection>>>,
    batches: Vec<TableBatch>,
    expanded: OnceLock<Arc<SceneGeometry>>,
}
impl TableScene {
    fn capacity(&self) -> usize {
        self.batches
            .iter()
            .map(|batch| batch.table.len() * batch.template.len())
            .sum::<usize>()
            .min(MAX_NODES)
    }
    fn append_to(&self, objects: &mut Vec<SceneObject>, rows: u32, scopes: u16) {
        for batch in &self.batches {
            if objects.len() >= MAX_NODES {
                break;
            }
            let mut batch = batch.clone();
            batch.row += rows;
            for object in &mut batch.template {
                object.relocate(rows, scopes);
            }
            SceneNode::expand_table(batch, objects);
        }
    }
    fn geometry(&self) -> &Arc<SceneGeometry> {
        self.expanded.get_or_init(|| {
            if let Some(geometry) = table_stream::Expansion::tables(self) {
                return geometry;
            }
            let mut objects = Vec::with_capacity(self.capacity());
            self.append_to(&mut objects, 0, 0);
            SceneGeometry::new(objects, 0)
        })
    }
}

#[derive(Debug)]
enum ModelGeometry {
    Prepared(Arc<SceneGeometry>),
    Tables(TableScene),
    Composed(Box<SceneComposition>),
}

#[derive(Debug)]
struct PhysicsScene {
    nodes: Vec<SceneNode>,
    bindings: Vec<usize>,
    cache: Mutex<PhysicsSceneCache>,
}

#[derive(Debug, Default)]
struct PhysicsSceneCache {
    projection: Option<PhysicsProjection>,
    meshes: SceneMeshCache,
}

#[derive(Debug)]
struct PhysicsProjection {
    poses: Vec<Option<RigidPose>>,
    model: Arc<SceneModel>,
}

impl PartialEq for SceneModel {
    fn eq(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        match (self.composition(), other.composition()) {
            (None, None) => {}
            (left, right) => return left == right,
        }
        self.source_rows == other.source_rows
            && self.node_namespace == other.node_namespace
            && self.fragment == other.fragment
            && self.placement_source == other.placement_source
            && (self.placement_source.is_none() || self.row_keys == other.row_keys)
            && self.placement_source == other.placement_source
            && self.loaded_physics == other.loaded_physics
            && self.model_bounds_targets == other.model_bounds_targets
            && self.spatial_particles == other.spatial_particles
            && self.spatial_lights == other.spatial_lights
            && self.spatial_reflections == other.spatial_reflections
            && self.spatial_fog == other.spatial_fog
            && self.decals == other.decals
            && self.spatial_sections == other.spatial_sections
            && self.scope_span == other.scope_span
            && self.frames == other.frames
            && (matches!((&self.geometry,&other.geometry),(ModelGeometry::Tables(a),ModelGeometry::Tables(b)) if a.batches==b.batches)
                || self.source_geometry().objects() == other.source_geometry().objects())
            && self.subtree_lods == other.subtree_lods
            && self.collision_rows == other.collision_rows
            && self.cameras == other.cameras
            && self.first_camera == other.first_camera
            && self.imported_lights == other.imported_lights
            && self.lod_groups == other.lod_groups
            && self.physics.as_ref().map(|scene| &scene.nodes)
                == other.physics.as_ref().map(|scene| &scene.nodes)
    }
}

#[derive(Debug)]
enum AssetNodePose {
    Rest,
    Animated(Arc<MeshPose>),
}

#[derive(Debug)]
struct AssetNodeFrame {
    catalog: Arc<MeshNodeCatalog>,
    transform: SceneTransform,
    pose: AssetNodePose,
}

impl PartialEq for AssetNodeFrame {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.catalog, &other.catalog)
            && self.transform == other.transform
            && match (&self.pose, &other.pose) {
                (AssetNodePose::Rest, AssetNodePose::Rest) => true,
                (AssetNodePose::Animated(a), AssetNodePose::Animated(b)) => {
                    Arc::ptr_eq(a, b) || a.matrices == b.matrices
                }
                _ => false,
            }
    }
}

impl AssetNodeFrame {
    fn node_matrix(&self, ordinal: usize) -> Option<Matrix4<f32>> {
        match &self.pose {
            AssetNodePose::Rest => Some(self.catalog.entries().get(ordinal)?.rest_matrix()),
            // Import uses the same traversal for the catalog and the animation rig.
            AssetNodePose::Animated(pose) => pose.matrices.get(ordinal).copied().flatten(),
        }
    }

    fn world_axes(&self, ordinal: usize) -> Option<(Vector3<f32>, Matrix3<f32>)> {
        let matrix = self.node_matrix(ordinal)?;
        let origin =
            self.transform.origin + self.transform.linear * matrix.fixed_view::<3, 1>(0, 3);
        let linear = self.transform.linear * matrix.fixed_view::<3, 3>(0, 0);
        origin
            .iter()
            .chain(linear.iter())
            .all(|value| value.is_finite())
            .then_some((origin, linear))
    }

    fn pose_node(&self, node: MeshNode3D) -> Option<MeshNode3D> {
        let ordinal = self.catalog.ordinal(node.source_index)?;
        let (origin, linear) = self.world_axes(ordinal)?;
        Some(node.with_frame(origin, linear))
    }
}

pub(super) struct SceneEditFrame {
    pub pivot: Vector3<f32>,
    pub parent: Matrix3<f32>,
    pub local: Matrix3<f32>,
    pub rotation: Rotation3<f32>,
    pub quaternion_rotation: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) struct NodeFrame {
    row: u32,
    pub origin: Vector3<f32>,
    pub linear: Matrix3<f32>,
    inverse: Matrix3<f32>,
    rotation: Rotation3<f32>,
    rotation_parent: String,
    pivot: Vector3<f32>,
    quaternion_rotation: bool,
    translation_editable: bool,
    visible: bool,
    opacity: WorldOpacity,
    geometry_status: GeometryStatus,
    inspection_parent: Option<u32>,
    inspection_kind: &'static str,
    inspection: Option<Arc<SceneInspectionDetails>>,
    path: Option<Box<super::path::PathFrame>>,
    reflection_clip_bias: Option<f32>,
    pub(super) subtree: [u16; 2],
    asset: Option<Box<AssetNodeFrame>>,
}

#[derive(Debug, PartialEq)]
pub(super) struct SceneNodeAttachment {
    object: String,
    node: String,
}

impl SceneNodeAttachment {
    pub(super) fn new(object: String, node: String) -> Option<Arc<Self>> {
        (!object.is_empty()).then(|| Arc::new(Self { object, node }))
    }

    pub(super) fn attachment(&self, scene: &SceneModel) -> Option<([[f32; 4]; 3], u16)> {
        scene.node_attachment(&self.object, &self.node)
    }

    pub(super) fn transform_for_view(
        &self,
        model: Option<&SceneModel>,
        selection: Option<&SceneGeometry>,
        offset: u16,
    ) -> Option<SceneTransform> {
        let (rows, rank) = self.attachment(model?)?;
        if selection.is_some_and(|geometry| !geometry.node_visible(rank + offset)) {
            return None;
        }
        SceneTransform::from_instance_rows(rows)
    }
}

/// The source span recorded by the preview compiler for an authored node.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneInspectionSource {
    pub file: Arc<str>,
    pub line: i64,
    pub column: i64,
}

impl SceneInspectionSource {
    pub fn from_node(node: &crate::Node) -> Option<Self> {
        let file = node.text("__xr-editor-file")?;
        let line = node.int("__xr-editor-line")?;
        let column = node.int("__xr-editor-column")?;
        (line > 0 && column > 0).then(|| Self {
            file: file.into(),
            line,
            column,
        })
    }
}

/// Authored collider inputs retained for the editor without adding a geometry row.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneInspectionCollider {
    pub name: String,
    pub shape: String,
    pub mesh: String,
    pub position: Point3D,
    pub size: Vector3D,
    pub orientation: Quaternion3D,
    pub visible: bool,
    pub source: Option<SceneInspectionSource>,
}

#[doc(hidden)]
#[derive(Debug, PartialEq)]
pub struct SceneInspectionDetails {
    pub source: Option<SceneInspectionSource>,
    pub colliders: Vec<SceneInspectionCollider>,
}

/// A named row in the prepared scene, including groups and camera anchors.
#[doc(hidden)]
pub struct SceneInspectionNode {
    pub row: u32,
    pub id: String,
    pub parent: Option<u32>,
    pub kind: &'static str,
    pub visible: bool,
    pub world_position: [f32; 3],
    pub details: Option<Arc<SceneInspectionDetails>>,
}

type LocatedFrame<'a> = (&'a SceneModel, &'a NodeFrame, u16);

impl NodeFrame {
    fn transform(&self) -> SceneTransform {
        SceneTransform {
            linear: self.linear,
            origin: self.origin,
            inverse: self.inverse,
            reflected: self.linear.determinant() < 0.0,
        }
    }
}

impl Default for SceneModel {
    fn default() -> Self {
        prepare_nodes(
            Vec::new(),
            0,
            true,
            &mut SceneMeshCache::default(),
            BranchAppearance::default(),
        )
    }
}

impl SceneModel {
    pub(crate) fn model_bounds_targets(&self) -> &[(ModelBoundsTarget, crate::Bounds3D)] {
        self.model_bounds_targets.as_deref().unwrap_or_default()
    }

    pub(super) fn set_model_bounds_targets(
        model: &mut Arc<Self>,
        bounds: BTreeMap<ModelBoundsTarget, crate::Bounds3D>,
    ) {
        if !bounds.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.model_bounds_targets = Some(bounds.into_iter().collect());
        }
    }

    pub(super) fn mounted_spatial_panels(&self) -> &[(u32, MountedItemId)] {
        if self.composition().is_some() || !self.node_namespace.is_empty() {
            &self.spatial_panels
        } else {
            &[]
        }
    }

    pub(super) fn has_decals(&self) -> bool {
        self.decals.is_some() || self.composition().is_some_and(|parts| parts.has_decals)
    }

    pub(super) fn collect_decals(
        &self,
        row_offset: u32,
        rank_offset: u16,
        layers: u64,
        jobs: &mut Vec<super::decal::DecalJob>,
    ) {
        use super::decal::{DecalJob, MAX_DECALS};

        if let Some(decals) = &self.decals {
            let rows = row_offset..row_offset + self.source_rows;
            jobs.extend(
                decals
                    .iter()
                    .filter(|decal| decal.layers & layers != 0)
                    .take(MAX_DECALS.saturating_sub(jobs.len()))
                    .map(|decal| {
                        let mut placement = decal.clone();
                        placement.rank += rank_offset;
                        placement.receiver = placement.receiver.map(|row| row + row_offset);
                        DecalJob {
                            placement,
                            rows: rows.clone(),
                        }
                    }),
            );
        } else if let Some(parts) = self.composition()
            && parts.has_decals
        {
            parts.collect_decals(row_offset, rank_offset, layers, jobs);
        }
    }

    pub(super) fn set_spatial_particles(
        model: &mut Arc<Self>,
        systems: Vec<SpatialParticleSystem>,
    ) {
        if !systems.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_particles = Some(systems.into());
        }
    }

    pub(super) fn has_spatial_particles(&self) -> bool {
        self.spatial_particles.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_particles)
    }

    pub(super) fn visit_particle_systems(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &SpatialParticleSystem),
    ) {
        if let Some(systems) = &self.spatial_particles {
            for system in systems.iter() {
                visit(self, offset, system);
            }
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_particles
        {
            parts.visit_particle_systems(offset, visit);
        }
    }

    pub(super) fn set_spatial_lights(model: &mut Arc<Self>, lights: Vec<SpatialLight>) {
        if !lights.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_lights = Some(lights.into());
        }
    }

    pub(super) fn has_spatial_lights(&self) -> bool {
        self.spatial_lights.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_lights)
    }

    pub(super) fn visit_spatial_lights(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[SpatialLight]),
    ) {
        if let Some(lights) = &self.spatial_lights {
            visit(self, offset, lights);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_lights
        {
            parts.visit_spatial_lights(offset, visit);
        }
    }

    pub(super) fn set_spatial_reflections(model: &mut Arc<Self>, probes: Vec<ReflectionProbe>) {
        if !probes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_reflections = Some(probes.into());
        }
    }

    #[doc(hidden)]
    pub fn has_spatial_reflections(&self) -> bool {
        self.spatial_reflections.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_reflections)
    }

    #[doc(hidden)]
    pub fn has_spatial_live_reflections(&self) -> bool {
        self.spatial_reflections.as_ref().is_some_and(|probes| {
            probes
                .iter()
                .any(|probe| matches!(probe.source, super::ReflectionSource::Scene(_)))
        }) || self
            .composition()
            .is_some_and(|parts| parts.has_spatial_live_reflections)
    }

    pub(super) fn visit_spatial_reflections(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[ReflectionProbe]),
    ) {
        if let Some(probes) = &self.spatial_reflections {
            visit(self, offset, probes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_reflections
        {
            parts.visit_spatial_reflections(offset, visit);
        }
    }

    pub(super) fn set_spatial_sections(
        model: &mut Arc<Self>,
        mut planes: Vec<super::section::SpatialSectionPlane>,
        model_prefix: u16,
    ) {
        if !planes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            if model_prefix != 0 {
                for plane in &mut planes {
                    if plane.parent_scope
                        && model
                            .frame_at_row(plane.row)
                            .is_some_and(|(_, frame, _)| frame.inspection_parent.is_none())
                    {
                        // The viewport inserts its authored model before declarative
                        // nodes. A root plane owns both parts of that scene.
                        plane.root_prefix = model_prefix;
                    }
                }
            }
            model.spatial_sections = Some(planes.into());
        }
    }

    pub(super) fn section_rank_span(&self) -> u16 {
        self.scope_span
    }

    pub(super) fn has_parent_section(&self) -> bool {
        self.spatial_sections
            .as_ref()
            .is_some_and(|planes| planes.iter().any(|plane| plane.parent_scope))
            || self
                .composition()
                .is_some_and(|parts| parts.has_parent_section)
    }

    pub(super) fn section_rank_range(&self, [first, last]: [u16; 2]) -> [u16; 2] {
        let Some(parts) = self.composition() else {
            return [first, last];
        };
        let ranks = parts.section_ranks(self.scope_span);
        [ranks[usize::from(first)][0], ranks[usize::from(last)][1]]
    }

    pub(super) fn section_branch(&self, row: u32) -> [u16; 2] {
        self.frame_at_row(row)
            .and_then(|(_, frame, _)| self.frame_at_row(frame.inspection_parent?))
            .map_or([1, self.scope_span], |(_, frame, _)| frame.subtree)
    }

    pub(super) fn source_rank_for_node(&self, reference: &str) -> Option<u16> {
        let (_, frame, offset) = self.find_frame(reference)?;
        (frame.subtree[0] != 0).then(|| frame.subtree[0] + offset)
    }

    pub(super) fn section_rank_for_source_rank(&self, rank: u16) -> u16 {
        if rank != 0 && self.has_parent_section() {
            self.section_rank_range([rank, rank])[0]
        } else {
            0
        }
    }

    pub(super) fn section_rank_for_node(&self, reference: &str) -> u16 {
        if !self.has_parent_section() {
            return 0;
        }
        self.source_rank_for_node(reference)
            .map_or(0, |rank| self.section_rank_for_source_rank(rank))
    }

    pub(super) fn has_spatial_sections(&self) -> bool {
        self.spatial_sections.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_sections)
    }

    pub(super) fn visit_spatial_sections(
        &self,
        row: u32,
        scope: u16,
        visit: &mut impl FnMut(&SceneModel, u32, u16, &[super::section::SpatialSectionPlane]),
    ) {
        if let Some(planes) = &self.spatial_sections {
            visit(self, row, scope, planes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_sections
        {
            parts.visit_spatial_sections(row, scope, visit);
        }
    }

    pub(super) fn set_spatial_fog(model: &mut Arc<Self>, volumes: Vec<FogVolume3D>) {
        if !volumes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_fog = Some(volumes.into());
        }
    }

    pub(super) fn has_spatial_fog(&self) -> bool {
        self.spatial_fog.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_fog)
    }

    pub(super) fn visit_spatial_fog(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[FogVolume3D]),
    ) {
        if let Some(volumes) = &self.spatial_fog {
            visit(self, offset, volumes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_fog
        {
            parts.visit_spatial_fog(offset, visit);
        }
    }

    /// Resolve node references and recursive selection once for a capture's draw list.
    #[doc(hidden)]
    pub fn capture_model_filter<'a>(
        &self,
        models: &'a CaptureModels,
    ) -> impl Fn(&SceneObject) -> bool + use<'a> {
        let (includes, excludes, recursive) = models.roots();
        let includes = self.capture_roots(includes, recursive);
        let excludes = self.capture_roots(excludes, recursive);
        move |object| {
            let id = object.id.as_str();
            let name = (!id.is_empty() && !id.starts_with(NODE_REFERENCE_PREFIX)).then_some(id);
            models.includes(name, includes.contains(object), excludes.contains(object))
        }
    }

    fn capture_roots(&self, names: &[String], recursive: bool) -> CaptureRoots {
        let mut roots = CaptureRoots::default();
        // For exact selection, only references need to be resolved here.
        let first = if recursive {
            0
        } else {
            names.partition_point(|name| name.as_str() < NODE_REFERENCE_PREFIX)
        };
        for name in &names[first..] {
            if name.starts_with(NODE_REFERENCE_PREFIX) {
                let Ok(row) = u32::try_from(self.resolve_node(name)) else {
                    continue;
                };
                roots.rows.push(row);
                if recursive
                    && let Some((_, frame, offset)) = self.frame_at_row(row)
                    && frame.subtree[0] != 0
                {
                    roots.subtrees.push(frame.subtree.map(|rank| rank + offset));
                }
            } else if recursive {
                self.capture_subtrees(name, 0, &mut roots.subtrees);
            } else {
                break;
            }
        }
        if recursive {
            self.include_attached_subtrees(0, &mut roots.subtrees);
        }
        roots.normalize();
        roots
    }

    /// Select Item2D planes using the same resolved subtrees and camera LOD
    /// as a viewport or capture draw.
    #[doc(hidden)]
    pub fn spatial_item_filter<'a>(
        &'a self,
        camera: &SceneCamera,
        models: Option<&'a CaptureModels>,
    ) -> impl Fn(&str, &str) -> bool + use<'a> {
        let geometry = self.has_subtree_lods().then(|| self.base_geometry(camera));
        let models = models.filter(|models| !models.is_default()).map(|models| {
            let (include, exclude, recursive) = models.roots();
            (
                models,
                self.capture_roots(include, recursive),
                self.capture_roots(exclude, recursive),
            )
        });
        move |reference, name| {
            if geometry.is_none() && models.is_none() {
                return true;
            }
            let Some((_, frame, offset)) = self.find_frame(reference) else {
                return false;
            };
            let rank = offset + frame.subtree[0];
            frame.visible
                && geometry
                    .as_ref()
                    .is_none_or(|geometry| geometry.node_visible(rank))
                && models.as_ref().is_none_or(|(models, include, exclude)| {
                    let row = self
                        .named_row(reference)
                        .and_then(|row| u32::try_from(row).ok());
                    models.includes(
                        Some(name),
                        include.contains_node(row, rank),
                        exclude.contains_node(row, rank),
                    )
                })
        }
    }

    fn capture_subtrees(&self, name: &str, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        if let Some(parts) = self.composition() {
            parts.capture_subtrees(name, offset, ranges);
        } else if let Some(frame) = self.frames.get(name)
            && frame.subtree[0] != 0
        {
            ranges.push(frame.subtree.map(|rank| rank + offset));
        }
    }

    fn include_attached_subtrees(&self, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        if let Some(parts) = self.composition() {
            parts.include_attached_subtrees(offset, ranges);
        }
    }

    /// Resolve current poses into a scene snapshot without changing the authored source.
    pub fn resolve_physics(self: &Arc<Self>, world: &PhysicsWorld3D) -> Arc<Self> {
        self.with_physics(world).unwrap_or_else(|| self.clone())
    }

    fn with_physics(&self, world: &PhysicsWorld3D) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.with_physics(world);
        }
        let source = self.physics.as_ref()?;
        let ids = source.bindings.iter().map(|&index| {
            source.nodes[index]
                .physics
                .as_ref()
                .map_or("", |link| link.id.as_str())
        });
        let poses = world.scene_poses(ids)?;
        let mut cache = source
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = cache
            .projection
            .as_ref()
            .filter(|previous| previous.poses == poses)
        {
            return Some(previous.model.clone());
        }

        let mut nodes = source.nodes.clone();
        for (&index, pose) in source.bindings.iter().zip(&poses) {
            let node = &mut nodes[index];
            let Some((link, pose)) = node.physics.take().zip(*pose) else {
                continue;
            };
            let q = pose.rotation;
            let rotation = UnitQuaternion::from_quaternion(Quaternion::new(q.w, q.x, q.y, q.z))
                .to_rotation_matrix();
            let linear = *rotation.matrix();
            let rigid = SceneTransform {
                linear,
                origin: Vector3::from(pose.translation.to_array()),
                inverse: linear.transpose(),
                reflected: false,
            };
            if let Some(transform) = rigid.child(link.offset) {
                node.local = transform;
                node.position = rigid.origin;
                node.rotation = rotation;
                node.world_locked = true;
            }
        }
        let placement_source = self.placement_source.as_ref().map(|source| {
            if source.physics.is_some() {
                return source.clone();
            }
            let mut updated = PlacementSource::authored(nodes.clone().into());
            updated.authored_keys.clone_from(&source.authored_keys);
            updated.appearance = source.appearance;
            Box::new(updated)
        });
        let appearance = placement_source
            .as_ref()
            .map_or_else(BranchAppearance::default, |source| source.appearance);
        let mut model = prepare_nodes(nodes, self.source_rows, true, &mut cache.meshes, appearance);
        model.placement_source = placement_source;
        model.spatial_particles.clone_from(&self.spatial_particles);
        model.spatial_lights.clone_from(&self.spatial_lights);
        model
            .spatial_reflections
            .clone_from(&self.spatial_reflections);
        model.spatial_fog.clone_from(&self.spatial_fog);
        model
            .model_bounds_targets
            .clone_from(&self.model_bounds_targets);
        model.spatial_sections.clone_from(&self.spatial_sections);
        model.row_keys = self.row_keys.clone();
        model.node_namespace = self.node_namespace.clone();
        model.fragment.clone_from(&self.fragment);
        model
            .scene_particle_surfaces
            .inherit(&self.scene_particle_surfaces);
        let model = Arc::new(model);
        cache.projection = Some(PhysicsProjection {
            poses,
            model: model.clone(),
        });
        Some(model)
    }

    /// Posed solids and triggers used by scene sweeps. Authored collision
    /// parts take precedence over the visual mesh for the same object.
    pub fn collision_geometry(&self) -> &SceneGeometry {
        if !self.has_collision_shapes() {
            return self.primary_geometry();
        }
        self.collision_geometry.get_or_init(|| {
            if let Some(composition) = self.composition() {
                return composition.collisions();
            }
            // Replace every rendered part of a row with its authored shapes.
            // Preserve row order for equal-distance hits and model indices.
            let mut renderables = self.objects().iter().peekable();
            let mut colliders = Vec::new();
            for row in &self.collision_rows {
                while colliders.len() < MAX_NODES
                    && renderables
                        .peek()
                        .is_some_and(|object| object.scene_row() < Some(row.row))
                {
                    colliders.extend(renderables.next().cloned());
                }
                while renderables
                    .peek()
                    .is_some_and(|object| object.scene_row() == Some(row.row))
                {
                    renderables.next();
                }
                row.append(&mut colliders);
                if colliders.len() >= MAX_NODES {
                    break;
                }
            }
            colliders.extend(
                renderables
                    .cloned()
                    .take(MAX_NODES.saturating_sub(colliders.len())),
            );
            SceneGeometry::new(colliders, 0)
        })
    }

    /// Draw the same posed collision geometry used by the sphere and capsule queries.
    #[doc(hidden)]
    pub fn collision_debug_lines(&self, layers: u64) -> Option<crate::PhysicsDebugLines> {
        if layers == 0 {
            return None;
        }
        // An authored camera may rebuild a view's composition while its
        // mounted collision geometry is still shared.
        let geometry = self
            .composition()
            .and_then(SceneComposition::single_collision_source)
            .unwrap_or_else(|| self.collision_geometry());
        let mut cache = geometry
            .collision_debug
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = cache.iter().position(|(mask, _)| *mask == layers)
            && let Some((mask, lines)) = cache.remove(index)
        {
            let result = (!lines.vertices().is_empty()).then(|| lines.clone());
            cache.push_front((mask, lines));
            return result;
        }
        const VERTEX_LIMIT: usize = 32_768;
        let mut triangle_budget = 32_768;
        let mut vertices = Vec::new();
        for object in geometry
            .objects
            .iter()
            .filter(|object| object.layers & layers != 0)
        {
            object.append_collision_debug(&mut vertices, VERTEX_LIMIT, &mut triangle_budget);
            if vertices.len() >= VERTEX_LIMIT || triangle_budget == 0 {
                break;
            }
        }
        let lines = crate::PhysicsDebugLines::from_vertices(vertices);
        let result = (!lines.vertices().is_empty()).then(|| lines.clone());
        cache.truncate(3);
        cache.push_front((layers, lines));
        result
    }

    pub(crate) fn has_collision_shapes(&self) -> bool {
        !self.collision_rows.is_empty()
            || self.composition().is_some_and(|parts| parts.has_colliders)
    }

    pub(crate) fn has_triggers(&self, layers: u64) -> bool {
        layers != 0
            && layers
                & self.collision_geometry().trigger_layers.get_or_init(|| {
                    self.collision_geometry()
                        .objects()
                        .iter()
                        .filter(|object| object.is_trigger())
                        .fold(0, |mask, object| mask | object.layers)
                })
                != 0
    }

    pub(crate) fn visit_sweep(
        &self,
        mut span: BoundsSegment,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        let geometry = self.collision_geometry();
        if geometry.is_empty() {
            return;
        }
        if let Some(bounds) = geometry
            .visibility
            .get_or_init(|| VisibilityIndex::new(&geometry.objects))
        {
            bounds.visit_sweep(span, visit);
        } else {
            for index in 0..geometry.len() {
                span.max = visit(index, span.max);
            }
        }
    }

    fn composition(&self) -> Option<&SceneComposition> {
        match &self.geometry {
            ModelGeometry::Prepared(_) | ModelGeometry::Tables(_) => None,
            ModelGeometry::Composed(composition) => Some(composition),
        }
    }

    fn source_geometry(&self) -> &Arc<SceneGeometry> {
        match &self.geometry {
            ModelGeometry::Prepared(geometry) => geometry,
            ModelGeometry::Tables(tables) => tables.geometry(),
            ModelGeometry::Composed(composition) => composition.primary_geometry(),
        }
    }

    pub(super) fn primary_geometry(&self) -> &Arc<SceneGeometry> {
        let source = self.source_geometry();
        self.subtree_lods
            .as_ref()
            .map_or(source, |lod| lod.primary_geometry(source))
    }

    fn preload_count(&self) -> usize {
        self.composition().map_or_else(
            || self.source_geometry().len(),
            |parts| parts.preload_count(),
        )
    }

    fn preload_object(&self, index: usize) -> Option<&SceneObject> {
        if let Some(composition) = self.composition() {
            composition.preload_object(index)
        } else {
            self.source_geometry().objects().get(index)
        }
    }

    pub(crate) fn query_geometry(&self) -> &SceneGeometry {
        self.primary_geometry()
    }

    pub(super) fn source_row_count(&self) -> u32 {
        self.source_rows
    }

    pub fn known_primitive_stream(&self) -> bool {
        matches!(&self.geometry,ModelGeometry::Prepared(g) if g.known_primitive_stream())
    }

    #[doc(hidden)]
    pub fn objects(&self) -> &Arc<[SceneObject]> {
        self.primary_geometry().objects()
    }

    #[doc(hidden)]
    pub fn table_projection(&self) -> Option<&Arc<TableProjection>> {
        if self.has_decals()
            || self.has_spatial_sections()
            || self.has_spatial_particles()
            || self.has_subtree_lods()
            || (!self.lod_groups.is_empty() && !matches!(self.geometry, ModelGeometry::Tables(_)))
        {
            return None;
        }
        match &self.geometry {
            ModelGeometry::Prepared(_) => None,
            ModelGeometry::Tables(table) => table
                .projected
                .get_or_init(|| {
                    let mut expansion = table_stream::Expansion::default();
                    expansion.extend(table, 0, 0)?;
                    expansion.projection()
                })
                .as_ref(),
            ModelGeometry::Composed(parts) => parts.projection(),
        }
    }

    #[doc(hidden)]
    pub fn uses_primary_tables(&self, camera: &SceneCamera, fade: SceneLodFade) -> bool {
        if let Some(composition) = self.composition() {
            return composition.uses_primary_tables(camera, fade);
        }
        if self.lod_groups.is_empty() {
            return true;
        }
        if camera.instance_lod_projection().is_none() || fade.pixels != 0.0 {
            return false;
        }
        let view = LodView {
            projected: Some((camera.lod_projection(), 0.)),
            eye: None,
            distance_fade: 0.,
            allow_subtree_fade: false,
            bias: camera.lod_bias,
            subtree_bias: camera.subtree_lod_bias,
        };
        self.lod_groups
            .iter()
            .all(|g| g.instance_radius.is_some() && matches!(g.select(&view), LodChoice::Single(0)))
    }

    #[doc(hidden)]
    pub fn geometry_materialized(&self) -> bool {
        match &self.geometry {
            ModelGeometry::Prepared(_) => true,
            ModelGeometry::Tables(table) => table.expanded.get().is_some(),
            ModelGeometry::Composed(parts) => parts.is_expanded(),
        }
    }

    /// One representative per immutable mesh run, for texture and capture
    /// dependency queries only. Never use this iterator for instance counts.
    #[doc(hidden)]
    pub fn material_input_objects(&self) -> impl Iterator<Item = &SceneObject> {
        let tables = self.table_projection();
        let fallback = tables.is_none().then(|| self.primary_geometry());
        tables
            .into_iter()
            .flat_map(|p| p.inputs())
            .chain(fallback.into_iter().flat_map(|geometry| {
                let count = geometry
                    .material_inputs
                    .as_ref()
                    .map_or(geometry.objects.len(), |rows| rows.len());
                (0..count).map(move |i| {
                    let row = geometry
                        .material_inputs
                        .as_ref()
                        .map_or(i, |rows| rows[i] as usize);
                    &geometry.objects[row]
                })
            }))
    }
    #[doc(hidden)]
    pub fn inspection_object(&self, row: u32) -> Option<&SceneObject> {
        self.objects()
            .iter()
            .find(|object| object.scene_row() == Some(row))
    }

    #[doc(hidden)]
    pub fn inspection_material_slots(&self, row: u32) -> Vec<String> {
        self.objects()
            .iter()
            .filter(|object| object.scene_row() == Some(row))
            .flat_map(|object| object.mesh.material_slots())
            .filter_map(|slot| {
                slot.name
                    .clone()
                    .or_else(|| slot.source_index.map(|index| format!("Slot {index}")))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(32)
            .collect()
    }

    /// Bounds of the prepared scene pose, before camera-dependent LOD selection.
    pub fn bounds(&self, layer_mask: Option<i64>) -> crate::Bounds3D {
        self.query_bounds(BoundsQuery {
            layers: layer_mask.map_or(super::MAIN_LAYER, |mask| mask as u64),
            roots: None,
        })
    }

    /// Bounds of the current posed geometry in a named branch or stable node reference.
    pub fn subtree_bounds(&self, target: &str, layer_mask: Option<i64>) -> crate::Bounds3D {
        if target.is_empty() {
            return crate::Bounds3D::default();
        }
        self.named_row(target)
            .and_then(|row| u32::try_from(row).ok())
            .map_or_else(crate::Bounds3D::default, |row| {
                self.subtree_bounds_at(row, layer_mask)
            })
    }

    #[doc(hidden)]
    pub fn subtree_bounds_at(&self, row: u32, layer_mask: Option<i64>) -> crate::Bounds3D {
        let Some(roots) = self.subtree_roots_at(row) else {
            return crate::Bounds3D::default();
        };
        self.query_bounds(BoundsQuery {
            layers: layer_mask.map_or(super::MAIN_LAYER, |mask| mask as u64),
            roots: Some(roots),
        })
    }

    pub(super) fn subtree_roots_at(&self, row: u32) -> Option<CaptureRoots> {
        let (_, frame, offset) = self.frame_at_row(row)?;
        if !frame.visible {
            return None;
        }
        let mut roots = CaptureRoots {
            rows: vec![row],
            subtrees: Vec::new(),
        };
        if frame.subtree[0] != 0 {
            roots.subtrees.push(frame.subtree.map(|rank| rank + offset));
            self.include_attached_subtrees(0, &mut roots.subtrees);
        }
        roots.normalize();
        Some(roots)
    }

    fn query_bounds(&self, query: BoundsQuery) -> crate::Bounds3D {
        if query.layers == 0 {
            return crate::Bounds3D::default();
        }
        let geometry = self.primary_geometry();
        let mut cached = geometry
            .bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, bounds)) = cached.iter().find(|(key, _)| *key == query) {
            return *bounds;
        }
        let result = crate::Bounds3D::from_spatial(
            geometry
                .objects()
                .iter()
                .filter(|object| {
                    object.layers & query.layers != 0
                        && query
                            .roots
                            .as_ref()
                            .is_none_or(|roots| roots.contains(object))
                })
                .map(SceneObject::world_bounds)
                .filter(|bounds| bounds.is_finite())
                .reduce(Bounds3D::union),
        );
        cached.truncate(3);
        cached.push_front((query, result));
        result
    }

    pub fn imported_lights(&self) -> Option<Arc<[SceneLight]>> {
        self.imported_lights_for(self.primary_geometry(), u64::MAX)
    }

    pub(super) fn imported_lights_for(
        &self,
        geometry: &SceneGeometry,
        layers: u64,
    ) -> Option<Arc<[SceneLight]>> {
        let lights = self.imported_lights.as_ref()?;
        if let Some(nodes) = &geometry.lod_nodes {
            Some(nodes.imported_lights(lights, layers))
        } else if lights.len() <= MAX_SCENE_LIGHTS
            && lights.iter().all(|light| light.layers & layers != 0)
        {
            Some(lights.clone())
        } else {
            Some(
                lights
                    .iter()
                    .copied()
                    .filter(|light| light.layers & layers != 0)
                    .take(MAX_SCENE_LIGHTS)
                    .collect(),
            )
        }
    }

    #[doc(hidden)]
    pub fn has_subtree_lods(&self) -> bool {
        self.subtree_lods.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_subtree_lods)
    }

    pub fn camera(&self, id: &str, viewport: [f64; 2]) -> Option<SceneCamera> {
        SceneCamera::from_node(&self.named_camera(id)?.entry.pose, viewport)
    }

    pub(super) fn named_camera(&self, id: &str) -> Option<SelectedCamera<'_>> {
        if let Some(parts) = self.composition() {
            return parts.camera(id);
        }
        let (name, entry) = self.cameras.get_key_value(id)?;
        Some(SelectedCamera {
            entry,
            name: Some(name),
            row: entry.row,
        })
    }

    pub(super) fn automatic_camera(&self) -> Option<SelectedCamera<'_>> {
        let camera = self.first_camera.as_ref()?;
        Some(SelectedCamera {
            entry: &camera.entry,
            name: camera.name.as_ref(),
            row: camera.entry.row,
        })
    }

    #[doc(hidden)]
    pub fn automatic_camera_source(&self) -> Option<(u32, Option<usize>)> {
        let camera = self.first_camera.as_ref()?;
        Some((camera.entry.row, camera.entry.imported_node))
    }

    #[doc(hidden)]
    pub fn geometry(&self, camera: &SceneCamera) -> Arc<SceneGeometry> {
        self.base_geometry(camera)
            .with_section_caps(camera, CaptureRenderables::All)
    }

    pub(super) fn base_geometry(&self, camera: &SceneCamera) -> Arc<SceneGeometry> {
        // Spatial queries use a single level even when the render group has a fade.
        self.render_geometry_with_references(camera, SceneLodFade::default(), None, false)
    }

    /// Pick one authored level per ray receiver without changing raster or picking LOD.
    /// No blended coverage or projected decals belong in an acceleration structure.
    #[doc(hidden)]
    pub fn ray_geometry(&self, camera: &SceneCamera, bias: f64) -> Arc<SceneGeometry> {
        let mut view = *camera;
        if bias.is_finite() && bias > 0.0 {
            let factor = bias.clamp(0.125, 16.0);
            view.lod_bias *= factor;
            view.subtree_lod_bias *= factor;
        }
        self.base_geometry(&view)
    }

    /// Choose the camera's draw geometry and the optional LOD coverage.
    #[doc(hidden)]
    pub fn render_geometry(
        &self,
        camera: &SceneCamera,
        fade: impl Into<SceneLodFade>,
    ) -> Arc<SceneGeometry> {
        self.render_geometry_with_references(camera, fade.into(), None, true)
            .with_decals(self, camera)
    }

    fn render_geometry_with_references(
        &self,
        camera: &SceneCamera,
        fade: SceneLodFade,
        references: Option<&Arc<ExternalLodCameras>>,
        allow_subtree_fade: bool,
    ) -> Arc<SceneGeometry> {
        if camera.lod_bias == 0.0 && !self.has_subtree_lods() {
            return self.primary_geometry().clone();
        }
        if let Some(composition) = self.composition() {
            return composition.render_geometry(camera, fade, allow_subtree_fade);
        }
        match &self.lod_selection {
            SceneLodSelection::Primary => self.primary_geometry().clone(),
            SceneLodSelection::Fixed(geometry) => geometry
                .get_or_init(|| {
                    let levels: Vec<_> = self
                        .lod_groups
                        .iter()
                        .map(|group| LodChoice::Single(group.fixed_level.unwrap_or(0)))
                        .collect();
                    self.geometry_with_lods(&levels)
                })
                .clone(),
            SceneLodSelection::Adaptive {
                cache,
                uses_projected,
                mesh_uses_distance,
            } => {
                let width = |value: f64, limit| {
                    if value.is_finite() {
                        value.clamp(0.0, limit)
                    } else {
                        0.0
                    }
                };
                let mesh_bias = if self.lod_groups.is_empty() {
                    0.0
                } else {
                    camera.lod_bias
                };
                let mesh_distance = *mesh_uses_distance && mesh_bias != 0.0;
                let branches = self.subtree_lods.as_deref();
                let view_subtree = branches
                    .is_some_and(|lod| lod.uses_view_eye(references.map(Arc::as_ref)))
                    && camera.subtree_lod_bias != 0.0;
                let distance_fade = width(fade.distance, f64::MAX);
                let allow_subtree_fade =
                    allow_subtree_fade && branches.is_some_and(|lod| lod.can_fade(distance_fade));
                let uses_distance_fade = mesh_distance
                    || allow_subtree_fade && branches.is_some_and(SubtreeLods::uses_view_fade);
                self.adaptive_geometry(
                    LodView {
                        projected: (*uses_projected && camera.lod_bias != 0.0)
                            .then(|| (camera.lod_projection(), width(fade.pixels, 4096.0))),
                        eye: (mesh_distance || view_subtree).then(|| camera.eye_position()),
                        distance_fade: if uses_distance_fade {
                            distance_fade
                        } else {
                            0.0
                        },
                        allow_subtree_fade,
                        bias: mesh_bias,
                        subtree_bias: if view_subtree {
                            camera.subtree_lod_bias
                        } else {
                            0.0
                        },
                    },
                    cache,
                    references,
                )
            }
        }
    }

    fn adaptive_geometry(
        &self,
        view: LodView,
        selections: &Mutex<ViewSelections>,
        references: Option<&Arc<ExternalLodCameras>>,
    ) -> Arc<SceneGeometry> {
        let mut selections = selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(result) = selections.view(&view, references) {
            crate::update_profile::scene_lod_view_reused();
            return result;
        }

        let branches = self.subtree_lods.as_deref();
        crate::update_profile::scene_lod_groups_evaluated(
            self.lod_groups.len() + branches.map_or(0, SubtreeLods::len),
        );
        let key: Vec<_> = self
            .lod_groups
            .iter()
            .map(|group| {
                if view.bias == 0.0 {
                    LodChoice::Single(0)
                } else {
                    group.select(&view)
                }
            })
            .chain(
                branches
                    .into_iter()
                    .flat_map(|lod| lod.choices(&view, references.map(Arc::as_ref))),
            )
            .collect();
        let result = if key.iter().all(|&level| level == LodChoice::Single(0)) {
            self.primary_geometry().clone()
        } else {
            let variants = &mut selections.variants;
            let cached = variants.iter().position(|(old, _)| *old == key);
            let entry = cached
                .and_then(|index| variants.remove(index))
                .unwrap_or_else(|| {
                    let geometry = self.geometry_with_lods(&key);
                    (key, geometry)
                });
            let result = entry.1.clone();
            variants.truncate(3);
            variants.push_front(entry);
            result
        };
        selections.remember_view(view, references, &result);
        result
    }

    fn geometry_with_lods(&self, choices: &[LodChoice]) -> Arc<SceneGeometry> {
        let source = self.source_geometry();
        let (levels, branch_levels) = choices.split_at(self.lod_groups.len());
        let coverage = self
            .subtree_lods
            .as_ref()
            .map(|lod| lod.coverage(branch_levels));
        let branch_coverage = |object: &SceneObject| {
            coverage
                .as_ref()
                .map_or(Some(0), |mask| mask[usize::from(object.lighting_index)])
        };
        // Replace mesh handles in a single copy. Never expand a second table
        // just to copy the same poses into the selected geometry.
        if coverage.is_none()
            && self.lod_groups.iter().zip(levels).all(|(group, choice)| {
                matches!(choice, LodChoice::Single(0))
                    || group.instance_radius.is_some() && matches!(choice, LodChoice::Single(_))
            })
        {
            // Allocate directly in the retained slice rather than making a
            // temporary full-table Vec and moving it to a second allocation.
            let mut storage: Arc<[SceneObject]> = Arc::from(source.objects().as_ref());
            let rows = Arc::make_mut(&mut storage);
            let mut count = 0;
            for (group, choice) in self.lod_groups.iter().zip(levels) {
                if let Some(index) = choice.dominant().checked_sub(1) {
                    let mesh = &group.levels[index].mesh.geometry_meshes()[0];
                    for row in &mut rows[group.range.clone()] {
                        row.mesh = mesh.clone();
                        row.instance_lods = None;
                    }
                    count += 1;
                }
            }
            return SceneGeometry::with_lod_nodes(storage, count, None);
        }
        let mut objects = Vec::with_capacity(source.len());
        let mut lod_objects = branch_levels
            .iter()
            .filter(|&&level| level != LodChoice::Single(0))
            .count();
        let mut cursor = 0;
        let groups = || self.lod_groups.iter().zip(levels.iter().copied());
        let mut spare = 0;
        if levels
            .iter()
            .any(|level| matches!(level, LodChoice::Blend { .. }))
        {
            let primary_count = coverage.as_ref().map_or_else(
                || source.len(),
                |_| {
                    source
                        .iter()
                        .filter(|object| branch_coverage(object).is_some())
                        .count()
                },
            );
            let baseline = groups().fold(primary_count, |count, (group, level)| {
                if branch_coverage(&source[group.range.start]).is_none() {
                    return count;
                }
                count - group.range.len() + self.lod_slice(group, level.dominant()).len()
            });
            spare = MAX_NODES.saturating_sub(baseline);
        }
        let mut append = |slice: &[SceneObject], mesh_coverage| {
            let remaining = MAX_NODES - objects.len();
            if coverage.is_some() {
                objects.extend(
                    slice
                        .iter()
                        .filter_map(|object| {
                            let branch = branch_coverage(object)?;
                            let mut object = object.clone();
                            object.lod_coverage = if branch == 0 { mesh_coverage } else { branch };
                            Some(object)
                        })
                        .take(remaining),
                );
            } else {
                let start = objects.len();
                objects.extend_from_slice(&slice[..slice.len().min(remaining)]);
                if mesh_coverage != 0 {
                    for object in &mut objects[start..] {
                        object.lod_coverage = mesh_coverage;
                    }
                }
            }
        };
        for (group, level) in groups() {
            append(&source[cursor..group.range.start], 0);
            cursor = group.range.end;
            let Some(branch) = branch_coverage(&source[group.range.start]) else {
                continue;
            };
            let dominant = level.dominant();
            if branch == 0
                && let LodChoice::Blend {
                    fine,
                    coarse,
                    coarse_steps,
                } = level
            {
                let fine_objects = self.lod_slice(group, fine);
                let coarse_objects = self.lod_slice(group, coarse);
                let extra = if dominant == fine {
                    coarse_objects.len()
                } else {
                    fine_objects.len()
                };
                if extra <= spare && !std::ptr::eq(fine_objects, coarse_objects) {
                    append(fine_objects, coarse_steps | 128);
                    append(coarse_objects, coarse_steps);
                    spare -= extra;
                    lod_objects += 1;
                    continue;
                }
            }
            if let Some(replacement) = group.replacement(dominant) {
                lod_objects += 1;
                append(replacement, 0);
            } else {
                append(&source[group.range.clone()], 0);
            }
        }
        append(&source[cursor..], 0);
        let nodes = coverage.map(LodSceneNodes::new);
        SceneGeometry::with_lod_nodes(objects.into(), lod_objects, nodes)
    }

    fn lod_slice<'a>(&'a self, group: &'a LodGroup, level: usize) -> &'a [SceneObject] {
        group
            .replacement(level)
            .unwrap_or_else(|| &self.source_geometry()[group.range.clone()])
    }

    /// Instantiate a reusable scene in world space. An inactive mount is empty.
    pub fn mount_fragment(
        &self,
        key: &str,
        position: Point3D,
        orientation: Quaternion3D,
        scale: Vector3D,
        active: bool,
    ) -> Arc<Self> {
        let result = (|| {
            if !active {
                return None;
            }
            let (transform, rotation) = SceneTransform::local_with_rotation(
                position.narrow()?,
                [scale.x as f32, scale.y as f32, scale.z as f32],
                [0.0; 3],
                orientation.rotation_f32(),
            )?;
            self.place_fragment(
                key,
                true,
                ScenePlacement::new(transform, rotation),
                &mut SceneMeshCache::default(),
            )
        })();
        result.unwrap_or_default()
    }

    fn place_loaded_scene(
        self: &Arc<Self>,
        (part_path, namespace, authored_key): (&str, &Arc<str>, Option<&Arc<str>>),
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
        owners: Option<&mut BTreeMap<LoadedPhysicsKey, MountedItemId>>,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.place_loaded_parts(
                (part_path, namespace, authored_key),
                placement,
                cache,
                owners,
            );
        }
        if let Some(mut source) = self.authored_placement() {
            source.authored_keys.extend(authored_key.cloned());
            let placed_namespace = self.nested_namespace(namespace);
            let owner = source
                .physics
                .as_ref()
                .zip(owners)
                .map(|(physics, owners)| {
                    let origin = self
                        .loaded_physics
                        .as_ref()
                        .map(|loaded| loaded.owner)
                        .or(physics.source_item());
                    let scope = if let Some(origin) = origin {
                        LoadedPhysicsKey::Item(placed_namespace.clone(), origin)
                    } else if let Some(key) = self.row_keys.iter().flatten().copied().min() {
                        LoadedPhysicsKey::SourceRow(placed_namespace.clone(), key)
                    } else {
                        LoadedPhysicsKey::ScenePart(part_path.to_owned())
                    };
                    *owners.entry(scope).or_insert_with(MountedItemId::allocate)
                });
            self.place_authored(
                source,
                (&placed_namespace, Some(namespace)),
                placement,
                cache,
                owner,
            )
        } else {
            (placement.transform == SceneTransform::identity()
                && placement.appearance == BranchAppearance::default())
            .then(|| self.clone())
        }
    }

    // Apply a resolved parent-pose change to an already placed attachment.
    // Its namespace and registered physics owners still describe the same mount.
    fn relocate_attachment(
        &self,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.relocate_attachments(placement, cache);
        }
        let source = self.placement_source.as_deref()?.clone();
        let mut placed = self.place_authored(
            source,
            (&self.node_namespace, None),
            placement,
            cache,
            self.loaded_physics.as_ref().map(|physics| physics.owner),
        )?;
        Arc::get_mut(&mut placed)?
            .spatial_reflections
            .clone_from(&self.spatial_reflections);
        Some(placed)
    }

    /// Mount a fragment in the local frame of a named node in this scene.
    pub fn attach_fragment(
        self: &Arc<Self>,
        parent: &str,
        fragment: &Self,
        key: &str,
        active: bool,
    ) -> Arc<Self> {
        if active
            && let Some((scene, frame, _)) = self.find_frame(parent)
            && frame.visible
            && let Some(mounted) = fragment.place_fragment(
                key,
                true,
                ScenePlacement::at(scene, frame),
                &mut SceneMeshCache::default(),
            )
        {
            Self::combine(self, &mounted)
        } else {
            self.clone()
        }
    }

    /// Duplicate the whole authored subtree with a separate identity namespace
    /// for each supplied key. Placement data affects the subtree root pose.
    pub fn repeat_fragment(
        &self,
        keys: &[String],
        placements: &crate::InstanceTable3D,
    ) -> Arc<Self> {
        if self.source_rows == 0 || !self.has_authored_placement() {
            return Arc::default();
        }
        let limit = MAX_NODES / self.source_rows as usize;
        let mut counts = HashMap::new();
        for key in keys.iter().take(placements.len()).take(MAX_NODES) {
            *counts.entry(key.as_str()).or_insert(0usize) += 1;
        }
        let mut cache = SceneMeshCache::default();
        let models = keys
            .iter()
            .take(placements.len())
            .take(MAX_NODES)
            .enumerate()
            .filter_map(|(index, key)| {
                if counts.get(key.as_str()) != Some(&1) {
                    return None;
                }
                let transform = placements.transform(index)?;
                let rotation = Rotation3::from_matrix_eps(
                    &transform.linear,
                    1.0e-5,
                    24,
                    Rotation3::identity(),
                );
                self.place_fragment(
                    key,
                    true,
                    ScenePlacement::new(transform, rotation),
                    &mut cache,
                )
            })
            .take(limit);
        Self::from_parts(models)
    }

    fn place_fragment(
        &self,
        key: &str,
        authored: bool,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if key.is_empty() || key.len() > 256 {
            return None;
        }
        // A slash separates an outer placement key from a prior instance's
        // namespace. Escape public keys so literal slashes do not alias either.
        let namespace = scene_placement_namespace(key);
        self.place_fragment_in(&namespace, authored, placement, cache)
    }

    fn authored_placement(&self) -> Option<PlacementSource> {
        self.fragment
            .as_ref()
            .map(|nodes| PlacementSource::authored(nodes.clone()))
            .or_else(|| self.placement_source.as_deref().cloned())
    }

    fn has_authored_placement(&self) -> bool {
        self.fragment.is_some()
            || self.placement_source.is_some()
            || self
                .composition()
                .is_some_and(|scene| scene.has_authored_placement())
    }

    fn place_fragment_in(
        &self,
        namespace: &Arc<str>,
        authored: bool,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.place_fragments(namespace, authored, placement, cache);
        }
        let mut source = self.authored_placement()?;
        if authored {
            source.authored_keys.push(namespace.clone());
        }
        let key = self.nested_namespace(namespace);
        self.place_authored(source, (&key, Some(namespace)), placement, cache, None)
    }

    fn nested_namespace(&self, namespace: &Arc<str>) -> Arc<str> {
        if self.node_namespace.is_empty() {
            namespace.clone()
        } else {
            format!("{namespace}/{}", self.node_namespace).into()
        }
    }

    fn place_authored(
        &self,
        mut source: PlacementSource,
        (namespace, probe_namespace): (&Arc<str>, Option<&Arc<str>>),
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
        owner: Option<MountedItemId>,
    ) -> Option<Arc<Self>> {
        let transform = placement.transform.child(source.transform)?;
        let rotation = placement.rotation * source.rotation;
        source.transform = transform;
        source.rotation = rotation;
        source.appearance = placement.appearance.combine(source.appearance);
        let mut nodes = source.nodes.to_vec();
        let loaded_physics = if let Some((definitions, owner)) = source.physics.as_ref().zip(owner)
        {
            let loaded = LoadedPhysics::new(definitions, owner, transform, rotation)?;
            for link in nodes.iter_mut().filter_map(|node| node.physics.as_mut()) {
                loaded.scope_attachment(Arc::make_mut(link));
            }
            Some(Box::new(loaded))
        } else {
            None
        };
        for node in &mut nodes {
            if let Some(aim) = &mut node.aim {
                // Aim targets use authoring-scene coordinates even for nested nodes.
                aim.place(transform);
            }
            if !node.world_locked && !node.transform_parent().is_empty() {
                continue;
            }
            let Some(local) = transform.child(node.local) else {
                node.visible = false;
                continue;
            };
            node.position = transform.origin + transform.linear * node.position;
            if let Some(follow) = &mut node.follow {
                follow.offset = transform.linear * follow.offset;
            }
            node.rotation = rotation * node.rotation;
            node.local = local;
        }
        cache.poses.clear();
        cache.socket_poses.clear();
        let mut result = if nodes.iter().any(|node| node.physics.is_some()) {
            prepare_scene_with_physics(nodes, self.source_rows, true, cache, source.appearance)
        } else {
            prepare_nodes(nodes, self.source_rows, true, cache, source.appearance)
        };
        result.placement_source = Some(Box::new(source));
        result.loaded_physics = loaded_physics;
        result.spatial_particles.clone_from(&self.spatial_particles);
        result.spatial_lights.clone_from(&self.spatial_lights);
        result.spatial_fog.clone_from(&self.spatial_fog);
        result.spatial_sections.clone_from(&self.spatial_sections);
        result
            .model_bounds_targets
            .clone_from(&self.model_bounds_targets);
        result.row_keys = self.row_keys.clone();
        result.node_namespace = namespace.clone();
        result.spatial_reflections = self.spatial_reflections.as_ref().map(|probes| {
            probes
                .iter()
                .cloned()
                .map(|probe| probe.in_namespace(probe_namespace.unwrap_or(&result.node_namespace)))
                .collect()
        });
        result
            .scene_particle_surfaces
            .inherit(&self.scene_particle_surfaces);
        Some(Arc::new(result))
    }

    pub fn node_reference(&self, row: i64) -> String {
        let Ok(row) = u32::try_from(row) else {
            return String::new();
        };
        self.node_key(row)
            .map_or_else(String::new, |(key, namespace)| {
                format_node_reference(key, namespace)
            })
    }

    pub(super) fn node_key(&self, row: u32) -> Option<(crate::RowKey, &Arc<str>)> {
        if let Some(composition) = self.composition() {
            return composition.node_key(row);
        }
        Some(((*self.row_keys.get(row as usize)?)?, &self.node_namespace))
    }

    /// Resolves an opaque node reference to its current source row. Removed or
    /// ambiguous targets have no row in this snapshot.
    pub fn resolve_node(&self, reference: &str) -> i64 {
        let Some((key, namespace)) = parse_node_reference(reference) else {
            return -1;
        };
        self.resolve_node_key(key, namespace).map_or(-1, i64::from)
    }

    pub(super) fn resolve_node_key(&self, key: crate::RowKey, namespace: &str) -> Option<u32> {
        let mut result = None;
        self.match_node_key(key, namespace, 0, &mut result)
            .then_some(result)
            .flatten()
    }

    /// Resolve a set of opaque references in one pass over this scene snapshot.
    /// Missing and ambiguous references are omitted.
    #[doc(hidden)]
    pub fn resolve_nodes(&self, references: &[String]) -> Vec<u32> {
        if let [reference] = references {
            return u32::try_from(self.resolve_node(reference))
                .into_iter()
                .collect();
        }
        let mut matches = references
            .iter()
            .filter_map(|reference| parse_node_reference(reference))
            .map(|key| (key, (None, false)))
            .collect::<BTreeMap<_, _>>();
        if matches.is_empty() {
            return Vec::new();
        }
        for row in 0..self.source_rows {
            if let Some((key, namespace)) = self.node_key(row)
                && let Some((found, ambiguous)) = matches.get_mut(&(key, namespace.as_ref()))
            {
                *ambiguous |= found.replace(row).is_some();
            }
        }
        let mut rows = matches
            .into_values()
            .filter_map(|(row, ambiguous)| if ambiguous { None } else { row })
            .collect::<Vec<_>>();
        rows.sort_unstable();
        rows
    }

    fn match_node_key(
        &self,
        key: crate::RowKey,
        namespace: &str,
        offset: u32,
        result: &mut Option<u32>,
    ) -> bool {
        if let Some(composition) = self.composition() {
            return composition.match_node_key(key, namespace, offset, result);
        }
        if self.node_namespace.as_ref() == namespace
            && let Some(row) = self.row_keys.iter().position(|value| *value == Some(key))
        {
            if result.is_some() {
                return false;
            }
            *result = Some(offset + row as u32);
        }
        true
    }

    pub(crate) fn same_node_sources(&self, other: &Self) -> bool {
        match (self.composition(), other.composition()) {
            (Some(left), Some(right)) => left.same_node_sources(right),
            (None, None) => {
                self.row_keys == other.row_keys && self.node_namespace == other.node_namespace
            }
            _ => false,
        }
    }

    pub fn instance(&self, address: [i64; 3]) -> Instance3D {
        self.primary_geometry().instance(address)
    }

    /// Read the placement selected for a named camera.
    pub fn instance_camera(
        &self,
        camera: &str,
        viewport: Point2D,
        address: [i64; 3],
    ) -> Instance3D {
        self.camera(camera, [viewport.x.0, viewport.y.0])
            .map_or_else(Instance3D::default, |camera| {
                self.geometry(&camera).instance(address)
            })
    }

    /// Read the placement selected for an orbit camera.
    pub fn instance_orbit(
        &self,
        [yaw, pitch, distance]: [f64; 3],
        viewport: Point2D,
        address: [i64; 3],
    ) -> Instance3D {
        SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
            .map_or_else(Instance3D::default, |camera| {
                self.geometry(&camera).instance(address)
            })
    }

    /// Read a glTF node in the current world pose of the named scene row.
    pub fn scene_node(&self, object: &str, selector: &str) -> MeshNode3D {
        self.asset_node(object, |catalog| catalog.node(selector))
    }

    /// Read a glTF node by its original source index.
    pub fn scene_node_at(&self, object: &str, source: i64) -> MeshNode3D {
        self.asset_node(object, |catalog| catalog.node_at(source))
    }

    fn asset_node(
        &self,
        object: &str,
        select: impl FnOnce(&MeshNodeCatalog) -> MeshNode3D,
    ) -> MeshNode3D {
        self.find_frame(object)
            .and_then(|(_, frame, _)| frame.asset.as_deref())
            .and_then(|frame| frame.pose_node(select(&frame.catalog)))
            .unwrap_or_default()
    }

    /// World origin and two axes of a declarative 2D item.
    #[doc(hidden)]
    pub fn spatial_plane(&self, name: &str, units_per_pixel: f32) -> Option<[[f32; 3]; 3]> {
        self.spatial_plane_with_opacity(name, units_per_pixel)
            .map(|(axes, _)| axes)
    }

    pub(super) fn spatial_plane_with_opacity(
        &self,
        name: &str,
        units_per_pixel: f32,
    ) -> Option<([[f32; 3]; 3], f32)> {
        let (_, frame, _) = self.find_frame(name)?;
        if !frame.visible || !units_per_pixel.is_finite() || units_per_pixel <= 0.0 {
            return None;
        }
        let scale_axis = |axis: [f32; 3], scale: f32| -> [f32; 3] {
            (frame.linear * Vector3::from(axis) * scale).into()
        };
        Some((
            [
                frame.origin.into(),
                scale_axis([1.0, 0.0, 0.0], units_per_pixel),
                scale_axis([0.0, 1.0, 0.0], -units_per_pixel),
            ],
            frame.opacity.level(),
        ))
    }

    /// Convert a point between authored nodes. An empty endpoint means world space.
    pub fn map_position(&self, from: &str, to: &str, point: Point3D) -> Option<Point3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut point = Vector3::new(point.x, point.y, point.z);
        if from != to {
            if let Some((_, source, _)) = source {
                point = source.linear.cast::<f64>() * point + source.origin.cast::<f64>();
            }
            if let Some((_, destination, _)) = destination {
                point = destination.inverse.cast::<f64>() * (point - destination.origin.cast());
            }
        }
        finite_coordinates(point).map(|[x, y, z]| Point3D::new(x, y, z))
    }

    /// Convert a direction using inherited rotations, preserving its magnitude.
    pub fn map_direction(&self, from: &str, to: &str, direction: Vector3D) -> Option<Vector3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut direction = Vector3::new(direction.x, direction.y, direction.z);
        if from != to {
            if let Some((scene, source, _)) = source {
                direction = scene.node_rotation(source) * direction;
            }
            if let Some((scene, destination, _)) = destination {
                direction = scene
                    .node_rotation(destination)
                    .inverse_transform_vector(&direction);
            }
        }
        finite_coordinates(direction).map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    /// Convert a displacement using the complete affine basis of each endpoint.
    pub fn map_vector(&self, from: &str, to: &str, vector: Vector3D) -> Option<Vector3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut vector = Vector3::new(vector.x, vector.y, vector.z);
        if from != to {
            if let Some((_, source, _)) = source {
                vector = source.linear.cast::<f64>() * vector;
            }
            if let Some((_, destination, _)) = destination {
                vector = destination.inverse.cast::<f64>() * vector;
            }
        }
        finite_coordinates(vector).map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    /// Full affine map of a node's local coordinates into world space.
    pub fn node_transform(&self, id: &str) -> Option<super::Transform3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        let [x, y, z] = finite_coordinates(frame.origin.cast())?;
        let [basis_x, basis_y, basis_z] = std::array::from_fn(|axis| {
            let vector = frame.linear.column(axis).into_owned().cast::<f64>();
            Vector3D::new(vector.x, vector.y, vector.z)
        });
        Some(super::Transform3D::from_basis(
            Point3D::new(x, y, z),
            basis_x,
            basis_y,
            basis_z,
        ))
    }

    /// World-space position of the node's local origin, including its pivot.
    pub fn node_position(&self, id: &str) -> Option<Point3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        finite_coordinates(frame.origin.cast()).map(|[x, y, z]| Point3D::new(x, y, z))
    }

    /// Inherited rotation in world space, as used by direction mapping.
    pub fn node_orientation(&self, id: &str) -> Option<Quaternion3D> {
        let (scene, frame, _) = self.mapping_frame(id)?;
        Some(Quaternion3D::from_unit(scene.node_rotation(frame)))
    }

    /// Lengths of the node's three world basis vectors.
    pub fn node_scale(&self, id: &str) -> Option<Vector3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        let basis = frame.linear.cast::<f64>();
        finite_coordinates(Vector3::new(
            basis.column(0).norm(),
            basis.column(1).norm(),
            basis.column(2).norm(),
        ))
        .map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    pub(super) fn spatial_pose_at_row(&self, row: u32, name: &str) -> Option<super::SpatialPose> {
        let (model, frame) = self.frame_at_named_row(row, name)?;
        if !frame.visible {
            return None;
        }
        Some(super::SpatialPose::new(
            frame.origin.cast(),
            Quaternion3D::from_unit(model.node_rotation(frame)),
            frame.linear.cast(),
        ))
    }

    pub(super) fn spatial_camera_at_row(
        &self,
        row: u32,
        name: &str,
        viewport: [f64; 2],
    ) -> Option<SceneCamera> {
        let (model, frame) = self.frame_at_named_row(row, name)?;
        let camera = model.cameras.get(name)?;
        if !frame.visible || camera.row != frame.row || camera.imported_node.is_some() {
            return None;
        }
        SceneCamera::from_node(&camera.pose, viewport)
    }

    pub(super) fn frame_at_named_row(&self, row: u32, name: &str) -> Option<(&Self, &NodeFrame)> {
        if let Some(composition) = self.composition() {
            return composition.frame_at_named_row(row, name);
        }
        let frame = self.frames.get(name)?;
        (frame.row == row).then_some((self, frame))
    }

    /// Approximate world-space arc length of the named or stably referenced path.
    pub fn path_length(&self, path: &str) -> f64 {
        self.prepared_path(path)
            .map_or(0.0, super::path::PreparedPath::length)
    }

    /// Position along a path at its normalized world-space distance.
    pub fn path_position(&self, path: &str, progress: f64) -> Option<Point3D> {
        let (position, _) = self.prepared_path(path)?.sample(progress)?;
        let [x, y, z] = <[f32; 3]>::from(position).map(f64::from);
        Some(Point3D::new(x, y, z))
    }

    /// World-space unit tangent along a path at its normalized distance.
    pub fn path_tangent(&self, path: &str, progress: f64) -> Option<Vector3D> {
        let (_, tangent) = self.prepared_path(path)?.sample(progress)?;
        let [x, y, z] = <[f32; 3]>::from(tangent?).map(f64::from);
        Some(Vector3D::new(x, y, z))
    }

    fn prepared_path(&self, name: &str) -> Option<&super::path::PreparedPath> {
        let (_, frame, _) = self.find_frame(name)?;
        frame.visible.then_some(())?;
        frame.path.as_ref()?.prepared()
    }

    pub(super) fn planar_reflection(
        &self,
        name: &str,
        camera: &SceneCamera,
    ) -> Option<(Vector3<f32>, Vector3<f32>, f32)> {
        let (_, frame, offset) = self.find_frame(name)?;
        let bias = frame.reflection_clip_bias?;
        if !frame.visible
            || self.has_subtree_lods()
                && !self
                    .base_geometry(camera)
                    .node_visible(offset + frame.subtree[0])
        {
            return None;
        }
        // The local XY plane's normal transforms with inverse transpose,
        // including nonuniform scale inherited from a parent.
        let normal = frame
            .inverse
            .transpose()
            .column(2)
            .into_owned()
            .try_normalize(1e-8)?;
        Some((frame.origin, normal, bias))
    }

    fn mapping_endpoints(
        &self,
        from: &str,
        to: &str,
    ) -> Option<(Option<LocatedFrame<'_>>, Option<LocatedFrame<'_>>)> {
        let resolve = |id: &str| {
            if id.is_empty() {
                Some(None)
            } else {
                self.mapping_frame(id).map(Some)
            }
        };
        Some((resolve(from)?, resolve(to)?))
    }

    fn mapping_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        if let Some(parts) = self.composition()
            && !id.starts_with(NODE_REFERENCE_PREFIX)
        {
            parts.unique_frame(id).ok().flatten()
        } else {
            self.find_frame(id)
        }
    }

    fn find_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        if id.starts_with(NODE_REFERENCE_PREFIX) {
            return self.frame_at_row(u32::try_from(self.resolve_node(id)).ok()?);
        }
        match self.composition() {
            Some(parts) => parts.frame(id),
            None => self.frames.get(id).map(|frame| (self, frame, 0)),
        }
    }

    #[doc(hidden)]
    pub fn named_row(&self, name: &str) -> Option<i64> {
        if name.starts_with(NODE_REFERENCE_PREFIX) {
            let row = self.resolve_node(name);
            return (row >= 0).then_some(row);
        }
        match self.composition() {
            Some(parts) => parts.named_row(name),
            None => self.frames.get(name).map(|frame| i64::from(frame.row)),
        }
    }

    #[doc(hidden)]
    pub fn inspection_nodes(&self) -> Vec<SceneInspectionNode> {
        self.inspection_with_visibility(None)
    }

    #[doc(hidden)]
    pub fn inspection_nodes_for_camera(&self, camera: &SceneCamera) -> Vec<SceneInspectionNode> {
        self.inspection_with_visibility(Some((&self.base_geometry(camera), 0)))
    }

    fn inspection_with_visibility(
        &self,
        visibility: Option<(&SceneGeometry, u16)>,
    ) -> Vec<SceneInspectionNode> {
        let mut nodes = Vec::new();
        self.append_inspection_nodes(0, visibility, &mut nodes);
        nodes.sort_unstable_by_key(|node| node.row);
        nodes
    }

    fn append_inspection_nodes(
        &self,
        offset: u32,
        visibility: Option<(&SceneGeometry, u16)>,
        result: &mut Vec<SceneInspectionNode>,
    ) {
        if let Some(composition) = self.composition() {
            composition.append_inspection_nodes(offset, visibility, result);
            return;
        }
        result.extend(self.frames.iter().map(|(id, frame)| SceneInspectionNode {
            row: frame.row + offset,
            id: id.to_owned(),
            parent: frame.inspection_parent.map(|row| row + offset),
            kind: frame.inspection_kind,
            visible: frame.visible
                && visibility.is_none_or(|(geometry, scope)| {
                    geometry.node_visible(scope + frame.subtree[0])
                }),
            world_position: frame.origin.into(),
            details: frame.inspection.clone(),
        }));
    }

    #[doc(hidden)]
    pub fn inspection_source(&self, row: u32) -> Option<SceneInspectionSource> {
        let (_, frame, _) = self.frame_at_row(row)?;
        frame.inspection.as_ref()?.source.clone()
    }

    #[doc(hidden)]
    pub fn inspection_placement_keys(&self, row: u32) -> Option<&[Arc<str>]> {
        let (model, _, _) = self.frame_at_row(row)?;
        Some(
            model
                .placement_source
                .as_ref()
                .map_or(&[], |source| source.authored_keys.as_slice()),
        )
    }

    fn frame_at_row(&self, row: u32) -> Option<LocatedFrame<'_>> {
        if let Some(composition) = self.composition() {
            return composition.frame_at_row(row);
        }
        self.frames
            .values()
            .find(|frame| frame.row == row)
            .map(|frame| (self, frame, 0))
    }

    /// The pivot and bases used to edit the authored transform. Loaded
    /// roots keep the mount as their parent coordinate system.
    pub(super) fn edit_frame(&self, row: i64) -> Option<SceneEditFrame> {
        let (owner, frame, _) = self.frame_at_row(u32::try_from(row).ok()?)?;
        if !frame.visible || !frame.translation_editable {
            return None;
        }
        let (parent, rotation) = if frame.rotation_parent.is_empty() {
            owner.placement_source.as_deref().map_or(
                (Matrix3::identity(), frame.rotation),
                |mount| {
                    (
                        mount.transform.linear,
                        mount.rotation.inverse() * frame.rotation,
                    )
                },
            )
        } else {
            (
                owner.frames.get(&frame.rotation_parent)?.linear,
                frame.rotation,
            )
        };
        Some(SceneEditFrame {
            pivot: frame.origin + frame.linear * frame.pivot,
            parent,
            local: frame.linear,
            rotation,
            quaternion_rotation: frame.quaternion_rotation,
        })
    }

    fn node_rotation<'a>(&'a self, mut frame: &'a NodeFrame) -> UnitQuaternion<f64> {
        let mut rotation = UnitQuaternion::identity();
        loop {
            rotation =
                UnitQuaternion::from_rotation_matrix(&frame.rotation.cast::<f64>()) * rotation;
            let Some(parent) = self.frames.get(&frame.rotation_parent) else {
                break;
            };
            frame = parent;
        }
        rotation.renormalize();
        rotation
    }

    pub(crate) fn light_scope(&self, id: &str) -> Option<SceneLightScope> {
        let (_, frame, offset) = self.node_frame(id)?;
        let [first, last] = frame.subtree;
        Some(SceneLightScope::subtree(first, last).shifted(offset))
    }

    /// The generation status from the current scene snapshot.
    pub fn geometry_status(&self, id: &str) -> &'static str {
        self.find_frame(id)
            .map_or(GeometryStatus::Empty, |(_, frame, _)| frame.geometry_status)
            .name()
    }

    pub fn geometry_error(&self, id: &str) -> &'static str {
        self.find_frame(id)
            .map_or(GeometryStatus::Empty, |(_, frame, _)| frame.geometry_status)
            .error()
    }

    pub(crate) fn node_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        self.find_frame(id).filter(|(_, frame, _)| frame.visible)
    }

    pub(crate) fn particle_surface_frame(
        &self,
        id: &str,
    ) -> Option<(&[SceneObject], SceneLightScope, SceneTransform, u16)> {
        let (scene, frame, offset) = self.node_frame(id)?;
        let [first, last] = frame.subtree;
        Some((
            scene.source_geometry().objects(),
            SceneLightScope::subtree(first, last).shifted(offset),
            frame.transform(),
            offset,
        ))
    }

    pub(crate) fn particle_scene_surface(
        &self,
        shape: &Arc<crate::scene3d::particles::surface::ParticleSceneShape>,
    ) -> Option<crate::scene3d::particles::surface::SceneSurface> {
        self.scene_particle_surfaces.project(self, shape)
    }

    fn node_attachment(&self, parent: &str, selector: &str) -> Option<([[f32; 4]; 3], u16)> {
        let (_, frame, offset) = self.node_frame(parent)?;
        let (origin, linear) = if selector.is_empty() {
            (frame.origin, frame.linear)
        } else {
            let asset = frame.asset.as_deref()?;
            let ordinal = asset.catalog.selector_ordinal(selector)?;
            asset.world_axes(ordinal)?
        };
        let rows = std::array::from_fn(|row| {
            [
                linear[(row, 0)],
                linear[(row, 1)],
                linear[(row, 2)],
                origin[row],
            ]
        });
        Some((rows, frame.subtree[0] + offset))
    }

    pub(crate) fn rotate_node_direction<'a>(
        &'a self,
        mut frame: &'a NodeFrame,
        mut direction: Vector3<f32>,
    ) -> Vector3<f32> {
        loop {
            direction = frame.rotation * direction;
            let Some(parent) = self.frames.get(&frame.rotation_parent) else {
                break;
            };
            frame = parent;
        }
        direction.normalize()
    }
}

fn finite_coordinates(value: Vector3<f64>) -> Option<[f64; 3]> {
    let point = [value.x, value.y, value.z];
    point.into_iter().all(f64::is_finite).then_some(point)
}

fn local_scene_opacity(value: f64) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

/// Opacity of a branch or the difference between two sampled parent branches.
/// Track zeros separately so a nested attachment can recover when its parent
/// animates away from zero. Summing logs keeps long chains reversible.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct WorldOpacity {
    log_product: f64,
    zero_count: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BranchAppearance {
    opacity: WorldOpacity,
    visible: bool,
}

impl Default for BranchAppearance {
    fn default() -> Self {
        Self {
            opacity: WorldOpacity::default(),
            visible: true,
        }
    }
}

impl BranchAppearance {
    fn combine(self, child: Self) -> Self {
        Self {
            opacity: self.opacity.combine(child.opacity),
            visible: self.visible && child.visible,
        }
    }
}

impl WorldOpacity {
    fn local(opacity: f32) -> Self {
        if opacity == 0.0 {
            Self {
                zero_count: 1,
                ..Self::default()
            }
        } else if opacity == 1.0 {
            Self::default()
        } else {
            Self {
                log_product: f64::from(opacity).ln(),
                ..Self::default()
            }
        }
    }

    fn combine(self, child: Self) -> Self {
        Self {
            log_product: self.log_product + child.log_product,
            zero_count: self.zero_count + child.zero_count,
        }
    }

    fn difference_from(self, previous: Self) -> Self {
        Self {
            log_product: self.log_product - previous.log_product,
            zero_count: self.zero_count - previous.zero_count,
        }
    }

    fn level(self) -> f32 {
        if self.zero_count > 0 {
            0.0
        } else if self.log_product >= 0.0 {
            1.0
        } else {
            self.log_product.exp() as f32
        }
    }
}

impl Deref for SceneModel {
    type Target = [SceneObject];

    fn deref(&self) -> &Self::Target {
        self.primary_geometry()
    }
}

#[derive(Clone, Copy)]
struct WorldPose {
    transform: SceneTransform,
    rotation: Option<UnitQuaternion<f32>>,
    visible: bool,
    opacity: WorldOpacity,
    aimed: bool,
}

impl WorldPose {
    fn root(node: &SceneNode, track_cameras: bool, inherited: BranchAppearance) -> Self {
        Self {
            transform: node.local,
            visible: inherited.visible && node.visible,
            opacity: inherited.opacity.combine(WorldOpacity::local(node.opacity)),
            aimed: false,
            rotation: track_cameras.then(|| UnitQuaternion::from_rotation_matrix(&node.rotation)),
        }
    }

    fn child(self, node: &SceneNode, camera_ancestor: bool) -> Option<Self> {
        if node.world_locked {
            let inherited = BranchAppearance {
                opacity: self.opacity,
                visible: self.visible,
            };
            return Some(Self::root(node, camera_ancestor, inherited));
        }
        let transform = self.transform.child(node.local)?;
        let rotation = self
            .rotation
            .filter(|_| camera_ancestor)
            .map(|parent| parent * UnitQuaternion::from_rotation_matrix(&node.rotation));
        Some(Self {
            transform,
            rotation,
            visible: self.visible && node.visible,
            opacity: self.opacity.combine(WorldOpacity::local(node.opacity)),
            aimed: false,
        })
    }

    fn with_socket(mut self, socket: Option<&Option<SceneSocket>>) -> Option<Self> {
        if let Some(socket) = socket {
            let socket = (*socket)?;
            self.transform = self.transform.child(socket.transform)?;
            self.rotation = self.rotation.map(|rotation| rotation * socket.rotation);
        }
        Some(self)
    }
}

#[derive(Clone, Copy)]
enum Parent {
    Root,
    Node(usize),
    Invalid,
}

#[derive(Clone, Copy)]
enum Pose {
    Pending,
    Resolving,
    Unavailable,
    Ready(WorldPose),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MeshMount {
    world: SceneTransform,
    root: Option<SceneTransform>,
    instance_space: Option<MeshInstanceSpace>,
}

impl MeshMount {
    fn at(world: SceneTransform) -> Self {
        Self {
            world,
            root: None,
            instance_space: None,
        }
    }

    fn resolve(
        world: SceneTransform,
        root: Parent,
        prototype: Option<usize>,
        poses: &[Pose],
    ) -> Option<Self> {
        let root = match root {
            Parent::Root => return Some(Self::at(world)),
            Parent::Invalid => return None,
            Parent::Node(index) => match poses[index] {
                Pose::Ready(root) if root.visible => root.transform,
                _ => return None,
            },
        };
        if let Some(index) = prototype {
            let Pose::Ready(prototype) = poses[index] else {
                return None;
            };
            let model = prototype.transform.relative_to(root)?;
            Some(Self {
                root: Some(root),
                ..Self::at(world.child(model)?)
            })
        } else {
            Some(Self {
                world,
                root: Some(root),
                instance_space: Some(MeshInstanceSpace {
                    to_model: root.relative_to(world)?.matrix(),
                    to_root: world.relative_to(root)?.matrix(),
                }),
            })
        }
    }
}

fn scene_reference(name: &str, ids: &HashMap<&str, Option<usize>>) -> Parent {
    if name.is_empty() {
        Parent::Root
    } else {
        ids.get(name)
            .copied()
            .flatten()
            .map_or(Parent::Invalid, Parent::Node)
    }
}

pub(super) fn record_instance_data(value: Option<&Value>) -> Option<[f64; 4]> {
    let Some(Value::Record(data)) = value else {
        return None;
    };
    Some(
        xrack_syntax::builtins::SCENE_INSTANCE_DATA_FIELDS.map(|name| match data.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        }),
    )
}

fn node_indices(nodes: &[SceneNode]) -> HashMap<&str, Option<usize>> {
    let mut ids = HashMap::new();
    for (index, node) in nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.id.is_empty())
    {
        ids.entry(node.id.as_str())
            .and_modify(|entry| *entry = None)
            .or_insert(Some(index));
    }
    ids
}

fn resolve_prototypes(nodes: &mut [SceneNode], renderables: bool) -> Vec<Option<usize>> {
    if !nodes.iter().any(|node| !node.instance_of.is_empty()) {
        return Vec::new();
    }
    let ids = node_indices(nodes);
    let sources: Vec<_> = nodes
        .iter()
        .map(|node| {
            if node.instance_of.is_empty() || node.instance_template {
                return None;
            }
            let index = ids.get(node.instance_of.as_str()).copied().flatten()?;
            let source = &nodes[index];
            (source.instance_of.is_empty()
                && (!renderables
                    || source.mesh.is_some()
                    || source.collision_shapes.is_some()
                    || source.geometry_status != GeometryStatus::Empty))
                .then_some(index)
        })
        .collect();
    for (index, &source) in sources.iter().enumerate() {
        let Some(source) = source else { continue };
        let Ok([instance, prototype]) = nodes.get_disjoint_mut([index, source]) else {
            continue;
        };
        if instance.instance_root.is_empty() {
            instance.instance_root.clone_from(&prototype.instance_root);
        }
        if !renderables {
            continue;
        }
        instance.mesh = prototype.mesh.clone();
        instance.geometry_status = prototype.geometry_status;
        if instance.authored_skin.is_none() {
            instance.authored_skin.clone_from(&prototype.authored_skin);
        }
        if instance.collision_shapes.is_none() {
            instance.collision_shapes = prototype.collision_shapes.clone();
        }
        instance.appearance = prototype.appearance.clone();
        instance.animation = prototype.animation.clone();
        instance.node_catalog = prototype.node_catalog.clone();
        instance.morph_weights = prototype.morph_weights.clone();
        instance.prototype_row = Some(prototype.row);
    }
    sources
}

fn authored_palette(
    bindings: &[SceneSkinJoint],
    mesh: SceneTransform,
    ids: &HashMap<&str, Option<usize>>,
    poses: &[Pose],
) -> Option<JointPalette> {
    let mut seen = std::collections::BTreeSet::new();
    bindings
        .iter()
        .map(|joint| {
            let index = ids.get(joint.node.as_ref()).copied().flatten()?;
            if !seen.insert(index) {
                return None;
            }
            let Pose::Ready(world) = poses[index] else {
                return None;
            };
            let local = world.transform.relative_to(mesh)?;
            joint_rows(local.matrix() * joint.inverse_bind)
        })
        .collect::<Option<Vec<_>>>()
        .map(Into::into)
}

fn skin_compatible(asset: &MeshAsset, joints: usize) -> bool {
    matches!(
        asset,
        MeshAsset::Static(mesh) if mesh.skin_geometry().is_some_and(|skin| skin.joint_count <= joints)
    )
}

fn needs_scene_rotation(node: &SceneNode, renderables: bool) -> bool {
    node.camera.is_some()
        || node.mounts_asset_attachments()
            && (node.mesh.as_ref().is_some_and(MeshAsset::has_cameras)
                || renderables && node.mesh.as_ref().is_some_and(MeshAsset::has_lights))
}

fn rotation_ancestry(nodes: &[SceneNode], parents: &[Parent], renderables: bool) -> Vec<bool> {
    // Only view and imported light chains need a separate, scale-free orientation.
    let mut needed = vec![false; nodes.len()];
    for (mut index, _) in nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| needs_scene_rotation(node, renderables))
    {
        while !needed[index] {
            needed[index] = true;
            let Parent::Node(parent) = parents[index] else {
                break;
            };
            index = parent;
        }
    }
    needed
}

#[derive(Clone, Copy)]
struct SceneSocket {
    transform: SceneTransform,
    rotation: UnitQuaternion<f32>,
}

fn resolve_sockets(
    nodes: &[SceneNode],
    parents: &[Parent],
    prototypes: &[Option<usize>],
    cache: &mut SceneMeshCache,
) -> HashMap<usize, Option<SceneSocket>> {
    let mut sockets = HashMap::new();
    let mut resolved = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let Some(selector) = node.parent_node.as_deref() else {
            continue;
        };
        let socket = (|| {
            let Parent::Node(parent) = parents[index] else {
                return None;
            };
            let source = prototypes.get(parent).copied().flatten().unwrap_or(parent);
            let host = &nodes[source];
            let catalog = host.node_catalog.as_ref()?;
            let ordinal = catalog.selector_ordinal(selector)?;
            *resolved.entry((source, ordinal)).or_insert_with(|| {
                let asset = host.mesh.as_ref()?;
                let matrix = if let Some(rig) = asset.animated_primary() {
                    let key = (host.row, Arc::as_ptr(rig) as usize);
                    let pose = cache.socket_poses.entry(key).or_insert_with(|| {
                        Arc::new(rig.sample_pose(&host.animation, host.mounts_asset_attachments()))
                    });
                    *pose.matrices.get(ordinal)?.as_ref()?
                } else {
                    catalog.entries().get(ordinal)?.rest_matrix()
                };
                let transform = SceneTransform::identity().mesh_node(&matrix)?;
                let rotation = matrix_orientation(matrix)?;
                Some(SceneSocket {
                    transform,
                    rotation,
                })
            })
        })();
        sockets.insert(index, socket);
    }
    sockets
}

fn world_poses(
    nodes: &[SceneNode],
    parents: &[Parent],
    sockets: &HashMap<usize, Option<SceneSocket>>,
    track_rotation: bool,
    renderables: bool,
    appearance: BranchAppearance,
) -> Vec<Pose> {
    let rotation_nodes = if track_rotation {
        rotation_ancestry(nodes, parents, renderables)
    } else {
        Vec::new()
    };
    let tracks_rotation = |index| rotation_nodes.get(index).copied().unwrap_or(false);
    let mut poses = vec![Pose::Pending; nodes.len()];
    let mut trail = Vec::new();
    for index in 0..nodes.len() {
        if !matches!(poses[index], Pose::Pending) {
            continue;
        }
        let mut current = index;
        let mut inherited = loop {
            match poses[current] {
                Pose::Ready(world) => break Some(world),
                Pose::Unavailable | Pose::Resolving => break None,
                Pose::Pending => {}
            }
            let node = &nodes[current];
            match parents[current] {
                Parent::Root => {
                    let root = WorldPose::root(node, tracks_rotation(current), appearance);
                    poses[current] = Pose::Ready(root);
                    break Some(root);
                }
                Parent::Invalid => {
                    poses[current] = Pose::Unavailable;
                    break None;
                }
                Parent::Node(parent) => {
                    poses[current] = Pose::Resolving;
                    trail.push(current);
                    current = parent;
                }
            }
        };
        for child in trail.drain(..).rev() {
            inherited = inherited
                .and_then(|world| world.with_socket(sockets.get(&child)))
                .and_then(|world| world.child(&nodes[child], tracks_rotation(child)));
            poses[child] = inherited.map_or(Pose::Unavailable, Pose::Ready);
        }
    }
    poses
}

/// Number each subtree once, independently of draw order and camera LOD.
fn light_subtrees(parents: &[Parent]) -> Vec<[u16; 2]> {
    let root = parents.len();
    let mut children = vec![None; root + 1];
    let mut siblings = vec![None; root];
    for (index, parent) in parents.iter().enumerate().rev() {
        let parent = match parent {
            Parent::Root => root,
            Parent::Node(parent) => *parent,
            Parent::Invalid => continue,
        };
        siblings[index] = children[parent].replace(index);
    }

    let mut ranges = vec![[0; 2]; root];
    let mut stack = Vec::new();
    let mut child = children[root];
    let mut number = 0;
    while child.is_some() || !stack.is_empty() {
        if let Some(node) = child {
            number += 1;
            ranges[node][0] = number;
            stack.push(node);
            child = children[node];
        } else if let Some(node) = stack.pop() {
            ranges[node][1] = number;
            child = siblings[node];
        }
    }
    ranges
}

#[doc(hidden)]
pub fn model_nodes<T: Clone>(
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
) -> Arc<SceneModel> {
    prepare_model(model, project, true, (true, ScenePreparation::Mountable))
}

#[doc(hidden)]
pub fn model_cameras<T: Clone>(
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
) -> Arc<SceneModel> {
    prepare_model(model, project, false, (true, ScenePreparation::Geometry))
}

pub(crate) fn prepare_model<T: Clone>(
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
    renderables: bool,
    (observe_rows, preparation): (bool, ScenePreparation),
) -> Arc<SceneModel> {
    prepare_cached_model(
        None,
        model,
        project,
        renderables,
        (observe_rows, preparation),
    )
}

pub(super) fn prepare_cached_model<T: Clone>(
    rows: Option<&super::projection::ProjectedRows>,
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
    renderables: bool,
    (observe_rows, preparation): (bool, ScenePreparation),
) -> Arc<SceneModel> {
    let persistent =
        rows.filter(|_| observe_rows && renderables && preparation != ScenePreparation::Fragment);
    if let Some(cache) = persistent {
        let mut hierarchy = cache.hierarchy.take();
        let result = hierarchy.patch(model.structure_stamp_untracked(), |index, key| {
            cache.project(key, || project(model.row(index)?))
        });
        cache.hierarchy.replace(hierarchy);
        if let Some(scene) = result {
            return scene;
        }
    }
    let project_row = |index: usize, row: T| {
        let mut node = project(row)?;
        node.row = index as u32;
        Some(node)
    };
    let (source_rows, nodes): (_, Vec<_>) = if observe_rows {
        // A live model can change through another handle after this read.
        let count = model.len().min(MAX_NODES);
        let nodes = (0..count)
            .filter_map(|index| {
                let Some(cache) = rows else {
                    return project_row(index, model.row(index)?);
                };
                let key = model.row_key_untracked(index)?;
                let mut node = cache.project(key, || project(model.row(index)?))?;
                node.row = index as u32;
                Some(node)
            })
            .collect();
        (count, nodes)
    } else {
        let (_, rows) = model.inspect_rows(0, MAX_NODES, T::clone);
        let count = rows.len();
        let nodes = rows
            .into_iter()
            .enumerate()
            .filter_map(|(index, row)| project_row(index, row))
            .collect();
        (count, nodes)
    };
    let mut scene = if preparation == ScenePreparation::Fragment {
        SceneModel {
            source_rows: source_rows as u32,
            fragment: Some(nodes.into()),
            ..SceneModel::default()
        }
    } else {
        let mut meshes = SceneMeshCache::default();
        let placement_source = (preparation == ScenePreparation::Mountable)
            .then(|| Box::new(PlacementSource::authored(nodes.clone().into())));
        let mut scene = prepare_scene_with_physics(
            nodes,
            source_rows as u32,
            renderables,
            &mut meshes,
            BranchAppearance::default(),
        );
        scene.placement_source = placement_source;
        scene
    };
    // Inline prepared scenes can be reconstructed on each read. Their temporary
    // model row keys would invalidate otherwise identical composed scenes.
    if renderables && (observe_rows || preparation == ScenePreparation::Fragment) {
        scene.row_keys = (0..source_rows)
            .map(|row| model.row_key_untracked(row))
            .collect();
    }
    let scene = Arc::new(scene);
    if let Some(cache) = persistent {
        cache.remember(&scene);
    }
    scene
}

#[cfg(test)]
pub(super) fn prepare_spatial_nodes(
    nodes: Vec<SceneNode>,
    declarations: Option<Arc<PhysicsDeclarations>>,
) -> Arc<SceneModel> {
    project_spatial_nodes(nodes, declarations, None)
}

pub(super) fn project_spatial_nodes(
    mut nodes: Vec<SceneNode>,
    declarations: Option<Arc<PhysicsDeclarations>>,
    history: Option<&SpatialSamples>,
) -> Arc<SceneModel> {
    for (row, node) in nodes.iter_mut().enumerate() {
        node.row = row as u32;
    }
    let count = nodes.len() as u32;
    let keys = nodes.iter().map(|node| node.spatial_row_key).collect();
    let mut source = PlacementSource::authored(nodes.clone().into());
    source.physics = declarations;
    let mut cache = SceneMeshCache::default();
    if let Some(history) = history {
        cache.previous = history.0.take();
        cache.history = history.1.take();
    }
    let mut scene =
        prepare_scene_with_physics(nodes, count, true, &mut cache, BranchAppearance::default());
    if let Some(history) = history {
        // A single imported model can contain many internal instances.
        // Bound retention separately from the per-traversal entry limit.
        let mut remaining = 4096usize;
        cache.samples.retain(|_, (_, sample)| {
            if let Some(left) = remaining.checked_sub(sample.placements.len()) {
                remaining = left;
                true
            } else {
                false
            }
        });
        cache.history.rotate(cache.previous, &cache.samples);
        history.1.replace(cache.history);
        history.0.replace(cache.samples);
    }
    scene.placement_source = Some(Box::new(source));
    scene.row_keys = keys;
    Arc::new(scene)
}

fn prepare_scene_with_physics(
    nodes: Vec<SceneNode>,
    source_rows: u32,
    renderables: bool,
    cache: &mut SceneMeshCache,
    appearance: BranchAppearance,
) -> SceneModel {
    let bindings: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| node.physics.as_ref().map(|_| index))
        .collect();
    let original = (!bindings.is_empty()).then(|| nodes.clone());
    let mut scene = prepare_nodes(nodes, source_rows, renderables, cache, appearance);
    if let Some(nodes) = original {
        scene.physics = Some(Box::new(PhysicsScene {
            nodes,
            bindings,
            cache: Mutex::new(PhysicsSceneCache {
                meshes: std::mem::take(cache),
                projection: None,
            }),
        }));
    }
    scene
}

fn prepare_nodes(
    mut nodes: Vec<SceneNode>,
    source_rows: u32,
    renderables: bool,
    cache: &mut SceneMeshCache,
    appearance: BranchAppearance,
) -> SceneModel {
    cache.samples.clear();
    let mut alternatives: HashMap<String, Vec<LodLevel>> = HashMap::new();
    let mut has_authored_skin = false;
    let mut has_subtree_lods = false;
    nodes.retain_mut(|node| {
        if node.lod_of.is_empty() {
            has_authored_skin |= node.authored_skin.is_some();
            has_subtree_lods |= renderables && node.lod_switch;
            return true;
        }
        let threshold = if node.lod_min_distance.is_finite() && node.lod_min_distance > 0.0 {
            Some(LodThreshold::Distance(node.lod_min_distance))
        } else if node.lod_max_size.is_finite() && node.lod_max_size > 0.0 {
            Some(LodThreshold::Projected(node.lod_max_size))
        } else {
            None
        };
        if renderables
            && node.visible
            && let Some(threshold) = threshold
            && let Some(mesh) = node.mesh.take()
        {
            alternatives
                .entry(std::mem::take(&mut node.lod_of))
                .or_default()
                .push(LodLevel {
                    threshold,
                    mesh,
                    posed: OnceLock::new(),
                });
        }
        false
    });
    let scope_span = nodes.len() as u16;
    let has_instance_roots = nodes.iter().any(|node| !node.instance_root.is_empty());
    let has_sockets = nodes.iter().any(|node| node.parent_node.is_some());
    let prototypes = if renderables || has_instance_roots || has_sockets {
        resolve_prototypes(&mut nodes, renderables)
    } else {
        Vec::new()
    };
    let track_cameras = nodes.iter().any(|node| node.camera.is_some());
    let track_imported = renderables
        && nodes.iter().any(|node| {
            node.mounts_asset_attachments() && node.mesh.as_ref().is_some_and(MeshAsset::has_lights)
        });
    let track_imported_cameras = nodes.iter().any(|node| {
        node.mounts_asset_attachments() && node.mesh.as_ref().is_some_and(MeshAsset::has_cameras)
    });
    let mut imported_cameras = ImportedCameras::default();
    let mut imported_lights = None;
    let mut collision_rows = Vec::new();
    let mut hidden_collider_budget = MAX_NODES;
    if !track_cameras
        && !track_imported_cameras
        && nodes.iter().all(|row| {
            row.id.is_empty()
                && row.parent.is_empty()
                && row.parent_node.is_none()
                && row.instance_root.is_empty()
                && row.authored_skin.is_none()
                && !matches!(row.mesh, Some(MeshAsset::Lods(_)))
        })
    {
        let mut objects = Vec::new();
        if renderables {
            for mut node in nodes.into_iter().filter(|node| node.visible) {
                let world = WorldPose::root(&node, track_imported, appearance);
                collision_rows.extend(node.collision_row(
                    MeshMount::at(world.transform),
                    cache,
                    &mut hidden_collider_budget,
                ));
                node.append_scene(
                    (world, Some(MeshMount::at(world.transform))),
                    Some(&mut objects),
                    Some((&mut imported_lights, MAX_SCENE_LIGHTS)),
                    None,
                    None,
                    (cache, None),
                );
            }
        }
        return SceneModel {
            geometry: ModelGeometry::Prepared(SceneGeometry::new(objects, 0)),
            scene_particle_surfaces: Default::default(),
            collision_rows,
            collision_geometry: OnceLock::new(),
            cameras: BTreeMap::new(),
            first_camera: None,
            imported_lights: imported_lights.map(Arc::from),
            frames: HashMap::new(),
            spatial_panels: Box::default(),
            model_bounds_targets: None,
            lod_groups: Vec::new(),
            subtree_lods: None,
            lod_selection: SceneLodSelection::Primary,
            physics: None,
            loaded_physics: None,
            spatial_particles: None,
            spatial_lights: None,
            spatial_reflections: None,
            spatial_fog: None,
            decals: None,
            spatial_sections: None,
            source_rows,
            row_keys: Default::default(),
            node_namespace: Default::default(),
            fragment: None,
            placement_source: None,
            scope_span,
        };
    }
    let ids = node_indices(&nodes);
    let has_constraints = nodes
        .iter()
        .any(|node| node.aim.is_some() || node.follow.is_some());
    let needs_tree = has_sockets
        || has_constraints
        || has_subtree_lods
        || nodes.iter().any(|node| !node.transform_parent().is_empty());
    let parents: Vec<_> = if needs_tree {
        nodes
            .iter()
            .map(|node| {
                if node.parent_node.is_some() && node.parent.is_empty() {
                    Parent::Invalid
                } else {
                    scene_reference(node.transform_parent(), &ids)
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let sockets = if has_sockets {
        resolve_sockets(&nodes, &parents, &prototypes, cache)
    } else {
        HashMap::new()
    };
    let track_rotation = track_cameras || track_imported || track_imported_cameras;
    let (subtrees, mut poses) = if needs_tree {
        (
            light_subtrees(&parents),
            world_poses(
                &nodes,
                &parents,
                &sockets,
                track_rotation,
                renderables,
                appearance,
            ),
        )
    } else {
        // Each root occupies a single slot in row order. Named roots still
        // produce frames for picking, references and scoped lights.
        let poses = nodes
            .iter()
            .map(|node| {
                Pose::Ready(WorldPose::root(
                    node,
                    track_rotation && needs_scene_rotation(node, renderables),
                    appearance,
                ))
            })
            .collect();
        (Vec::new(), poses)
    };
    let subtree = |index: usize| {
        subtrees
            .get(index)
            .copied()
            .unwrap_or([(index + 1) as u16; 2])
    };
    let mut paths = if has_constraints {
        aim::resolve(&nodes, &parents, &sockets, &ids, &mut poses)
    } else {
        HashMap::new()
    };
    let mut subtree_lods = if has_subtree_lods {
        SubtreeLods::prepare(&nodes, &parents, &poses, &subtrees)
    } else {
        None
    };
    // Filter light candidates by the selected branch before using viewport slots.
    let light_limit = if subtree_lods.is_some() {
        MAX_NODES * MAX_SCENE_LIGHTS
    } else {
        MAX_SCENE_LIGHTS
    };
    let named_camera_owners = if track_imported_cameras {
        nodes
            .iter()
            .enumerate()
            .map(|(index, node)| ids.get(node.id.as_str()).copied().flatten() == Some(index))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let spatial_panels = nodes
        .iter()
        .filter(|node| node.inspection_kind == Some("Item2D"))
        .filter_map(|node| {
            Some((
                node.row,
                MountedItemId::from_spatial_row(node.spatial_row_key?)?,
            ))
        })
        .collect();
    let decals: Vec<_> = nodes
        .iter()
        .zip(&poses)
        .enumerate()
        .filter_map(|(index, (node, pose))| {
            let Pose::Ready(world) = pose else {
                return None;
            };
            let decal = node.decal.as_deref().filter(|_| world.visible)?;
            let target = decal.target.as_ref();
            let sibling = node
                .id
                .rsplit_once('/')
                .filter(|_| !target.contains('/'))
                .map(|(scope, _)| format!("{scope}/{target}"));
            let lookup = sibling
                .as_deref()
                .filter(|name| ids.contains_key(name))
                .unwrap_or(target);
            let receiver = ids
                .get(lookup)
                .copied()
                .flatten()
                .map(|index| nodes[index].row);
            Some(super::decal::PlacedDecal {
                decal: decal.clone(),
                receiver,
                rank: subtree(index)[0],
                transform: world.transform,
                color: node.color,
                opacity: world.opacity.level(),
                layers: node.layers,
                material: node.appearance.clone(),
            })
        })
        .collect();
    let named_frames = ids.iter().filter_map(|(&id, index)| {
        let index = (*index)?;
        let Pose::Ready(world) = poses[index] else {
            return None;
        };
        let node = &nodes[index];
        let aimed_rotation = world.rotation.filter(|_| world.aimed);
        Some((
            id.to_owned(),
            NodeFrame {
                row: node.row,
                origin: world.transform.origin,
                opacity: world.opacity,
                geometry_status: node.geometry_status,
                inspection_parent: match parents.get(index).copied() {
                    Some(Parent::Node(parent)) => nodes.get(parent).map(|node| node.row),
                    _ => None,
                },
                inspection_kind: node.inspection_kind.unwrap_or_else(|| {
                    if node.mesh.is_some() {
                        "Model3D"
                    } else if node.camera.is_some() {
                        "Camera3D"
                    } else {
                        "Node3D"
                    }
                }),
                inspection: node.inspection.clone(),
                reflection_clip_bias: node.reflection_clip_bias,
                path: node.path.as_deref().map(|path| {
                    Box::new(super::path::PathFrame::new(
                        path.clone(),
                        world.transform,
                        paths.remove(&index),
                    ))
                }),
                linear: world.transform.linear,
                inverse: world.transform.inverse,
                rotation: aimed_rotation.map_or_else(
                    || {
                        sockets
                            .get(&index)
                            .copied()
                            .flatten()
                            .filter(|_| !node.world_locked)
                            .map_or(node.rotation, |socket| {
                                socket.rotation.to_rotation_matrix() * node.rotation
                            })
                    },
                    |rotation| rotation.to_rotation_matrix(),
                ),
                rotation_parent: if node.world_locked || world.aimed {
                    String::new()
                } else {
                    node.transform_parent().to_owned()
                },
                pivot: node.pivot,
                quaternion_rotation: node.quaternion_rotation,
                translation_editable: !node.world_locked
                    && !world.aimed
                    && node.physics.is_none()
                    && node.parent_node.is_none(),
                visible: world.visible,
                subtree: subtree(index),
                asset: None,
            },
        ))
    });
    let mut frames = HashMap::with_capacity(ids.len());
    frames.extend(named_frames);
    let mut first_authored = None;
    let mut cameras = if track_cameras {
        nodes
            .iter()
            .zip(&poses)
            .enumerate()
            .filter_map(|(index, (node, pose))| {
                let Pose::Ready(world) = pose else {
                    return None;
                };
                if !world.visible {
                    return None;
                }
                let named = ids.get(node.id.as_str()).copied().flatten() == Some(index);
                let candidate = first_authored.is_none() && !node.instance_template;
                if !named && !candidate {
                    return None;
                }
                let settings = node.camera?;
                let mut rotation = world.rotation?;
                rotation.renormalize();
                let mut camera = CameraNode {
                    eye: world.transform.origin,
                    rotation,
                    settings,
                    lod_bias: node.camera_lod_bias,
                    layers: node.layers,
                };
                let target = frames
                    .get(&node.look_at)
                    .filter(|frame| frame.visible)
                    .map(|frame| {
                        let [x, y, z] = <[f32; 3]>::from(frame.origin).map(f64::from);
                        Point3D::new(x, y, z)
                    })
                    .or(node.look_at_point);
                if let Some(target) = target {
                    camera.aim_at(target, node.camera_up);
                }
                let entry = CameraEntry {
                    row: node.row,
                    imported_node: None,
                    pose: camera,
                };
                let name = named.then(|| Arc::<str>::from(node.id.as_str()));
                if candidate {
                    first_authored = Some(AutomaticCamera {
                        entry,
                        name: name.clone(),
                    });
                }
                name.map(|name| (name, entry))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let by_index: HashMap<_, _> = alternatives
        .into_iter()
        .filter_map(|(id, levels)| Some((ids.get(&*id).copied().flatten()?, levels)))
        .collect();
    let instance_roots: Vec<_> = if has_instance_roots && renderables {
        nodes
            .iter()
            .map(|node| scene_reference(&node.instance_root, &ids))
            .collect()
    } else {
        Vec::new()
    };
    let mut authored_skins: HashMap<_, _> = if renderables && has_authored_skin {
        nodes
            .iter()
            .zip(&poses)
            .enumerate()
            .filter_map(|(index, (node, pose))| {
                let (Some(AuthoredSkin::Joints(bindings)), Pose::Ready(world)) =
                    (&node.authored_skin, pose)
                else {
                    return None;
                };
                if !world.visible {
                    return None;
                }
                let root = instance_roots.get(index).copied().unwrap_or(Parent::Root);
                let prototype = prototypes.get(index).copied().flatten();
                let mount = MeshMount::resolve(world.transform, root, prototype, &poses)?;
                let palette = authored_palette(bindings, mount.world, &ids, &poses)?;
                skin_compatible(node.mesh.as_ref()?, palette.len())
                    .then_some((index, (mount, palette)))
            })
            .collect()
    } else {
        HashMap::new()
    };
    // Automatic rigid levels share one validated placement stream. Only
    // these homogeneous batches can preserve physical offsets lazily.
    let automatic_tables = nodes
        .iter()
        .any(|n| matches!(n.mesh, Some(MeshAsset::Lods(_))));
    let mut deferred = (renderables
        && !nodes.is_empty()
        && !has_subtree_lods
        && !has_sockets
        && !has_constraints
        && !has_authored_skin
        && by_index.is_empty()
        && nodes.iter().all(|node| {
            node.placements
                .as_ref()
                .is_some_and(|table| table.len() >= 128)
                && matches!(match &node.mesh{
                    Some(MeshAsset::Lods(levels)) if node.instancing_lod_factor.is_none() && node.lod_bias>0.=>Some(levels.primary()),
                    other=>other.as_ref(),
                }, Some(MeshAsset::Static(mesh)) if mesh.influences().is_none() && mesh.morph_geometry().is_none())
                && node.model_blend.is_none()
                && node.physics.is_none()
                && node.collision_shapes.is_none()
                && node.instance_of.is_empty()
                && node.instance_root.is_empty()
                && !node.instance_template
                && node.visible
                && node.opacity > 0.
                && node.decal.is_none()
        }))
    .then(Vec::new);
    // Preserve primary row order, including each replacement's position in it.
    let mut objects = Vec::new();
    let mut lod_groups = Vec::new();
    let mut table_rows = 0usize;
    if renderables || track_imported_cameras {
        for (index, (mut node, pose)) in nodes.into_iter().zip(poses.iter().copied()).enumerate() {
            if let Pose::Ready(world) = pose
                && world.visible
            {
                node.lighting_index = subtree(index)[0];
                node.opacity = world.opacity.level();
                if let Some(blend) = node
                    .model_blend
                    .as_mut()
                    .filter(|blend| blend.uses_scene_nodes())
                {
                    Arc::make_mut(blend).bind_scene_nodes(|name| {
                        if name.is_empty() {
                            return None;
                        }
                        if node.inspection_kind == Some("Model3D")
                            && !name.contains('/')
                            && let Some((parent, _)) = node.id.rsplit_once('/')
                        {
                            let sibling = format!("{parent}/{name}");
                            if let Some(frame) = frames.get(&sibling) {
                                return Some(frame.transform());
                            }
                        }
                        frames.get(name).map(NodeFrame::transform)
                    });
                }
                let prototype = prototypes.get(index).copied().flatten();
                let root = instance_roots.get(index).copied().unwrap_or(Parent::Root);
                let mount = if node.authored_skin.is_some() {
                    let Some((mount, palette)) = authored_skins.remove(&index) else {
                        continue;
                    };
                    node.authored_skin = Some(AuthoredSkin::Palette(palette));
                    Some(mount)
                } else {
                    MeshMount::resolve(world.transform, root, prototype, &poses)
                };
                // Stable triangle identities are part of the blend clock.
                let (levels, automatic) =
                    if renderables && mount.is_some() && node.model_blend.is_none() {
                        let primary = prototype.unwrap_or(index);
                        by_index.get(&primary).map_or_else(
                            || (node.automatic_levels(), true),
                            |levels| {
                                let levels = levels
                                    .iter()
                                    .filter(|level| {
                                        if let Some(AuthoredSkin::Palette(palette)) =
                                            &node.authored_skin
                                        {
                                            skin_compatible(&level.mesh, palette.len())
                                        } else {
                                            true
                                        }
                                    })
                                    .map(|level| LodLevel {
                                        threshold: level.threshold,
                                        mesh: level.mesh.clone(),
                                        posed: OnceLock::new(),
                                    })
                                    .collect();
                                (levels, false)
                            },
                        )
                    } else {
                        (Vec::new(), false)
                    };
                if renderables
                    && let Some(mount) = mount
                    && subtree_lods
                        .as_ref()
                        .is_none_or(|lod| lod.primary_contains(node.lighting_index))
                {
                    collision_rows.extend(node.collision_row(
                        mount,
                        cache,
                        &mut hidden_collider_budget,
                    ));
                }
                let mut candidate = mount
                    .filter(|_| !levels.is_empty())
                    .map(|mount| (node.clone(), mount, levels, automatic));
                let mut start = objects.len();
                let before_batches = deferred.as_ref().map_or(0, Vec::len);
                let cameras = named_camera_owners
                    .get(index)
                    .map(|&named| (&mut imported_cameras, named));
                let node_frame = if node.node_catalog.is_some() {
                    frames.get_mut(&node.id).map(|frame| &mut frame.asset)
                } else {
                    None
                };
                node.append_scene(
                    (world, mount),
                    renderables.then_some(&mut objects),
                    renderables.then_some((&mut imported_lights, light_limit)),
                    cameras,
                    node_frame,
                    (cache, deferred.as_mut()),
                );
                let mut end = objects.len();
                if automatic_tables
                    && let Some(batches) = deferred.as_mut()
                    && batches.len() > before_batches
                {
                    let batch = &mut batches[before_batches];
                    let count = batch.table.len();
                    // If any offset is uncertain, restore the ordinary expansion
                    // in source order. Previously validated ranges remain valid.
                    let metrics = if table_rows + count <= MAX_NODES {
                        deferred_lod_bounds(batch)
                    } else {
                        None
                    };
                    let mut accepted = false;
                    if let Some((bounds, radius)) = metrics {
                        if let Some((source, mount, levels, true)) = candidate.as_mut() {
                            levels.sort_by(|a, b| {
                                a.threshold.cutoff(1.).total_cmp(&b.threshold.cutoff(1.))
                            });
                            levels.dedup_by(|a, b| a.threshold == b.threshold);
                            if let Some(radius) = rigid_table_levels(
                                &mut batch.template,
                                source,
                                levels,
                                true,
                                radius,
                                true,
                            ) {
                                lod_groups.push(LodGroup {
                                    range: table_rows..table_rows + count,
                                    source: source.clone(),
                                    mount: *mount,
                                    levels: std::mem::take(levels),
                                    instance_radius: Some(radius),
                                    fixed_level: None,
                                    morph_error_scale: 1.,
                                    bounds,
                                });
                                accepted = true;
                            }
                        } else if candidate.is_none() {
                            accepted = true;
                        }
                    }
                    if accepted {
                        table_rows += count;
                        continue;
                    }
                    for (index, packet) in deferred.take().into_iter().flatten().enumerate() {
                        if index == before_batches {
                            start = objects.len();
                        }
                        SceneNode::expand_table(packet, &mut objects);
                    }
                    end = objects.len();
                }
                if let Some((mut source, mount, mut levels, automatic)) = candidate
                    && start < end
                {
                    if levels
                        .iter()
                        .any(|level| matches!(level.threshold, LodThreshold::Distance(_)))
                    {
                        levels.retain(|level| matches!(level.threshold, LodThreshold::Distance(_)));
                    }
                    levels.sort_by(|a, b| {
                        a.threshold.cutoff(1.0).total_cmp(&b.threshold.cutoff(1.0))
                    });
                    levels.dedup_by(|a, b| a.threshold == b.threshold);
                    // Keep only the selected level in the render key. Equivalent factors
                    // leave the posed geometry and cached viewport eligible for reuse.
                    let factor = source.instancing_lod_factor.take();
                    let fixed_level = if source.lod_bias == 0.0 {
                        Some(0)
                    } else {
                        factor.map(|factor| {
                            let step = (factor * levels.len() as f64).round() as usize;
                            // Levels are stored from coarsest to finest, preceded by the primary.
                            if step == 0 {
                                0
                            } else {
                                levels.len() + 1 - step
                            }
                        })
                    };
                    let morph_error_scale = if automatic && fixed_level.is_none() {
                        objects[start..end]
                            .iter()
                            .filter_map(SceneObject::morph_weights)
                            .flat_map(|weights| weights.iter().copied())
                            .map(|weight| f64::from(weight.abs()))
                            .fold(1.0, f64::max)
                    } else {
                        1.0
                    };
                    // The union and maximum per-copy size use the same posed box.
                    let mut radius = 0.0_f64;
                    let rigid_candidate = automatic && source.placements.is_some();
                    let mut bounds = objects[start].world_bounds();
                    if rigid_candidate {
                        radius = LodProjection::Orthographic(1.).size(bounds);
                    }
                    for object in &objects[start + 1..end] {
                        let next = object.world_bounds();
                        bounds = bounds.union(next);
                        if rigid_candidate {
                            radius = radius.max(LodProjection::Orthographic(1.).size(next));
                        }
                    }
                    let instance_radius = rigid_candidate
                        .then(|| {
                            rigid_table_levels(
                                &mut objects[start..end],
                                &source,
                                &levels,
                                fixed_level.is_none(),
                                radius,
                                false,
                            )
                        })
                        .flatten();
                    lod_groups.push(LodGroup {
                        instance_radius,
                        range: start..end,
                        source,
                        mount,
                        levels,
                        fixed_level,
                        morph_error_scale,
                        bounds,
                    });
                }
            }
        }
    }
    let mut first_camera = match (first_authored, imported_cameras.first) {
        (Some(authored), Some(imported)) => Some(if authored.entry.row <= imported.entry.row {
            authored
        } else {
            imported
        }),
        (authored, imported) => authored.or(imported),
    };
    for (id, camera) in imported_cameras.named {
        if let Some(camera) = camera {
            cameras.entry(id).or_insert(camera);
        }
    }
    if let Some(lods) = &mut subtree_lods {
        lods.resolve_local_cameras(&cameras);
    }
    if let Some(camera) = &mut first_camera
        && let Some(name) = &camera.name
        && cameras.get(name) != Some(&camera.entry)
    {
        camera.name = None;
    }
    SceneModel {
        geometry: match deferred {
            Some(batches) => ModelGeometry::Tables(TableScene {
                projected: OnceLock::new(),
                batches,
                expanded: OnceLock::new(),
            }),
            None => ModelGeometry::Prepared(SceneGeometry::new(objects, 0)),
        },
        scene_particle_surfaces: Default::default(),
        collision_rows,
        collision_geometry: OnceLock::new(),
        cameras,
        first_camera,
        imported_lights: imported_lights.map(Arc::from),
        frames,
        spatial_panels,
        model_bounds_targets: None,
        lod_selection: SceneLodSelection::for_groups(&lod_groups, subtree_lods.is_some()),
        lod_groups,
        subtree_lods,
        physics: None,
        loaded_physics: None,
        spatial_particles: None,
        spatial_lights: None,
        spatial_reflections: None,
        spatial_fog: None,
        decals: (!decals.is_empty()).then(|| decals.into()),
        spatial_sections: None,
        source_rows,
        row_keys: Default::default(),
        node_namespace: Default::default(),
        fragment: None,
        placement_source: None,
        scope_span,
    }
}

impl Node {
    /// Resolve rigid-body poses and place particle emitters in the same scene snapshot.
    #[doc(hidden)]
    pub fn prepare_scene_view(&mut self, follow_authored_model: bool) {
        if self.metadata.spatial.mounted_physics_source.is_none()
            && let Some(Value::SceneObjects(model)) = self.properties.get("model")
            && model.has_loaded_physics()
            && matches!(
                self.properties.get("physics-world"),
                Some(Value::PhysicsWorld3D(_))
            )
        {
            let model = model.clone();
            self.spatial_mut().mounted_physics_source = Some(model);
        }
        if (follow_authored_model
            || self.metadata.spatial.spatial_physics.is_some()
            || self.metadata.spatial.mounted_physics_source.is_some())
            && let (Some(Value::SceneObjects(model)), Some(Value::PhysicsWorld3D(world))) = (
                self.properties.get("model"),
                self.properties.get("physics-world"),
            )
            && let Some(model) = model.with_physics(world)
        {
            self.properties.insert("model", Value::SceneObjects(model));
        }
        self.prepare_particle_attachments();
        self.prepare_affector_attachments();
        self.prepare_particle_systems();
        self.prepare_physics_debug();
    }
}

#[doc(hidden)]
pub fn record_objects(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
    textures: impl Fn(&str) -> Option<crate::scene3d::TextureAsset3D>,
) -> Arc<SceneModel> {
    prepare_record_scene(
        list,
        imported,
        (textures, |_| None, |_| None),
        (true, true, ScenePreparation::Mountable),
        &SceneMeshInputs::default(),
        (&CameraMatrixCache::new(), &SceneRecordColumns::new()),
        Default::default(),
    )
}

#[doc(hidden)]
pub fn record_cameras(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Arc<SceneModel> {
    prepare_record_scene(
        list,
        imported,
        (|_| None, |_| None, |_| None),
        (false, true, ScenePreparation::Geometry),
        &SceneMeshInputs::default(),
        (&CameraMatrixCache::new(), &SceneRecordColumns::new()),
        Default::default(),
    )
}

// Scene object projection queries the same fields for many rows and
// frames, even when the originating record lists are temporary.
macro_rules! scene_node_fields {
    ($($field:ident => $name:literal),* $(,)?) => {
        #[derive(Clone, Copy)]
        #[repr(usize)]
        enum SceneNodeField { $($field),* }
        const SCENE_NODE_FIELD_COUNT: usize = [$($name),*].len();
        const SCENE_NODE_FIELDS: [&str; SCENE_NODE_FIELD_COUNT] = [$($name),*];
    };
}

scene_node_fields! {
    Animation => "animation",
    AnimationBlend => "animation-blend",
    AnimationLayers => "animation-layers",
    AnimationLoop => "animation-loop",
    AnimationNodeOverrides => "animation-node-overrides",
    AnimationTime => "animation-time",
    AnimationTo => "animation-to",
    AnimationToLoop => "animation-to-loop",
    AnimationToTime => "animation-to-time",
    BakeRole => "bake-role",
    CameraBottom => "camera-bottom",
    CameraClipNormal => "camera-clip-normal",
    CameraClipSpace => "camera-clip-space",
    CameraFar => "camera-far",
    CameraFov => "camera-fov",
    CameraFovAxis => "camera-fov-axis",
    CameraFrustumCulling => "camera-frustum-culling",
    CameraHeight => "camera-height",
    CameraKind => "camera-kind",
    CameraLeft => "camera-left",
    CameraLodBias => "camera-lod-bias",
    CameraLookAt => "camera-look-at",
    CameraLookAtPoint => "camera-look-at-point",
    CameraNear => "camera-near",
    CameraProjection => "camera-projection",
    CameraReverseDepth => "camera-reverse-depth",
    CameraRight => "camera-right",
    CameraTop => "camera-top",
    CameraUp => "camera-up",
    CameraWidth => "camera-width",
    CastsReflections => "casts-reflections",
    CastsShadow => "casts-shadow",
    Collidable => "collidable",
    CollisionShapes => "collision-shapes",
    Color => "color",
    DepthBias => "depth-bias",
    Geometry => "geometry",
    Id => "id",
    ImportedCameraOverrides => "imported-camera-overrides",
    ImportedLightOverrides => "imported-light-overrides",
    InstanceCountOverride => "instance-count-override",
    InstanceData => "instance-data",
    InstanceDepthSorting => "instance-depth-sorting",
    InstanceHasTransparency => "instance-has-transparency",
    InstanceOf => "instance-of",
    InstanceRoot => "instance-root",
    InstanceShadowBoundsMax => "instance-shadow-bounds-max",
    InstanceShadowBoundsMin => "instance-shadow-bounds-min",
    InstanceStartIndex => "instance-start-index",
    InstanceTable => "instance-table",
    InstanceTemplate => "instance-template",
    InstancingLodFactor => "instancing-lod-factor",
    InstancingLodMax => "instancing-lod-max",
    InstancingLodMin => "instancing-lod-min",
    Layers => "layers",
    Lightmap => "lightmap",
    LightmapHeight => "lightmap-height",
    LightmapIntensity => "lightmap-intensity",
    LightmapMode => "lightmap-mode",
    LightmapSize => "lightmap-size",
    LightmapTexelsPerUnit => "lightmap-texels-per-unit",
    LightmapU => "lightmap-u",
    LightmapV => "lightmap-v",
    LightmapWidth => "lightmap-width",
    LodBias => "lod-bias",
    LodCamera => "lod-camera",
    LodFadeDistance => "lod-fade-distance",
    LodMaxSize => "lod-max-size",
    LodMinDistance => "lod-min-distance",
    LodOf => "lod-of",
    LodSwitch => "lod-switch",
    LookAt => "look-at",
    LookAtPoint => "look-at-point",
    LookAtUp => "look-at-up",
    Material => "material",
    MaterialSlots => "material-slots",
    MaterialVariant => "material-variant",
    Mesh => "mesh",
    MeshAsset => "mesh-asset",
    MorphWeights => "morph-weights",
    MotionVectorEnabled => "motion-vector-enabled",
    MotionVectorScale => "motion-vector-scale",
    Opacity => "opacity",
    Orientation => "orientation",
    Parent => "parent",
    ParentNode => "parent-node",
    PhysicsBody => "physics-body",
    Pickable => "pickable",
    Pitch => "pitch",
    PivotX => "pivot-x",
    PivotY => "pivot-y",
    PivotZ => "pivot-z",
    RandomInstances => "random-instances",
    ReceivesReflections => "receives-reflections",
    ReceivesShadow => "receives-shadow",
    Roll => "roll",
    ScaleX => "scale-x",
    ScaleY => "scale-y",
    ScaleZ => "scale-z",
    SkinJoints => "skin-joints",
    Trigger => "trigger",
    Visible => "visible",
    X => "x",
    Y => "y",
    Yaw => "yaw",
    Z => "z",
}

pub(super) struct SceneRecordColumns(crate::record::RecordColumns<SCENE_NODE_FIELD_COUNT>);

impl SceneRecordColumns {
    pub(super) const fn new() -> Self {
        Self(crate::record::RecordColumns::new(SCENE_NODE_FIELDS))
    }
}

impl Default for SceneRecordColumns {
    fn default() -> Self {
        Self::new()
    }
}

#[doc(hidden)]
pub fn record_scene_geometry<'a>(
    geometry: &'a RecordValue,
    mesh_inputs: &SceneMeshInputs,
    renderables: bool,
    text_fonts: crate::scene3d::SceneTextFonts<'a>,
) -> Option<SceneGeometryInput<'a>> {
    if let Some(Value::RecordList(vertices)) = geometry.field("vertices") {
        let indices = match geometry.field("indices") {
            Some(Value::IntModel(indices)) => SceneMeshIndices::Model(indices),
            Some(Value::IntList(indices)) => SceneMeshIndices::Slice(indices),
            _ => SceneMeshIndices::Sequential,
        };
        let subsets = match geometry.field("subsets") {
            Some(Value::RecordList(subsets)) => {
                mesh_inputs.subsets(subsets.model(), SceneMeshSubset::from_record)
            }
            _ => Some(Vec::new()),
        };
        let topology = match geometry.field("topology") {
            Some(Value::String(name)) => name.as_str(),
            None => "",
            _ => return Some(SceneGeometryInput::Authored(None)),
        };
        let model = |name| match geometry.field(name) {
            Some(Value::RecordList(rows)) => Some(rows.model()),
            _ => None,
        };
        let weights = model("skin-weights");
        let deltas = model("morph-deltas");
        if weights.is_some() || deltas.is_some() {
            mesh_inputs.deformed_geometry(
                vertices.model(),
                indices,
                (topology, subsets),
                SceneMeshVertex::from_record,
                (weights, SceneSkinWeight::from_record),
                (deltas, record_morph_delta),
            )
        } else {
            mesh_inputs.geometry(
                vertices.model(),
                indices,
                (topology, subsets),
                SceneMeshVertex::from_record,
            )
        }
    } else {
        SceneParametricGeometry::from_record(geometry, text_fonts)
            .map(|shape| mesh_inputs.parametric_geometry(shape, renderables))
    }
}

pub(super) fn prepare_record_scene(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
    (textures, shaders, probes): (
        impl Fn(&str) -> Option<crate::scene3d::TextureAsset3D>,
        impl Fn(&str) -> Option<Arc<str>>,
        impl Fn(&str) -> Option<Arc<crate::scene3d::EnvironmentProbe>>,
    ),
    (renderables, observe_rows, preparation): (bool, bool, ScenePreparation),
    mesh_inputs: &SceneMeshInputs,
    (camera_matrices, fields): (&CameraMatrixCache, &SceneRecordColumns),
    text_fonts: crate::scene3d::SceneTextFonts<'_>,
) -> Arc<SceneModel> {
    prepare_cached_model(
        mesh_inputs.rows.as_ref(),
        list.model(),
        |row| {
            let slots = fields.0.select(&row);
            let field = |name: SceneNodeField| row.field_at(slots[name as usize]);
            let number = |name| match field(name)? {
                Value::Float(value) => Some(*value),
                _ => None,
            };
            let string = |name| match field(name)? {
                Value::String(value) => Some(value.as_str()),
                _ => None,
            };
            let enabled = |name| field(name) != Some(&Value::Bool(false));
            let Value::Color(color) = field(SceneNodeField::Color)? else {
                return None;
            };
            let morph_weights: Vec<_> = match (renderables, field(SceneNodeField::MorphWeights)) {
                (true, Some(Value::Record(weights))) => weights
                    .fields()
                    .filter_map(|(name, value)| match value {
                        Value::Float(value) => Some((name, *value)),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let instance_of = string(SceneNodeField::InstanceOf).unwrap_or_default();
            let geometry = if instance_of.is_empty() {
                match field(SceneNodeField::Geometry) {
                    Some(Value::Record(geometry)) => {
                        record_scene_geometry(geometry, mesh_inputs, renderables, text_fonts)
                    }
                    _ => None,
                }
            } else {
                None
            };
            SceneNodeDefinition {
                id: string(SceneNodeField::Id)?.to_owned(),
                parent: string(SceneNodeField::Parent)
                    .unwrap_or_default()
                    .to_owned(),
                parent_node: string(SceneNodeField::ParentNode)
                    .unwrap_or_default()
                    .to_owned(),
                physics_body: string(SceneNodeField::PhysicsBody).unwrap_or_default(),
                mesh: string(SceneNodeField::Mesh).unwrap_or_default(),
                mesh_asset: match field(SceneNodeField::MeshAsset) {
                    Some(Value::MeshAsset3D(asset)) => Some(asset),
                    _ => None,
                },
                geometry,
                skin_joints: match field(SceneNodeField::SkinJoints) {
                    Some(Value::RecordList(joints)) => prepare_scene_skin_joints(
                        mesh_inputs,
                        joints.model(),
                        SceneSkinJoint::from_record,
                    ),
                    _ => None,
                },
                collision_shapes: match (renderables, field(SceneNodeField::CollisionShapes)) {
                    (true, Some(Value::RecordList(shapes))) => {
                        prepare_collision_shapes(mesh_inputs, shapes.model(), |shape| {
                            SceneCollisionShape::from_record(shape, &imported)
                        })
                    }
                    _ => None,
                },
                material_variant: string(SceneNodeField::MaterialVariant).unwrap_or_default(),
                instance_of: instance_of.to_owned(),
                instance_root: string(SceneNodeField::InstanceRoot)
                    .unwrap_or_default()
                    .to_owned(),
                instance_data: record_instance_data(field(SceneNodeField::InstanceData)),
                instance_template: field(SceneNodeField::InstanceTemplate)
                    == Some(&Value::Bool(true)),
                instance_table: match field(SceneNodeField::InstanceTable) {
                    Some(Value::InstanceTable3D(table)) if renderables => table.clone(),
                    _ => InstanceTable3D::default(),
                },
                instance_start_index: match field(SceneNodeField::InstanceStartIndex) {
                    Some(Value::Int(index)) => *index,
                    _ => 0,
                },
                instance_count_override: match field(SceneNodeField::InstanceCountOverride) {
                    Some(Value::Int(count)) => *count,
                    _ => -1,
                },
                instance_has_transparency: field(SceneNodeField::InstanceHasTransparency)
                    == Some(&Value::Bool(true)),
                instance_depth_sorting: field(SceneNodeField::InstanceDepthSorting)
                    == Some(&Value::Bool(true)),
                instance_shadow_bounds: match (
                    field(SceneNodeField::InstanceShadowBoundsMin),
                    field(SceneNodeField::InstanceShadowBoundsMax),
                ) {
                    (Some(Value::Vector3D(min)), Some(Value::Vector3D(max))) => Some([*min, *max]),
                    _ => None,
                },
                random_instances: match (renderables, field(SceneNodeField::RandomInstances)) {
                    (true, Some(Value::Record(settings))) => {
                        Some(SceneRandomInstances::from_record(settings))
                    }
                    _ => None,
                },
                imported_camera_overrides: match field(SceneNodeField::ImportedCameraOverrides) {
                    Some(Value::RecordList(rows)) => prepare_imported_node_overrides(
                        mesh_inputs,
                        rows.model(),
                        ImportedCameraOverride::from_record,
                    ),
                    _ => Vec::new(),
                },
                imported_light_overrides: match field(SceneNodeField::ImportedLightOverrides) {
                    Some(Value::RecordList(rows)) => prepare_imported_node_overrides(
                        mesh_inputs,
                        rows.model(),
                        ImportedLightOverride::from_record,
                    ),
                    _ => Vec::new(),
                },
                animation: MeshAnimationBlend {
                    from: MeshPlayback {
                        clip: string(SceneNodeField::Animation)
                            .unwrap_or_default()
                            .to_owned(),
                        time: number(SceneNodeField::AnimationTime).unwrap_or(0.0),
                        looping: field(SceneNodeField::AnimationLoop) == Some(&Value::Bool(true)),
                    },
                    to: MeshPlayback {
                        clip: string(SceneNodeField::AnimationTo)
                            .unwrap_or_default()
                            .to_owned(),
                        time: number(SceneNodeField::AnimationToTime).unwrap_or(0.0),
                        looping: field(SceneNodeField::AnimationToLoop) == Some(&Value::Bool(true)),
                    },
                    weight: number(SceneNodeField::AnimationBlend).unwrap_or(0.0),
                    layers: match field(SceneNodeField::AnimationLayers) {
                        Some(Value::RecordList(layers)) => prepare_animation_layers(
                            mesh_inputs,
                            layers.model(),
                            MeshAnimationLayer::from_record,
                        ),
                        _ => Arc::from([]),
                    },
                    node_overrides: match field(SceneNodeField::AnimationNodeOverrides) {
                        Some(Value::RecordList(overrides)) => prepare_animation_node_overrides(
                            mesh_inputs,
                            overrides.model(),
                            MeshAnimationNodeOverride::from_record,
                        ),
                        _ => Arc::default(),
                    },
                },
                morph_weights: &morph_weights,
                model_blend: crate::scene3d::particles::model_blend::record_model_blend(&row),
                position: [
                    number(SceneNodeField::X)?,
                    number(SceneNodeField::Y)?,
                    number(SceneNodeField::Z)?,
                ],
                scale: [
                    number(SceneNodeField::ScaleX)?,
                    number(SceneNodeField::ScaleY)?,
                    number(SceneNodeField::ScaleZ)?,
                ],
                angles: [
                    number(SceneNodeField::Yaw)?,
                    number(SceneNodeField::Pitch)?,
                    number(SceneNodeField::Roll)?,
                ],
                orientation: match field(SceneNodeField::Orientation) {
                    Some(Value::Quaternion3D(value)) => Some(*value),
                    _ => None,
                },
                pivot: [
                    SceneNodeField::PivotX,
                    SceneNodeField::PivotY,
                    SceneNodeField::PivotZ,
                ]
                .map(|name| number(name).unwrap_or(0.0)),
                visible: enabled(SceneNodeField::Visible),
                opacity: number(SceneNodeField::Opacity).unwrap_or(1.0),
                look_at: string(SceneNodeField::CameraLookAt)
                    .unwrap_or_default()
                    .to_owned(),
                look_at_point: match field(SceneNodeField::CameraLookAtPoint) {
                    Some(Value::Point3D(point)) => Some(*point),
                    _ => None,
                },
                camera_up: match field(SceneNodeField::CameraUp) {
                    Some(Value::Vector3D(up)) => Some(*up),
                    _ => None,
                },
                aim_target: string(SceneNodeField::LookAt).unwrap_or_default(),
                aim_point: match field(SceneNodeField::LookAtPoint) {
                    Some(Value::Point3D(point)) => Some(*point),
                    _ => None,
                },
                aim_up: match field(SceneNodeField::LookAtUp) {
                    Some(Value::Vector3D(up)) => Some(*up),
                    _ => None,
                },
                camera: string(SceneNodeField::CameraKind)
                    .filter(|kind| !kind.is_empty())
                    .and_then(|kind| {
                        if kind == "custom" {
                            let Value::Record(matrix) = field(SceneNodeField::CameraProjection)?
                            else {
                                return None;
                            };
                            return SceneCameraSettings::custom_from_record(
                                matrix,
                                string(SceneNodeField::CameraClipSpace).unwrap_or_default(),
                                camera_matrices,
                            );
                        }
                        SceneCameraSettings::from_record(
                            kind,
                            number(SceneNodeField::CameraFov).unwrap_or(45.0),
                            number(SceneNodeField::CameraHeight).unwrap_or(10.0),
                            number(SceneNodeField::CameraNear).unwrap_or(0.1),
                            number(SceneNodeField::CameraFar).unwrap_or(100.0),
                            [
                                SceneNodeField::CameraLeft,
                                SceneNodeField::CameraRight,
                                SceneNodeField::CameraBottom,
                                SceneNodeField::CameraTop,
                            ]
                            .map(number),
                            number(SceneNodeField::CameraWidth),
                        )
                        .and_then(|settings| {
                            let normal = match field(SceneNodeField::CameraClipNormal) {
                                Some(Value::Vector3D(normal)) => Some(*normal),
                                _ => None,
                            };
                            settings
                                .with_fov_axis(
                                    string(SceneNodeField::CameraFovAxis).unwrap_or_default(),
                                )?
                                .with_clip_normal(normal)
                        })
                    })
                    .map(|settings| {
                        let culling = match field(SceneNodeField::CameraFrustumCulling) {
                            Some(Value::Bool(enabled)) => Some(*enabled),
                            _ => None,
                        };
                        settings
                            .with_reverse_depth(
                                field(SceneNodeField::CameraReverseDepth)
                                    == Some(&Value::Bool(true)),
                            )
                            .with_frustum_culling(culling)
                    }),
                color: *color,
                depth_bias: number(SceneNodeField::DepthBias).unwrap_or_default(),
                motion_vector_enabled: enabled(SceneNodeField::MotionVectorEnabled),
                motion_vector_scale: number(SceneNodeField::MotionVectorScale).unwrap_or(1.0),
                instancing_lod_range: [
                    number(SceneNodeField::InstancingLodMin).unwrap_or(0.0),
                    number(SceneNodeField::InstancingLodMax).unwrap_or(-1.0),
                ],
                instancing_lod_factor: number(SceneNodeField::InstancingLodFactor).unwrap_or(-1.0),
                material: match (renderables, field(SceneNodeField::Material)) {
                    (true, Some(style)) => crate::scene3d::SceneMaterial::from_value(
                        style, &textures, &shaders, &probes,
                    ),
                    _ => None,
                },
                material_slots: match (renderables, field(SceneNodeField::MaterialSlots)) {
                    (true, Some(Value::Record(palette))) => {
                        crate::scene3d::SceneMaterialBinding::palette_from_record(
                            palette, &textures, &shaders, &probes,
                        )
                    }
                    _ => Vec::new(),
                },
                lightmap: field(SceneNodeField::Lightmap).and_then(|image| {
                    BakedLightmap::from_value(
                        image,
                        string(SceneNodeField::LightmapMode).unwrap_or_default(),
                        number(SceneNodeField::LightmapIntensity).unwrap_or(1.0),
                        [
                            number(SceneNodeField::LightmapU).unwrap_or(0.0),
                            number(SceneNodeField::LightmapV).unwrap_or(0.0),
                            number(SceneNodeField::LightmapWidth).unwrap_or(1.0),
                            number(SceneNodeField::LightmapHeight).unwrap_or(1.0),
                        ],
                    )
                }),
                bake_role: string(SceneNodeField::BakeRole).unwrap_or_default(),
                lightmap_resolution: LightmapResolution::from_settings(
                    match field(SceneNodeField::LightmapSize) {
                        Some(Value::Int(size)) => *size,
                        _ => 0,
                    },
                    number(SceneNodeField::LightmapTexelsPerUnit).unwrap_or(0.0),
                ),
                casts_shadow: enabled(SceneNodeField::CastsShadow),
                receives_shadow: enabled(SceneNodeField::ReceivesShadow),
                receives_reflections: enabled(SceneNodeField::ReceivesReflections),
                casts_reflections: enabled(SceneNodeField::CastsReflections),
                layers: match field(SceneNodeField::Layers) {
                    Some(Value::Int(layers)) => *layers as u64,
                    _ => MAIN_LAYER,
                },
                pickable: enabled(SceneNodeField::Pickable),
                collidable: enabled(SceneNodeField::Collidable),
                trigger: field(SceneNodeField::Trigger) == Some(&Value::Bool(true)),
                lod_switch: field(SceneNodeField::LodSwitch) == Some(&Value::Bool(true)),
                lod_camera: string(SceneNodeField::LodCamera)
                    .unwrap_or_default()
                    .to_owned(),
                lod_fade_distance: number(SceneNodeField::LodFadeDistance),
                lod_of: string(SceneNodeField::LodOf).unwrap_or_default().to_owned(),
                lod_max_size: match field(SceneNodeField::LodMaxSize) {
                    Some(Value::Length(length)) => length.0,
                    _ => 0.0,
                },
                lod_min_distance: number(SceneNodeField::LodMinDistance).unwrap_or_default(),
                lod_bias: number(SceneNodeField::LodBias).unwrap_or(1.0),
                camera_lod_bias: number(SceneNodeField::CameraLodBias).unwrap_or(1.0),
            }
            .prepare(&imported, renderables)
        },
        renderables,
        (observe_rows, preparation),
    )
}

#[cfg(test)]
mod preparation_tests {
    use super::*;

    #[test]
    fn mounted_pose_history_reuses_local_samples_but_not_placements_or_reloaded_rigs() {
        use crate::scene3d::mesh::animation::{
            MeshAnimationClip, MeshAnimationNode, MeshAnimationProperty, MeshAnimationTrack,
            MeshInterpolation, MeshNodeTransform,
        };
        let asset = || {
            Arc::new(
                AnimatedMesh::new(
                    vec![Mesh3D::Box],
                    vec![MeshAnimationNode {
                        source_node: 0,
                        parent: None,
                        mesh: Some(0),
                        skin: None,
                        morph_weights: Default::default(),
                        instances: None,
                        transform: MeshNodeTransform::Trs {
                            translation: [0.; 3],
                            rotation: [0., 0., 0., 1.],
                            scale: [1.; 3],
                        },
                    }],
                    vec![MeshAnimationClip {
                        index: 0,
                        name: Some("walk".into()),
                        morph_tracks: vec![],
                        tracks: vec![MeshAnimationTrack {
                            node: 0,
                            property: MeshAnimationProperty::Translation,
                            interpolation: MeshInterpolation::Linear,
                            times: vec![0., 1.],
                            values: vec![[0.; 4], [1., 0., 0., 0.]],
                        }],
                    }],
                    vec![],
                    vec![],
                    vec![],
                )
                .unwrap(),
            )
        };
        let history = SpatialSamples::default();
        let project = |rig: &Arc<AnimatedMesh>, x, time| {
            let mut node = SceneNodeDefinition {
                id: "actor".into(),
                mesh: "asset:actor.glb",
                position: [x, 0., 0.],
                scale: [1.; 3],
                layers: MAIN_LAYER,
                visible: true,
                opacity: 1.,
                ..Default::default()
            }
            .prepare(|_| Some(MeshAsset::Animated(rig.clone())), true)
            .unwrap();
            node.animation.from.clip = "walk".into();
            node.animation.from.time = time;
            let reference = prepare_spatial_nodes(vec![node.clone()], None);
            let scene = project_spatial_nodes(vec![node], None, Some(&history));
            assert_eq!(scene.objects(), reference.objects());
            assert_eq!(scene.frames, reference.frames);
            let entries = history.0.borrow();
            assert_eq!(entries.len(), 1);
            let (source, sample) = entries.values().next().unwrap();
            assert!(Arc::ptr_eq(rig, source));
            assert!(!sample.placements.is_empty());
            sample.placements.as_ptr()
        };
        let rig = asset();
        let initial = project(&rig, 0., 0.);
        assert_eq!(initial, project(&rig, 2., 0.));
        assert_ne!(initial, project(&rig, 2., 0.5));
        assert_eq!(history.1.borrow().poses.len(), 1);
        assert_eq!(initial, project(&rig, 4., 0.));
        project(&asset(), 2., 0.);
        assert!(history.1.borrow().poses.is_empty());
        let _ = project_spatial_nodes(vec![], None, Some(&history));
        assert!(history.0.borrow().is_empty());
    }

    #[test]
    fn independent_roots_keep_the_same_frames_and_light_scopes_as_a_hierarchy() {
        let prepare = |id: &str, parent: &str, visible, camera| {
            SceneNodeDefinition {
                id: id.into(),
                parent: parent.into(),
                visible,
                camera,
                mesh: "primitive:box",
                scale: [1.0; 3],
                opacity: 1.0,
                angles: [0.0, 25.0, 0.0],
                layers: MAIN_LAYER,
                ..Default::default()
            }
            .prepare(|_| None, true)
            .expect("valid scene node")
        };
        let mut nodes = vec![
            prepare("first", "", true, None),
            prepare("", "", true, None),
            prepare("hidden", "", false, None),
            prepare("duplicate", "", true, None),
            prepare("duplicate", "", true, None),
            prepare(
                "camera",
                "",
                true,
                SceneCameraSettings::perspective(0.75, None, 0.1, Some(100.0)),
            ),
        ];
        let roots = prepare_spatial_nodes(nodes.clone(), None);
        // This unresolved child selects the general hierarchy path and contributes no scene data.
        nodes.push(prepare("unresolved", "missing-parent", true, None));
        let tree = prepare_spatial_nodes(nodes, None);
        assert_eq!(roots.frames, tree.frames);
        assert_eq!(roots.cameras, tree.cameras);
        assert_eq!(roots.objects(), tree.objects());
        assert_eq!(roots.frames["camera"].subtree, [6, 6]);
        assert!(!roots.frames.contains_key("duplicate"));
    }
}

#[cfg(test)]
mod indexed_ray_tests {
    use super::*;
    use crate::scene3d::{Ray3D, RayRows, SceneRay, raycast};
    use std::{hint::black_box, time::Instant};

    #[test]
    fn distance_masks_keep_instance_order_at_the_interval_boundary() {
        let box_at_origin =
            SceneObject::cuboid("box", [0.0; 3], [1.0; 3], [0.0; 3], Color(0xffffffff))
                .expect("test box");
        let mut objects = vec![box_at_origin.clone(); 65];
        objects[0] = box_at_origin.clone().with_instancing_lod_range([0.0, 10.0]);
        objects[64] = box_at_origin.with_instancing_lod_range([10.0, -1.0]);
        let geometry = SceneGeometry::new(objects, 0);
        let near = geometry
            .distance_visibility([0.0, 0.0, 9.0])
            .expect("near mask");
        let far = geometry
            .distance_visibility([0.0, 0.0, 10.0])
            .expect("far mask");
        let farther = geometry
            .distance_visibility([0.0, 0.0, 11.0])
            .expect("reused mask");
        assert_eq!(near.runs(0..65).collect::<Vec<_>>(), [0..64]);
        assert_eq!(far.runs(0..65).collect::<Vec<_>>(), [1..65]);
        assert!(Arc::ptr_eq(&far, &farther));
        let shared = SceneVisibility::intersect(&near, &far);
        assert_eq!(shared.visible_count(), 63);
        assert_eq!(shared.runs(0..65).collect::<Vec<_>>(), [1..64]);
    }

    #[test]
    fn repeated_scene_rays_prune_large_scenes_and_keep_coplanar_order() {
        const SIDE: usize = 64;
        let cube = |id: String, center: [f32; 3]| {
            SceneObject::cuboid(id, center, [0.8; 3], [0.0; 3], Color(0xffffffff))
                .expect("test box has a valid transform")
        };
        let mut objects = vec![
            cube("first".into(), [0.0; 3]).with_source_row(0),
            cube("second".into(), [0.0; 3]).with_source_row(1),
            cube("behind".into(), [0.0, 0.0, -2.0]).with_source_row(2),
        ];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let center = [(x as f32 - 31.0) * 3.0, (y as f32 - 31.0) * 3.0, 0.0];
                if center != [0.0; 3] {
                    objects.push(cube(format!("{x},{y}"), center));
                }
            }
        }
        let geometry = SceneGeometry::new(objects, 0);
        let ray = Ray3D::new([0.0, 0.0, 5.0], [0.0, 0.0, -1.0]).expect("test ray");
        let query = SceneRay::new(ray, 0.0, 12.0, u64::MAX);
        let first = query.first(&geometry, &RayRows::All);
        let linear = raycast(&geometry, ray, 12.0).expect("ray reaches the center");
        assert_eq!(first.object_id, "first");
        assert_eq!(first, linear.into());
        let hits = query.all(&geometry, &RayRows::All).snapshot();
        assert_eq!(
            hits.iter()
                .map(|hit| hit.object_id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second", "behind"]
        );
        let span = BoundsSegment {
            origin: Vector3::new(0.0, 0.0, 5.0),
            direction: -Vector3::z(),
            min: 0.0,
            max: 12.0,
            expansion: Vector3::zeros(),
        };
        let mut candidates = 0;
        geometry.visit_ray(span, |_, limit| {
            candidates += 1;
            limit
        });
        assert!(candidates <= 24, "{candidates} candidates");

        let start = Instant::now();
        for _ in 0..512 {
            black_box(query.first(black_box(&geometry), &RayRows::All));
        }
        let indexed = start.elapsed();
        let start = Instant::now();
        for _ in 0..512 {
            black_box(raycast(black_box(&geometry), ray, 12.0));
        }
        let scan = start.elapsed();
        eprintln!(
            "{}/{} object candidates; 512 warm rays: indexed {indexed:?}, linear {scan:?}",
            candidates,
            geometry.len()
        );
    }
}
