//! Local-to-world scene transforms shared by both UI backends and ray queries.

mod collision;
mod geometry;
mod levels;
mod mesh_instances;
mod mesh_sampling;
mod mounts;
mod node_queries;
mod prepare;
mod records;
mod render_geometry;
mod spatial_filters;
mod world;

pub use collision::prepare_collision_shapes;
use levels::{deferred_lod_bounds, rigid_table_levels, select_lod};
pub(crate) use mesh_instances::{multiply_instance_tint, rest_mesh_bounds, rest_mesh_objects};
pub(super) use mesh_sampling::resolve_scene_mesh;
use mesh_sampling::styled_mesh;
pub(crate) use prepare::prepare_model;
#[cfg(test)]
pub(super) use prepare::prepare_spatial_nodes;
pub(super) use prepare::{prepare_cached_model, project_spatial_nodes};
use prepare::{prepare_nodes, prepare_scene_with_physics};
use records::scene_reference;
pub(super) use records::{prepare_record_scene, record_instance_data};
pub use records::{record_cameras, record_objects, record_scene_geometry};
use world::{
    authored_palette, finite_coordinates, light_subtrees, local_scene_opacity,
    needs_scene_rotation, node_indices, resolve_prototypes, resolve_sockets, skin_compatible,
    world_poses,
};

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

use super::spatial::PhysicsDeclarations;
use super::spatial::SpatialParticleSystem;
use composition::SceneComposition;
pub(in crate::scene3d) use loaded_physics::LoadedPhysics;
#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
enum LoadedPhysicsKey {
    Item(Arc<str>, MountedItemId),
    SourceRow(Arc<str>, crate::RowKey),
    ScenePart(String),
}

pub(crate) use motion::MotionProperty;
use motion::SpatialMotion;
pub use repeat::FragmentPlacementRow;
pub(super) use repeat::RepeatProjectionCache;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    ops::{Deref, Range},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use subtree_lod::{ExternalLodCameras, SubtreeLods};

use crate::PhysicsWorld3D;
use nalgebra::Quaternion;
use nalgebra::{Matrix3, Matrix4, Rotation3, UnitQuaternion, Vector3};
use rapier3d::prelude::Pose as RigidPose;
use std::collections::BTreeSet;

use crate::{
    Color, Instance3D, MeshNode3D, MountedItemId, Node, Point2D, Point3D, Quaternion3D, RecordList,
    RecordValue, Value, VecModel, Vector3D,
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
    scene3d::mesh::nodes::MeshNodeCatalog,
    scene3d::mesh::skin::{JointPalette, joint_rows},
    scene3d::pick::BoundsSegment,
    scene3d::prepare_imported_node_overrides,
    scene3d::random_instances::{InstancePlacement, SceneRandomInstances},
    scene3d::visibility::{Frustum, INDEX_THRESHOLD, SceneVisibility, VisibilityIndex},
    scene3d::{
        CaptureMaterial, FogVolume3D, InstanceOrder, InstancingLodRange, MAIN_LAYER, Mesh3D,
        MeshAsset, ReflectionProbe, SceneObject, SceneParametricGeometry,
    },
    scene3d::{SceneSkinJoint, prepare_scene_skin_joints},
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

pub(crate) struct CollisionShapeSpec<'a> {
    pub shape: &'a str,
    pub position: Point3D,
    pub size: Vector3D,
    pub angles: [f64; 3],
    pub mesh: &'a str,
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum LodThreshold {
    Projected(f64),
    Distance(f64),
}

#[derive(Debug)]
struct LodLevel {
    threshold: LodThreshold,
    mesh: MeshAsset,
    posed: OnceLock<Arc<[SceneObject]>>,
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

// Automatic simplification preserves the single rigid mesh's transforms, vertex
// attributes and materials. Authored, multi-part, styled and deforming assets
// still require the full pose/replacement path.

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

#[derive(Clone, Copy, Debug, PartialEq)]
enum LodChoice {
    Single(usize),
    Blend {
        fine: usize,
        coarse: usize,
        coarse_steps: u8,
    },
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScenePlacement {
    transform: SceneTransform,
    rotation: Rotation3<f32>,
    appearance: BranchAppearance,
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

/// The parent state of a loaded or repeated scene.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneMountPlacement {
    pub transform: SceneLoaderTransform,
    pub opacity: f64,
    pub visible: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SceneLoaderCache {
    source: Weak<SceneModel>,
    placement: Option<(Option<ScenePlacement>, Arc<SceneModel>)>,
    physics_owners: BTreeMap<LoadedPhysicsKey, MountedItemId>,
    meshes: SceneMeshCache,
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

#[derive(Clone, Copy)]
struct SceneSocket {
    transform: SceneTransform,
    rotation: UnitQuaternion<f32>,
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

impl Node {
    /// Resolve rigid-body poses and place particle emitters in the same scene snapshot.
    #[doc(hidden)]
    pub fn prepare_scene_view(&mut self, _follow_authored_model: bool) {
        {
            if self.metadata.spatial.mounted_physics_source.is_none()
                && let Some(crate::PropertyRef::SceneObjects(model)) = self.properties.get("model")
                && model.has_loaded_physics()
                && matches!(
                    self.properties.get("physics-world"),
                    Some(crate::PropertyRef::PhysicsWorld3D(_))
                )
            {
                let model = model.clone();
                self.spatial_mut().mounted_physics_source = Some(model);
            }
            if (_follow_authored_model
                || self.metadata.spatial.spatial_physics.is_some()
                || self.metadata.spatial.mounted_physics_source.is_some())
                && let (
                    Some(crate::PropertyRef::SceneObjects(model)),
                    Some(crate::PropertyRef::PhysicsWorld3D(world)),
                ) = (
                    self.properties.get("model"),
                    self.properties.get("physics-world"),
                )
                && let Some(model) = model.with_physics(world)
            {
                self.write_input("model", crate::PropertyValue::SceneObjects(model));
            }
        }
        self.prepare_particle_attachments();
        self.prepare_affector_attachments();
        self.prepare_particle_systems();
        self.prepare_physics_debug();
    }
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

#[cfg(test)]
mod preparation_tests;

#[cfg(test)]
mod indexed_ray_tests;
