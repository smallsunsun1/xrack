//! Scene geometry, camera projection, and ray queries shared by 3D hosts.
//!
//! [`Mesh3D`] provides reusable geometry and materials. [`SceneObject`] adds
//! placement, pose, and per-object queries. Physics and render statistics live
//! alongside scene preparation in this module.

/// Spatial frame projection is optional in the browser. Native clients always
/// retain it. Both layout and the renderer use the same compile-time decision.
pub const ENABLED: bool = cfg!(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-3d"
));

mod assets;
pub use assets::SceneAssets;
pub(crate) mod bounds;
pub(crate) mod camera;
pub(crate) mod cast;
mod decal;
#[doc(hidden)]
pub mod effect;
#[doc(hidden)]
pub use xrack_core::forward_view;
pub(crate) mod environment;
pub(crate) mod fog;
mod game;
pub use game::{GameObject3D, GameWorld3D, ObjectId3D, Prefab3D};
pub(crate) mod hierarchy;
pub(crate) mod instance_table;
pub(crate) mod lighting;
pub(crate) mod lightmap;
#[doc(hidden)]
pub mod material_shader;
pub(crate) mod mesh;
pub(crate) mod navigation;
mod traffic;
#[doc(hidden)]
pub use navigation::{NavigationEdge3D, find_navigation_path, nearest_reachable_navigation_point};
#[doc(hidden)]
pub use traffic::plan_navigation_traffic;
mod object;
pub(crate) mod particles;
mod path;
#[doc(hidden)]
pub use path::ScenePathPoints;
pub(super) mod physics;
pub use physics::PhysicsEventData;
pub(crate) use physics::{BodyObservation, PhysicsTransitionRoute};
pub(crate) mod pick;
pub(crate) mod projection;
pub(crate) mod random_instances;
pub(super) mod render_stats;
pub(crate) mod rotation;
mod screen_pick;
pub(crate) mod sky;
mod sky_textures;
mod sky_uniforms;
mod spatial;
mod transform;
#[doc(hidden)]
pub use spatial::{
    SpatialChild, SpatialPanelPlane, SpatialPhysicsFrame, SpatialPose, prepare_spatial_model_list,
};
pub(crate) use spatial::{
    SpatialFrameProjection, SpatialPanelSource, SpatialPhysicsPlan, unregister_spatial_panel,
};
pub(crate) use spatial::{SpatialLeafCache, SpatialPoseTarget};
pub use transform::Transform3D;
pub(crate) mod section;
mod surface;
#[doc(hidden)]
pub use section::{MAX_SECTION_PLANES, SectionPlanes};
pub(crate) mod visibility;

use crate::Quaternion3D;

pub use crate::scene3d::camera::{
    CAMERA_MATRIX_FIELDS, MeasurePoint3D, MeasuredPoint3D, PREVIEW_CAMERA_FIT,
    PREVIEW_CAMERA_ORBIT, PREVIEW_CAMERA_PAN, Point3D, PreviewCameraNavigation, ProjectedPoint3D,
    SceneCamera, SceneCameraSettings, SceneInputView, SceneInstanceInspection, SceneSectionGizmo,
    SceneSectionSnapshot, SceneSelectionBounds, SceneTranslationAxis, SceneTranslationGizmo,
    ViewRay3D, hit_all_camera, hit_all_objects, hit_camera, hit_instance, hit_instance_camera,
    hit_model, hit_objects, hit_row, hit_row_camera, hit_subset, hit_subset_camera,
    inspect_scene_instances, inspect_scene_section, inspect_scene_surface_anchor,
    inspect_scene_transform, inspect_scene_view, measure_path, pick_camera, pick_in_rect,
    pick_in_rect_camera, pick_model, pick_objects, project, project_camera,
    resolve_scene_surface_anchors, resolve_surface_anchor, unproject, unproject_camera,
};
pub use crate::scene3d::cast::{
    CapsuleSupportOptions, WalkOptions, WalkResult3D, capsule_cast, capsule_overlap, capsule_slide,
    capsule_supports, capsule_trigger_crossings, capsule_trigger_overlap, capsule_walk,
    capsule_walk_result, capsule_walk_with_contacts, sphere_cast, sphere_overlap, sphere_slide,
    sphere_walk,
};
pub use crate::scene3d::environment::{
    EnvironmentOrientation, EnvironmentProbe, EnvironmentSource, ReflectionCapture,
    ReflectionProbe, ReflectionProbeId, ReflectionRefresh, ReflectionSlicing, ReflectionSource,
    ViewportEnvironment, environment_resource_key, model_reflections, record_reflections,
    reflections_for_view, viewport_reflections,
};
pub use crate::scene3d::fog::{
    FogNoise, FogVolume3D, FogVolumeDefinition, MAX_FOG_VOLUMES, has_viewport_fog_volumes,
    model_fog_volumes, record_fog_volumes, viewport_fog_volumes, visible_fog_volumes,
};
pub use crate::scene3d::hierarchy::{
    FragmentPlacementRow, SceneCollisionShape, SceneGeometry, SceneGeometryInput,
    SceneInspectionCollider, SceneInspectionSource, SceneLodFade, SceneModel, SceneNodeDefinition,
    ScenePreloadCursor, ScenePreloadStep, SpatialGeometry, TableProjection, model_cameras,
    model_nodes, prepare_collision_shapes, record_cameras, record_objects, record_scene_geometry,
};
use crate::scene3d::hierarchy::{NO_MESH_NODE, SceneTransform};
pub use crate::scene3d::instance_table::{
    ChunkRequest3D, ChunkSpec3D, InstanceChunks3D, InstanceHandle3D, InstancePool3D,
    InstanceStream3D, InstanceTable3D, InstanceTableRow, SceneInstancePlacement, StreamBudget3D,
    StreamFrame3D,
};
pub use crate::scene3d::lighting::{
    DirectionalShadowSpace, ImportedLightOverride, LightBakeMode, LightFalloff, MAX_SCENE_LIGHTS,
    PointShadowProjection, SceneLight, SceneLightDefinition, SceneLightModel, SceneLightScope,
    SceneLightSource, ShadowFilter, ShadowLight, ShadowMapPrecision, ShadowProjectionSettings,
    ShadowRadius, ShadowSamplePattern, ShadowSampling, linear_color, model_lights, record_lights,
    shadow_clip_corners, viewport_ambient,
};
pub use crate::scene3d::mesh::animation::{
    AnimatedMesh, ImportedCameraOverride, MAX_ANIMATION_KEYS, MAX_ANIMATION_NODES,
    MAX_MESH_INSTANCES, MeshAnimationBlend, MeshAnimationClip, MeshAnimationLayer,
    MeshAnimationNode, MeshAnimationNodeOverride, MeshAnimationProperty, MeshAnimationTrack,
    MeshAsset, MeshCamera, MeshCameraProjection, MeshInstances, MeshInterpolation, MeshLight,
    MeshLods, MeshNodeTransform, MeshPlayback, MorphAnimationTrack, prepare_animation_layers,
    prepare_animation_node_overrides,
};
pub use crate::scene3d::mesh::asset::{MeshAsset3D, MeshImportOptions, mesh_resource_key};
pub use crate::scene3d::mesh::basis::MeshBasisTexture;
pub use crate::scene3d::mesh::blocks::{KtxOrientation, MeshBlockFormat, MeshTextureBlocks};
pub use crate::scene3d::mesh::cubemap::{CubeTexture3D, TextureAsset3D};
pub use crate::scene3d::mesh::indices::{MeshDrawIndices, MeshIndexElements};
pub use crate::scene3d::mesh::material::{
    MAX_MESH_TEXTURE_DIMENSION, MaterialChannel, MaterialChannels, MeshAlphaMode, MeshAnisotropy,
    MeshBlendMode, MeshClearcoat, MeshCullMode, MeshDepthCoverage, MeshDepthDraw, MeshDielectric,
    MeshDiffuseTransmission, MeshFresnel, MeshHeightMap, MeshImage, MeshIridescence, MeshLighting,
    MeshMaterial, MeshMaterialSlot, MeshNormalMap, MeshPart, MeshPbr, MeshScattering, MeshShader,
    MeshSheen, MeshSpecularReflection, MeshSurfaceMaps, MeshTexture, MeshTopology,
    MeshTransmission, MeshVolume, MeshWorkflow, RefractionChannels, SceneItemTexture,
    SceneMaterial, SceneMaterialBinding, SceneMaterialMaps, SceneTexture, TextureChannel,
    TextureColorSpace, TextureFilter, TextureSampling, TextureTransform, TextureWrap,
    VertexColorMasks, texture_resource_key,
};
pub use crate::scene3d::mesh::morph::{
    MAX_MORPH_DELTAS, MAX_MORPH_TARGETS, MorphDelta, MorphGeometry, MorphWeights,
};
pub use crate::scene3d::mesh::nodes::{
    MeshAssetTexture, MeshNodeCatalog, prepare_imported_node_overrides,
};
pub use crate::scene3d::mesh::skin::{
    JointPalette, JointRows, MAX_SKIN_JOINTS, MeshInfluence, MeshSkin, MeshSkinJoint,
    SKIN_INFLUENCES, SceneSkinJoint, prepare_scene_skin_joints,
};
pub use crate::scene3d::particles::affectors::{
    MAX_PARTICLE_AFFECTORS, ParticleAffector, ParticleAffectorDefinition, model_particle_affectors,
    record_particle_affectors,
};
pub use crate::scene3d::particles::bursts::{ParticleBurstDefinition, ParticleBurstSchedule};
pub use crate::scene3d::particles::model_blend::{
    ModelBlend, ModelBlendDefinition, ModelBlendPose,
};
pub use crate::scene3d::particles::motion::ParticleMotion;
pub use crate::scene3d::particles::points::{MAX_PARTICLE_POINT_COUNT, ParticlePointCloud};
pub use crate::scene3d::particles::surface::ParticleMeshSurface;
pub use crate::scene3d::particles::track::{
    ParticleEmissionAnimation, ParticleEmissionTrack, ParticleLoopClock,
};
pub use crate::scene3d::particles::{
    MAX_PARTICLE_EMITTERS, MAX_PARTICLE_TEXTURE_BYTES, MAX_PARTICLES, ParticleBlend,
    ParticleEmitter, ParticleEmitterDefinition, ParticleFadeEffect, ParticleFollowPlan,
    ParticleInstanceModel, ParticleModelSource, ParticleSample, ParticleSortMode, ParticleSprite,
    TrailTexcoordMode, model_particles, record_particles,
};
use crate::scene3d::pick::BoundsSegment;
pub use crate::scene3d::projection::{SceneMeshPreload, SceneProjectionCache};
pub use crate::scene3d::random_instances::{InstanceColorModel, SceneRandomInstances};
pub use crate::scene3d::sky::{
    SKY_PROGRAM_ENTRY, SKY_RAY_WGSL, SKY_SCREEN_ENTRY, SkyProgram, SkyProgramSettings, SkySettings,
    SkyboxMode, prepare_sky_record,
};
pub use crate::scene3d::sky_textures::{SkyTextureKind, sky_texture_interface};
pub use crate::scene3d::sky_uniforms::{
    MAX_SKY_UNIFORM_SLOTS, SkyShader, SkyUniformField, SkyUniformType,
};
pub use crate::scene3d::surface::{SurfaceSample, corresponding_vertices};
pub use crate::scene3d::visibility::{SceneVisibility, VisibilityIndex};
#[doc(hidden)]
pub use hierarchy::{MAX_SCENE_NODES, SceneLoaderTransform, SceneMountPlacement, ScenePreparation};

/// The default content layer for an authored model, light or camera.
pub use crate::scene3d::lighting::{viewport_lighting, viewport_lighting_for_geometry};
pub use crate::scene3d::lightmap::{
    BakeRole, BakedLightmap, LightmapMode, LightmapResolution, LightmapTrace,
};

#[doc(hidden)]
pub use crate::scene3d::mesh::authored::grid_indices;
pub use crate::scene3d::mesh::authored::{
    SceneMeshIndices, SceneMeshInputs, SceneMeshSubset, SceneMeshVertex, SceneMorphDelta,
    SceneSkinWeight,
};
pub use crate::scene3d::mesh::parametric::SceneParametricGeometry;

pub use mesh::data::{
    CaptureMaterial, MAX_IMPORTED_VERTICES, Mesh3D, MeshData, MeshGeometry, MeshHeightField,
    MeshTangent, MeshVertex, MeshVertexStreams, MeshVolumeBasis,
};
pub use mesh::geometry::PreparedGeometry;
pub use mesh::text::SceneTextFonts;
pub use mesh::texture_data::{TextureData2D, TextureData3D, VolumeImage3D};
pub(crate) use object::InstancingLodRange;
pub use object::{InstanceOrder, SceneObject};

pub const MAIN_LAYER: u64 = 1;
use crate::{Color, VecModel};
use nalgebra::{Matrix2, Vector2, Vector3};
use std::{collections::BTreeMap, sync::Arc};

/// A displacement or direction in 3D scene coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3D {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vector3D {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn dot(self, other: Self) -> f64 {
        Vector3::new(self.x, self.y, self.z).dot(&Vector3::new(other.x, other.y, other.z))
    }

    pub fn cross(self, other: Self) -> Self {
        let v =
            Vector3::new(self.x, self.y, self.z).cross(&Vector3::new(other.x, other.y, other.z));
        Self::new(v.x, v.y, v.z)
    }

    /// Returns the unsigned angle in degrees, or -1 for a zero or non-finite direction.
    pub fn angle_between(self, other: Self) -> f64 {
        let left = self.normalized();
        let right = other.normalized();
        if left == Self::default() || right == Self::default() {
            return -1.0;
        }
        let cross = left.cross(right);
        let sine = cross.x.hypot(cross.y.hypot(cross.z));
        let angle = sine.atan2(left.dot(right)).to_degrees();
        if angle.is_finite() { angle } else { -1.0 }
    }

    pub fn normalized(self) -> Self {
        let v = Vector3::new(self.x, self.y, self.z);
        let scale = v.amax();
        if !v.iter().all(|value| value.is_finite()) || scale == 0.0 {
            return Self::default();
        }
        let v = (v / scale).normalize();
        Self::new(v.x, v.y, v.z)
    }

    fn ray_direction(self) -> Option<[f32; 3]> {
        let direction = [self.x, self.y, self.z];
        if !direction.into_iter().all(f64::is_finite) {
            return None;
        }
        let scale = direction.into_iter().map(f64::abs).fold(0.0, f64::max);
        (scale > 0.0).then(|| direction.map(|value| (value / scale) as f32))
    }
}

#[cfg(test)]
mod vector_tests {
    use super::Vector3D;

    #[test]
    fn angle_between_retains_sign_of_the_cosine_and_handles_extreme_scales() {
        let east = Vector3D::new(1.0, 0.0, 0.0);
        assert_eq!(east.angle_between(east), 0.0);
        assert_eq!(east.angle_between(Vector3D::new(-1.0, 0.0, 0.0)), 180.0);
        assert_eq!(
            Vector3D::new(f64::MAX, 0.0, 0.0).angle_between(Vector3D::new(
                0.0,
                f64::from_bits(1),
                0.0
            )),
            90.0
        );
        let nearly_parallel = east.angle_between(Vector3D::new(1.0, 1e-12, 0.0));
        assert!(nearly_parallel > 0.0 && nearly_parallel < 1e-9);
        assert_eq!(east.angle_between(Vector3D::default()), -1.0);
        assert_eq!(
            east.angle_between(Vector3D::new(f64::INFINITY, 0.0, 0.0)),
            -1.0
        );
    }
}

/// A frozen description of one instance's resolved placement and material inputs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance3D(Option<Arc<Instance3DData>>);

impl Instance3D {
    fn rotation_scale(&self) -> Option<(Quaternion3D, Vector3D)> {
        let basis = nalgebra::Matrix3::from_columns(
            &[self.axis_x, self.axis_y, self.axis_z]
                .map(|axis| Vector3::new(axis.x as f32, axis.y as f32, axis.z as f32)),
        );
        let (rotation, scale) = rotation::decompose_rotation_scale(basis)?;
        let [x, y, z, w] = [rotation.i, rotation.j, rotation.k, rotation.w].map(f64::from);
        let [sx, sy, sz] = scale.map(f64::from);
        Some((Quaternion3D::new(x, y, z, w), Vector3D::new(sx, sy, sz)))
    }

    /// Whether rotation and signed scale can exactly represent this placement.
    pub fn decomposable(&self) -> bool {
        self.rotation_scale().is_some()
    }

    /// Rotation of a decomposable placement. Invalid or sheared bases return identity.
    pub fn orientation(&self) -> Quaternion3D {
        self.rotation_scale()
            .map_or_else(Quaternion3D::default, |(rotation, _)| rotation)
    }

    /// Signed scale of a decomposable placement. Invalid or sheared bases return zero.
    pub fn scale(&self) -> Vector3D {
        self.rotation_scale()
            .map_or_else(Vector3D::default, |(_, scale)| scale)
    }

    pub(crate) fn from_placement(
        object_id: String,
        [row_index, mesh_node_index, instance_index]: [i64; 3],
        color: Color,
        transform: SceneTransform,
        data: [f32; 4],
    ) -> Self {
        let [x, y, z] = transform.origin.map(f64::from).into();
        let axis = |column: usize| {
            let column = transform.linear.column(column);
            Vector3D::new(
                f64::from(column.x),
                f64::from(column.y),
                f64::from(column.z),
            )
        };
        let [data_x, data_y, data_z, data_w] = data.map(f64::from);
        Self(Some(Arc::new(Instance3DData {
            valid: true,
            object_id,
            row_index,
            mesh_node_index,
            instance_index,
            color,
            origin: Point3D::new(x, y, z),
            axis_x: axis(0),
            axis_y: axis(1),
            axis_z: axis(2),
            data_x,
            data_y,
            data_z,
            data_w,
        })))
    }
}

impl std::ops::Deref for Instance3D {
    type Target = Instance3DData;

    fn deref(&self) -> &Self::Target {
        static MISSING: Instance3DData = Instance3DData {
            valid: false,
            object_id: String::new(),
            row_index: -1,
            mesh_node_index: -1,
            instance_index: -1,
            color: Color(0),
            origin: Point3D::new(0.0, 0.0, 0.0),
            axis_x: Vector3D::new(0.0, 0.0, 0.0),
            axis_y: Vector3D::new(0.0, 0.0, 0.0),
            axis_z: Vector3D::new(0.0, 0.0, 0.0),
            data_x: 0.0,
            data_y: 0.0,
            data_z: 0.0,
            data_w: 0.0,
        };
        self.0.as_deref().unwrap_or(&MISSING)
    }
}

#[doc(hidden)]
#[derive(Debug, PartialEq)]
pub struct Instance3DData {
    pub valid: bool,
    pub object_id: String,
    pub row_index: i64,
    pub mesh_node_index: i64,
    pub instance_index: i64,
    pub color: Color,
    pub origin: Point3D,
    pub axis_x: Vector3D,
    pub axis_y: Vector3D,
    pub axis_z: Vector3D,
    pub data_x: f64,
    pub data_y: f64,
    pub data_z: f64,
    pub data_w: f64,
}

/// The result of a scene surface query. A miss has zero coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit3D(Option<Arc<Hit3DData>>);

impl Hit3D {
    #[doc(hidden)]
    pub fn from_data(data: Hit3DData) -> Self {
        Self(data.valid.then(|| Arc::new(data)))
    }

    pub(crate) fn item_in_view(&self, scope: u64) -> Option<(&Hit3DItem, &str)> {
        let item = self.item.as_deref().filter(|item| item.scope == scope)?;
        Some((item, item.source.as_deref()?))
    }
}

impl std::ops::Deref for Hit3D {
    type Target = Hit3DData;

    fn deref(&self) -> &Self::Target {
        static MISS: Hit3DData = Hit3DData {
            valid: false,
            entering: false,
            object_id: String::new(),
            row_index: -1,
            mesh_node_index: -1,
            instance_index: -1,
            section_plane_index: -1,
            distance: 0.0,
            position: Point3D::new(0.0, 0.0, 0.0),
            normal: Vector3D::new(0.0, 0.0, 0.0),
            local_position: Point3D::new(0.0, 0.0, 0.0),
            local_normal: Vector3D::new(0.0, 0.0, 0.0),
            item: None,
            u: 0.0,
            v: 0.0,
        };
        self.0.as_deref().unwrap_or(&MISS)
    }
}

#[doc(hidden)]
#[derive(Debug, PartialEq)]
pub struct Hit3DData {
    pub valid: bool,
    pub entering: bool,
    pub object_id: String,
    pub row_index: i64,
    pub mesh_node_index: i64,
    pub instance_index: i64,
    pub section_plane_index: i64,
    pub distance: f64,
    pub position: Point3D,
    pub normal: Vector3D,
    pub local_position: Point3D,
    pub local_normal: Vector3D,
    pub item: Option<Box<Hit3DItem>>,
    pub u: f64,
    pub v: f64,
}

#[doc(hidden)]
#[derive(Debug)]
pub struct Hit3DItem {
    source: Option<Arc<str>>,
    pub(crate) position: crate::Point2D,
    child: Option<SceneItemChildHit>,
    scope: u64,
    pub(crate) texture: Option<SceneTextureContact>,
}

impl PartialEq for Hit3DItem {
    fn eq(&self, other: &Self) -> bool {
        // View ownership and capture identity are local routing data.
        self.source == other.source && self.position == other.position && self.child == other.child
    }
}

fn mesh_node_index(node: u32) -> i64 {
    if node == NO_MESH_NODE {
        -1
    } else {
        i64::from(node)
    }
}

impl From<RayHit<'_>> for Hit3D {
    fn from(hit: RayHit<'_>) -> Self {
        Self::from_surface(hit, None)
    }
}

impl Hit3D {
    /// Classify a geometric or 2D surface hit without repeating the query.
    pub fn hit_kind(&self) -> &'static str {
        if !self.valid {
            "miss"
        } else if self.item.is_some() {
            "item"
        } else {
            "geometry"
        }
    }

    pub fn item_source(&self) -> &str {
        self.item
            .as_deref()
            .and_then(|item| item.source.as_deref())
            .unwrap_or_default()
    }

    /// Whether this hit includes a destination for synthetic touch input.
    pub fn item_input(&self) -> bool {
        self.item
            .as_deref()
            .is_some_and(|item| item.source.is_some())
    }

    pub fn item_position(&self) -> crate::Point2D {
        self.item
            .as_ref()
            .map_or_else(crate::Point2D::default, |item| item.position)
    }

    /// The authored ID of the visible child at the hit point, if it has one.
    pub fn item_child_id(&self) -> &str {
        self.item_child()
            .and_then(|child| child.id.as_deref())
            .unwrap_or_default()
    }

    pub fn item_child_kind(&self) -> &'static str {
        self.item_child().map_or("", |child| child.kind.name())
    }

    pub fn item_child_position(&self) -> crate::Point2D {
        self.item_child()
            .map_or_else(crate::Point2D::default, |child| child.position)
    }

    fn item_child(&self) -> Option<&SceneItemChildHit> {
        self.item.as_deref()?.child.as_ref()
    }

    fn from_surface(hit: RayHit<'_>, item: Option<Box<Hit3DItem>>) -> Self {
        let [x, y, z] = hit.position.map(f64::from);
        let [nx, ny, nz] = hit.normal.map(f64::from);
        let [lx, ly, lz] = hit.local_position.map(f64::from);
        let [lnx, lny, lnz] = hit.local_normal.map(f64::from);
        Self::from_data(Hit3DData {
            valid: true,
            entering: false,
            object_id: hit.object_id.to_owned(),
            row_index: hit.row_index.map_or(-1, i64::from),
            mesh_node_index: hit
                .imported_placement
                .map_or(-1, |(node, _)| mesh_node_index(node)),
            instance_index: hit
                .imported_placement
                .and_then(|(_, instance)| instance)
                .map_or(-1, i64::from),
            section_plane_index: hit.section_plane_index.map_or(-1, i64::from),
            distance: f64::from(hit.distance),
            position: Point3D::new(x, y, z),
            normal: Vector3D::new(nx, ny, nz),
            local_position: Point3D::new(lx, ly, lz),
            local_normal: Vector3D::new(lnx, lny, lnz),
            item,
            u: f64::from(hit.uv[0]),
            v: f64::from(hit.uv[1]),
        })
    }
}

#[doc(hidden)]
pub fn ray_hit(
    objects: &[SceneObject],
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    layers: Option<i64>,
) -> Hit3D {
    world_query(origin, direction, max_distance, layers)
        .and_then(|query| trace_surfaces(objects, query))
        .map_or_else(Hit3D::default, Hit3D::from)
}

#[doc(hidden)]
pub fn ray_hit_model(
    model: &SceneModel,
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    layers: Option<i64>,
) -> Hit3D {
    world_query(origin, direction, max_distance, layers).map_or_else(Hit3D::default, |query| {
        query.first(model.query_geometry(), &RayRows::All)
    })
}

#[doc(hidden)]
pub fn ray_hit_all(
    model: &SceneModel,
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    world_query(origin, direction, max_distance, layers).map_or_else(VecModel::default, |query| {
        query.all(model.query_geometry(), &RayRows::All)
    })
}

#[doc(hidden)]
pub fn ray_hit_row(
    model: &SceneModel,
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    row: i64,
    layers: Option<i64>,
) -> Hit3D {
    world_query(origin, direction, max_distance, layers).map_or_else(Hit3D::default, |query| {
        query.first(model.query_geometry(), &RayRows::Row(row))
    })
}

/// Trace a ray against one placement in an imported glTF instance table.
#[doc(hidden)]
pub fn ray_hit_instance(
    model: &SceneModel,
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    address: [i64; 3],
    layers: Option<i64>,
) -> Hit3D {
    let Some(rows) = RayRows::instance(address) else {
        return Hit3D::default();
    };
    world_query(origin, direction, max_distance, layers).map_or_else(Hit3D::default, |query| {
        query.first(model.query_geometry(), &rows)
    })
}

#[doc(hidden)]
pub fn ray_hit_subset(
    model: &SceneModel,
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    rows: &[i64],
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    world_query(origin, direction, max_distance, layers).map_or_else(VecModel::default, |query| {
        query.all(model.query_geometry(), &RayRows::subset(rows))
    })
}

pub(crate) fn world_query(
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    layers: Option<i64>,
) -> Option<SceneRay<'static>> {
    let (ray, max) = world_ray(origin, direction, max_distance)?;
    Some(SceneRay::new(
        ray,
        0.0,
        max,
        layers.map_or(MAIN_LAYER, |mask| mask as u64),
    ))
}

/// Find the nearest posed triangle surface within a radius in world units.
#[doc(hidden)]
pub fn closest_point(
    model: &SceneModel,
    origin: Point3D,
    radius: f64,
    layers: Option<i64>,
) -> Hit3D {
    nearest_point(model, origin, radius, layers, None)
}

/// Find the nearest surface on the scene rows with the selected object ID.
#[doc(hidden)]
pub fn closest_point_on(
    model: &SceneModel,
    object_id: &str,
    origin: Point3D,
    radius: f64,
    layers: Option<i64>,
) -> Hit3D {
    nearest_point(model, origin, radius, layers, Some(object_id))
}

fn nearest_point(
    model: &SceneModel,
    origin: Point3D,
    radius: f64,
    layers: Option<i64>,
    object_id: Option<&str>,
) -> Hit3D {
    let layers = layers.map_or(MAIN_LAYER, |mask| mask as u64);
    if layers == 0 {
        return Hit3D::default();
    }
    nearest_point_in(
        model.query_geometry(),
        origin,
        radius,
        &SectionPlanes::default(),
        |object| object.layers & layers != 0 && object_id.is_none_or(|id| id == object.id),
    )
}

fn nearest_point_in(
    geometry: &SceneGeometry,
    origin: Point3D,
    radius: f64,
    sections: &SectionPlanes,
    includes: impl Fn(&SceneObject) -> bool,
) -> Hit3D {
    if radius < 0.0 || !(radius as f32).is_finite() || origin.narrow().is_none() {
        return Hit3D::default();
    }
    let point = Vector3::new(origin.x, origin.y, origin.z);
    let mut best: Option<(usize, ClosestSurface)> = None;
    geometry.visit_nearest(point, radius * radius, |index, limit| {
        let object = &geometry[index];
        if object.is_pickable()
            && includes(object)
            && (sections.is_empty()
                || !sections.excludes(object.world_bounds(), object.section_rank()))
            && let Some(found) = object.closest_surface(point, limit, sections)
            && (found.distance_squared < limit || best.is_none_or(|(previous, _)| index < previous))
        {
            best = Some((index, found));
            found.distance_squared
        } else {
            limit
        }
    });
    best.map_or_else(Hit3D::default, |(index, hit)| {
        geometry[index]
            .describe_surface(
                hit.position,
                SurfaceHit {
                    topology: MeshTopology::Triangles,
                    distance: hit.distance_squared.sqrt() as f32,
                    vertex: hit.vertex,
                    weights: hit.weights.map(|weight| weight as f32),
                    back_face: false,
                    blended: false,
                },
            )
            .into()
    })
}

#[derive(Clone, Copy)]
struct ClosestSurface {
    vertex: usize,
    weights: [f64; 3],
    distance_squared: f64,
    position: Vector3<f32>,
}

#[doc(hidden)]
pub fn pick_ray_parameters(
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
) -> Option<[f32; 8]> {
    let (ray, max) = world_ray(origin, direction, max_distance)?;
    Some([
        ray.origin.x,
        ray.origin.y,
        ray.origin.z,
        max,
        ray.direction.x,
        ray.direction.y,
        ray.direction.z,
        0.,
    ])
}

fn world_ray(origin: Point3D, direction: Vector3D, max_distance: f64) -> Option<(Ray3D, f32)> {
    let max = max_distance as f32;
    if !max.is_finite() || max_distance < 0.0 {
        return None;
    }
    let ray = Ray3D::new(origin.narrow()?, direction.ray_direction()?)?;
    Some((ray, max))
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct BakedSurface {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub diffuse: [f32; 3],
    pub emission: [f32; 3],
    pub layers: u64,
    pub receives_shadow: bool,
    pub lighting_index: u16,
}

pub(crate) fn bake_opaque(material: &MeshMaterial) -> bool {
    material.depth_coverage().is_some() && material.transmission_blur().is_none()
}

/// A world-space ray with a unit-length direction.
#[derive(Clone, Copy, Debug)]
pub struct Ray3D {
    origin: Vector3<f32>,
    pub(crate) direction: Vector3<f32>,
}

impl Ray3D {
    pub(crate) fn origin(self) -> Vector3<f32> {
        self.origin
    }

    pub fn new(origin: [f32; 3], direction: [f32; 3]) -> Option<Self> {
        let length = Vector3::from(direction).norm();
        if !origin.iter().all(|value| value.is_finite()) || !length.is_finite() || length == 0.0 {
            return None;
        }
        Some(Self {
            origin: origin.into(),
            direction: Vector3::from(direction) / length,
        })
    }
}

#[derive(Debug)]
pub struct RayHit<'a> {
    pub object_id: &'a str,
    pub row_index: Option<u32>,
    pub imported_placement: Option<(u32, Option<u32>)>,
    pub section_plane_index: Option<u8>,
    pub distance: f32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub local_position: [f32; 3],
    pub local_normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Copy)]
struct SurfaceHit {
    topology: MeshTopology,
    distance: f32,
    vertex: usize,
    weights: [f32; 3],
    back_face: bool,
    blended: bool,
}

impl SurfaceHit {
    fn precedes(self, previous: Option<Self>) -> bool {
        // Opaque depth wins a tie. Coplanar blend parts compose in source order.
        previous.is_none_or(|previous| {
            self.distance < previous.distance
                || (self.distance == previous.distance && previous.blended)
        })
    }

    fn precedes_triangle(self, previous: Option<Self>) -> bool {
        previous.is_none_or(|previous| {
            if self.distance != previous.distance {
                self.distance < previous.distance
            } else if self.blended != previous.blended {
                !self.blended
            } else if self.blended {
                self.vertex > previous.vertex
            } else {
                self.vertex < previous.vertex
            }
        })
    }
}

/// Find the nearest visible surface along a world-space ray.
/// Empty IDs can still occlude other surfaces.
pub fn raycast(objects: &[SceneObject], ray: Ray3D, max_distance: f32) -> Option<RayHit<'_>> {
    if !max_distance.is_finite() || max_distance < 0.0 {
        return None;
    }
    trace_surfaces(objects, SceneRay::new(ray, 0.0, max_distance, u64::MAX))
}

/// Return the nearest surface of each intersected object, sorted from the ray origin.
pub fn raycast_all(objects: &[SceneObject], ray: Ray3D, max_distance: f32) -> Vec<RayHit<'_>> {
    if !max_distance.is_finite() || max_distance < 0.0 {
        return Vec::new();
    }
    sorted_surfaces(objects, ray, max_distance)
        .into_iter()
        .map(|(index, surface)| objects[index].describe_hit(ray, surface))
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) struct SceneRay<'a> {
    ray: Ray3D,
    min: f32,
    max: f32,
    layers: u64,
    eye: Option<[f32; 3]>,
    raster: Option<(screen_pick::RasterView<'a>, crate::Point2D)>,
    surface_interval: Option<[f32; 2]>,
    scoped_sections: Option<&'a SectionPlanes>,
    visibility: Option<&'a SceneVisibility>,
    renderables: effect::CaptureRenderables,
}

pub(crate) enum RayRows {
    All,
    Row(i64),
    Subset(Vec<u32>),
    Instance([i64; 3]),
}

impl RayRows {
    pub(crate) fn subset(rows: &[i64]) -> Self {
        let mut rows: Vec<_> = rows
            .iter()
            .copied()
            .filter_map(|row| u32::try_from(row).ok())
            .collect();
        rows.sort_unstable();
        rows.dedup();
        Self::Subset(rows)
    }

    pub(crate) fn instance([row, node, index]: [i64; 3]) -> Option<Self> {
        u32::try_from(row).ok()?;
        if node != -1 {
            u32::try_from(node).ok()?;
        }
        u32::try_from(index).ok()?;
        Some(Self::Instance([row, node, index]))
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::All | Self::Instance(_) => false,
            Self::Row(row) => u32::try_from(*row).is_err(),
            Self::Subset(rows) => rows.is_empty(),
        }
    }

    fn contains(&self, object: &SceneObject) -> bool {
        let row = object.scene_row();
        match self {
            Self::All => true,
            Self::Row(selected) => row.is_some_and(|row| i64::from(row) == *selected),
            Self::Subset(rows) => row.is_some_and(|row| rows.binary_search(&row).is_ok()),
            Self::Instance(address) => object.instance_address() == Some(*address),
        }
    }
}

/// The rendered face and texture coordinates used for forwarding 2D input.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTextureHit {
    pub source: Arc<str>,
    pub surface: SceneTextureSurface,
    pub uv: [f32; 2],
    pub tile: [i64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SurfaceOwner {
    Source(crate::RowKey, Arc<str>),
    Address(Option<u32>, String),
}

/// The identity of a rendered surface across scene snapshots.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SceneSurfaceIdentity {
    owner: SurfaceOwner,
    placement: Option<(u32, Option<u32>)>,
    instance: Option<crate::RowKey>,
}

#[doc(hidden)]
pub type SceneTextureSurface = SceneSurfaceIdentity;

/// Address of the hit texture copy and wrap tile for contact dispatch.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneTextureContact {
    pub surface: SceneTextureSurface,
    pub tile: [i64; 2],
}

impl SceneSurfaceIdentity {
    fn new(model: &SceneModel, object: &SceneObject) -> Self {
        let row = object.scene_row();
        let owner = row.and_then(|row| model.node_key(row)).map_or_else(
            || SurfaceOwner::Address(row, object.id.clone()),
            |(key, namespace)| SurfaceOwner::Source(key, namespace.clone()),
        );
        let (placement, instance) = Self::placement(object);
        Self {
            owner,
            placement,
            instance,
        }
    }

    pub fn matches(&self, model: &SceneModel, object: &SceneObject) -> bool {
        let row = object.scene_row();
        let owner_matches = match &self.owner {
            SurfaceOwner::Source(key, namespace) => {
                row.and_then(|row| model.node_key(row)) == Some((*key, namespace))
            }
            SurfaceOwner::Address(index, id) => {
                row == *index
                    && object.id == *id
                    && row.and_then(|row| model.node_key(row)).is_none()
            }
        };
        owner_matches && Self::placement(object) == (self.placement, self.instance)
    }

    fn stable(model: &SceneModel, object: &SceneObject) -> Option<Self> {
        let (key, namespace) = model.node_key(object.scene_row()?)?;
        let (placement, instance) = Self::placement(object);
        Some(Self {
            owner: SurfaceOwner::Source(key, namespace.clone()),
            placement,
            instance,
        })
    }

    pub(super) fn from_picked_object(
        model: &SceneModel,
        geometry: &SceneGeometry,
        index: usize,
    ) -> String {
        let reference = || {
            let object = geometry.objects().get(index)?;
            let object = if object.section_source.is_some() {
                &geometry[geometry.instance_index(object.instance_address()?)?]
            } else {
                object
            };
            Some(Self::stable(model, object)?.instance_reference())
        };
        reference().unwrap_or_default()
    }

    fn instance_reference(&self) -> String {
        let SurfaceOwner::Source(key, namespace) = &self.owner else {
            return String::new();
        };
        let number =
            |value: Option<u32>| value.map_or_else(|| "-".into(), |value| value.to_string());
        let mesh = number(self.placement.map(|(node, _)| node));
        let index = number(self.placement.and_then(|(_, index)| index));
        let row = self.instance.map_or_else(
            || "-".into(),
            |key| format!("{:x}:{:x}:{:x}", key.model, key.row, key.scope),
        );
        let owner = hierarchy::format_node_reference(*key, namespace);
        format!("@xrack-instance/{mesh}/{index}/{row}/{owner}")
    }

    pub(super) fn parse_instance_reference(reference: &str) -> Option<Self> {
        let mut parts = reference.strip_prefix("@xrack-instance/")?.splitn(4, '/');
        let number = |value: &str| {
            if value == "-" {
                Some(None)
            } else {
                value.parse::<u32>().ok().map(Some)
            }
        };
        let mesh = number(parts.next()?)?;
        let index = number(parts.next()?)?;
        if mesh.is_none() && index.is_some() {
            return None;
        }
        let instance = match parts.next()? {
            "-" => None,
            key => {
                let (model, rest) = key.split_once(':')?;
                let (row, scope) = rest.split_once(':')?;
                Some(crate::RowKey {
                    model: u64::from_str_radix(model, 16).ok()?,
                    row: u64::from_str_radix(row, 16).ok()?,
                    scope: u64::from_str_radix(scope, 16).ok()?,
                })
            }
        };
        let (key, namespace) = hierarchy::parse_node_reference(parts.next()?)?;
        Some(Self {
            owner: SurfaceOwner::Source(key, namespace.into()),
            placement: mesh.map(|node| (node, index)),
            instance,
        })
    }

    pub(super) fn locate_instance(
        &self,
        model: &SceneModel,
        geometry: &SceneGeometry,
    ) -> Option<usize> {
        let SurfaceOwner::Source(key, namespace) = &self.owner else {
            return None;
        };
        let row = model.resolve_node_key(*key, namespace)?;
        if self.instance.is_none() {
            let (mesh, index) = self.placement.map_or((-1, -1), |(node, index)| {
                (mesh_node_index(node), index.map_or(-1, i64::from))
            });
            let index = geometry.instance_index([i64::from(row), mesh, index])?;
            return (Self::placement(&geometry[index]) == (self.placement, None)).then_some(index);
        }
        let mut matches = geometry.objects().iter().enumerate().filter(|(_, object)| {
            object.scene_row() == Some(row)
                && object.section_source.is_none()
                && !object.projected_decal
                && Self::placement(object) == (self.placement, self.instance)
        });
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }

    fn placement(object: &SceneObject) -> (Option<(u32, Option<u32>)>, Option<crate::RowKey>) {
        let placement = object.imported_placement();
        let Some((source, order)) = object.surface_instances.as_ref().zip(object.instance_order)
        else {
            return (placement, None);
        };
        let Some(key) = source.key(order.ordinal) else {
            return (placement, None);
        };
        let placement = placement.map(|(node, index)| {
            // Table expansion prefixes the imported instance index with the
            // outer source index. Only the inner address is stable across reorders.
            let inner = index
                .filter(|_| source.nested)
                .map(|index| index % MAX_MESH_INSTANCES as u32);
            (node, inner)
        });
        (placement, Some(key))
    }
}

/// A material-independent point attached to a specific mesh triangle and instance.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSurfaceAnchor {
    identity: SceneSurfaceIdentity,
    vertex: usize,
    triangle: [[f32; 3]; 3],
    weights: [f32; 3],
}

impl SceneSurfaceAnchor {
    fn new(model: &SceneModel, object: &SceneObject, hit: SurfaceHit) -> Option<Self> {
        if hit.topology != MeshTopology::Triangles
            || object.section_source.is_some()
            || object.projected_decal
        {
            return None;
        }
        Some(Self {
            identity: SceneSurfaceIdentity::stable(model, object)?,
            vertex: hit.vertex,
            triangle: object
                .mesh
                .triangle_at(hit.vertex)
                .map(|vertex| vertex.position),
            weights: hit.weights,
        })
    }

    fn position(&self, object: &SceneObject) -> Option<Point3D> {
        object.anchored_triangle_position(self.vertex, self.triangle, self.weights)
    }

    /// Find this surface's source node in the current scene snapshot.
    pub fn owner_row(&self, model: &SceneModel) -> Option<u32> {
        let SurfaceOwner::Source(key, namespace) = &self.identity.owner else {
            return None;
        };
        model.resolve_node_key(*key, namespace)
    }

    /// Update the source identity after the editor safely rematches the node.
    pub fn rebind_owner(&mut self, model: &SceneModel, row: u32) -> bool {
        if self.identity.instance.is_none()
            && self
                .identity
                .placement
                .is_some_and(|(_, index)| index.is_some())
        {
            return false;
        }
        let Some((key, namespace)) = model.node_key(row) else {
            return false;
        };
        if model.resolve_node_key(key, namespace) != Some(row) {
            return false;
        }
        self.identity.owner = SurfaceOwner::Source(key, namespace.clone());
        true
    }
}

/// An opaque surface attachment and its most recently resolved world point.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceAnchor3D {
    anchor: Option<Arc<SceneSurfaceAnchor>>,
    pub valid: bool,
    pub position: Point3D,
}

impl SurfaceAnchor3D {
    fn captured(anchor: SceneSurfaceAnchor, position: Point3D) -> Self {
        Self {
            anchor: Some(Arc::new(anchor)),
            valid: true,
            position,
        }
    }

    fn resolved(mut self, position: Option<Point3D>) -> Self {
        self.valid = position.is_some();
        self.position = position.unwrap_or_default();
        self
    }
}

/// A prepared Item2D rectangle in the viewport camera's world space.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenePanelBounds {
    pub plane: [[f32; 3]; 3],
    pub size: [f32; 2],
    pub section_rank: u16,
}

impl ScenePanelBounds {
    fn corners(self) -> [[f32; 3]; 4] {
        let [origin, right, down] = self.plane.map(Vector3::from);
        let right = right * self.size[0];
        let down = down * self.size[1];
        [origin, origin + right, origin + right + down, origin + down].map(Into::into)
    }
}

/// Prefix reserved for viewport-local Item2D controller sources.
#[doc(hidden)]
pub const SCENE_PANEL_SOURCE_PREFIX: &str = "@xrack-panel/";

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneQueryPanel {
    pub bounds: ScenePanelBounds,
    pub id: Arc<str>,
    pub row: i64,
    pub source: Option<Arc<str>>,
    pub content: Option<SceneItemSource>,
}

#[doc(hidden)]
pub enum SceneUiHit {
    Panel { index: usize, position: [f32; 2] },
    Texture(SceneTextureHit),
    Blocked,
}

/// The mapping of a captured texture to the source's untransformed layout pixels.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneTextureMapping {
    pub bounds: [f32; 4],
    pub inverse: [f32; 6],
}

impl SceneTextureMapping {
    pub fn layout_point(self, uv: [f32; 2]) -> [f32; 2] {
        let [x, y, width, height] = self.bounds;
        let [u, v] = uv.map(|value| value.min(1.0 - f32::EPSILON));
        let [a, b, c, d, tx, ty] = self.inverse;
        let captured = Vector2::new(x + u * width, y + v * height);
        (Matrix2::new(a, c, b, d) * captured + Vector2::new(tx, ty)).into()
    }

    fn item_point(self, uv: [f32; 2]) -> Option<crate::Point2D> {
        let [x, y] = self.layout_point(uv);
        let [left, top, width, height] = self.bounds;
        let local = [x - left, y - top];
        ((0.0..width).contains(&local[0]) && (0.0..height).contains(&local[1])).then(|| {
            let [x, y] = local.map(f64::from);
            crate::Point2D::new(crate::Length(x), crate::Length(y))
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneItemSource {
    pub mapping: SceneTextureMapping,
    pub children: Option<SceneItemPicker>,
}

impl SceneItemSource {
    fn child_at(&self, uv: [f32; 2]) -> Option<SceneItemChildHit> {
        self.children
            .as_ref()?
            .0
            .pick(self.mapping.layout_point(uv))
    }
}

/// A layout-owned snapshot of geometry in a 2D surface.
#[doc(hidden)]
pub trait SceneItemPicking: std::any::Any {
    fn pick(&self, source_point: [f32; 2]) -> Option<SceneItemChildHit>;
    fn same_geometry(&self, other: &dyn std::any::Any) -> bool;
}

#[doc(hidden)]
#[derive(Clone)]
pub struct SceneItemPicker(std::rc::Rc<dyn SceneItemPicking>);

impl SceneItemPicker {
    pub fn new(geometry: impl SceneItemPicking) -> Self {
        Self(std::rc::Rc::new(geometry))
    }
}

impl std::fmt::Debug for SceneItemPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneItemPicker").finish_non_exhaustive()
    }
}

impl PartialEq for SceneItemPicker {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0) || self.0.same_geometry(other.0.as_ref())
    }
}

#[doc(hidden)]
#[derive(Debug, PartialEq)]
pub struct SceneItemChildHit {
    pub id: Option<Arc<str>>,
    pub kind: crate::ItemKind,
    pub position: crate::Point2D,
}

#[doc(hidden)]
pub type SceneTextureSources = BTreeMap<Arc<str>, Option<SceneItemSource>>;

struct ItemSurfaceHit<'a> {
    object: &'a SceneObject,
    hit: SurfaceHit,
    item: &'a SceneItemTexture,
    uv: [f32; 2],
    tile: [i64; 2],
}

enum UiSurface<'a> {
    Panel {
        index: usize,
        position: [f32; 2],
        distance: f32,
    },
    Texture(ItemSurfaceHit<'a>),
    Blocked,
}

impl<'a> ItemSurfaceHit<'a> {
    fn new(object: &'a SceneObject, hit: SurfaceHit) -> Option<Self> {
        if hit.topology != MeshTopology::Triangles || !object.is_pickable() {
            return None;
        }
        let item = object.mesh.material_at(hit.vertex)?.base_item.as_ref()?;
        let uv = object.surface_uv_at(hit, item.uv_slot);
        let (uv, tile) = item.project(uv)?;
        Some(Self {
            object,
            hit,
            item,
            uv,
            tile,
        })
    }

    fn texture_hit(self, model: &SceneModel) -> SceneTextureHit {
        SceneTextureHit {
            source: self.item.source_key(),
            surface: SceneTextureSurface::new(model, self.object),
            uv: self.uv,
            tile: self.tile,
        }
    }
}

impl<'a> SceneRay<'a> {
    pub(crate) fn new(ray: Ray3D, min: f32, max: f32, layers: u64) -> Self {
        Self {
            ray,
            min,
            max,
            layers,
            eye: None,
            raster: None,
            surface_interval: Some([min, max]),
            scoped_sections: None,
            visibility: None,
            renderables: effect::CaptureRenderables::All,
        }
    }

    pub(crate) fn with_camera(mut self, eye: [f32; 3]) -> Self {
        self.eye = Some(eye);
        self
    }

    pub(crate) fn with_visibility(mut self, visibility: Option<&'a SceneVisibility>) -> Self {
        self.visibility = visibility;
        self
    }

    pub(crate) fn with_renderables(mut self, renderables: effect::CaptureRenderables) -> Self {
        self.renderables = renderables;
        self
    }

    pub(crate) fn with_viewport(
        mut self,
        camera: &'a SceneCamera,
        cursor: crate::Point2D,
        scale: [f64; 2],
    ) -> Self {
        self.eye = Some(camera.eye_position());
        self.raster = Some((screen_pick::RasterView::new(camera, scale), cursor));
        self
    }

    pub(crate) fn with_section(mut self, camera: &'a SceneCamera) -> Self {
        self.surface_interval = camera.section_interval(self.ray, [self.min, self.max]);
        self.scoped_sections = camera
            .sections()
            .has_scoped_planes()
            .then_some(camera.sections());
        self
    }

    fn raster_hit(&self, object: &SceneObject) -> Option<SurfaceHit> {
        let size = object.mesh.raster_size();
        if size == 0.0 {
            return None;
        }
        let (view, cursor) = self.raster?;
        let region = view.point_region(cursor, size)?;
        object.raster_hit(
            view,
            cursor,
            &region,
            self.ray,
            [self.min, self.max],
            self.renderables,
        )
    }

    fn hit_triangle(&self, object: &SceneObject, max: f32) -> Option<SurfaceHit> {
        object
            .is_pickable()
            .then(|| self.surface_hit(object, max))
            .flatten()
    }

    fn interval_for(&self, rank: u16) -> Option<[f32; 2]> {
        let interval = self.surface_interval?;
        match self.scoped_sections {
            Some(sections) => sections.ray_interval(self.ray, interval, rank),
            None => Some(interval),
        }
    }

    fn surface_hit(&self, object: &SceneObject, max: f32) -> Option<SurfaceHit> {
        let [start, end] = self.interval_for(object.section_rank())?;
        object.capture_surface(self.ray, start, max.min(end), self.renderables)
    }

    fn hit_object(&self, object: &SceneObject, max: f32) -> Option<SurfaceHit> {
        let triangle = self.hit_triangle(object, max);
        if object.is_pickable()
            && let Some(raster) = self.raster_hit(object)
            && raster.distance <= max
            && raster.precedes_triangle(triangle)
        {
            Some(raster)
        } else {
            triangle
        }
    }

    fn includes(&self, index: usize, object: &SceneObject) -> bool {
        object.layers & self.layers != 0
            && self.eye.is_none_or(|eye| object.visible_at_distance(eye))
            && self
                .visibility
                .is_none_or(|visible| visible.contains(index as u32))
    }

    fn visit(
        self,
        geometry: &SceneGeometry,
        rows: &RayRows,
        allow_unpickable: bool,
        intersect: impl Fn(&SceneObject, f32) -> Option<SurfaceHit>,
        mut visit: impl FnMut((usize, SurfaceHit), f64) -> f64,
    ) {
        if self.layers == 0 || rows.is_empty() {
            return;
        }
        if let Some([start, end]) = self.surface_interval {
            let span = BoundsSegment {
                origin: self.ray.origin.cast(),
                direction: self.ray.direction.cast(),
                min: f64::from(start),
                max: f64::from(end),
                expansion: Vector3::zeros(),
            };
            geometry.visit_ray(span, |index, limit| {
                let object = &geometry[index];
                if self.includes(index, object)
                    && rows.contains(object)
                    && let Some(hit) = intersect(object, limit as f32)
                {
                    visit((index, hit), limit)
                } else {
                    limit
                }
            });
        }
        if geometry.raster_size() > 0.0
            && let Some((view, cursor)) = self.raster
            && let Some(region) = view.point_region(cursor, geometry.raster_size())
        {
            geometry.visit_selection(&region, |index, _| {
                let object = &geometry[index];
                if (allow_unpickable || object.is_pickable())
                    && self.includes(index, object)
                    && rows.contains(object)
                    && let Some(hit) = self.raster_hit(object)
                {
                    visit((index, hit), f64::from(self.max));
                }
            });
        }
    }

    fn nearest(self, geometry: &SceneGeometry, rows: &RayRows) -> Option<(usize, SurfaceHit)> {
        if let RayRows::Instance(address) = rows
            && !geometry.has_section_caps
        {
            if self.layers == 0 {
                return None;
            }
            let index = geometry.instance_index(*address)?;
            let object = &geometry[index];
            return self
                .includes(index, object)
                .then(|| self.hit_object(object, self.max))
                .flatten()
                .map(|hit| (index, hit));
        }
        self.nearest_matching(geometry, rows, false, |object, max| {
            self.hit_triangle(object, max)
        })
    }

    fn nearest_matching(
        self,
        geometry: &SceneGeometry,
        rows: &RayRows,
        allow_unpickable: bool,
        intersect: impl Fn(&SceneObject, f32) -> Option<SurfaceHit>,
    ) -> Option<(usize, SurfaceHit)> {
        let mut nearest = None;
        self.visit(geometry, rows, allow_unpickable, intersect, |hit, limit| {
            if nearest.is_none_or(|prior| surface_order(&hit, &prior).is_lt()) {
                nearest = Some(hit);
                f64::from(hit.1.distance)
            } else {
                limit
            }
        });
        nearest
    }

    fn nearest_panel(
        self,
        panels: impl Iterator<Item = ScenePanelBounds>,
        mut limit: f32,
    ) -> Option<(usize, [f32; 2], f32)> {
        let mut result = None;
        if self.layers == 0 {
            return None;
        }
        for (index, panel) in panels.enumerate() {
            if let Some((position, distance)) = self.panel_intersection(panel, limit) {
                limit = distance;
                result = Some((index, position, distance));
            }
        }
        result
    }

    fn panel_intersection(self, panel: ScenePanelBounds, limit: f32) -> Option<([f32; 2], f32)> {
        let [start, end] = self.interval_for(panel.section_rank)?;
        let [origin, right, down] = panel.plane.map(Vector3::from);
        let normal = right.cross(&down);
        let distance = (origin - self.ray.origin).dot(&normal) / self.ray.direction.dot(&normal);
        if !distance.is_finite() || distance < start || distance > limit.min(end) {
            return None;
        }
        let delta = self.ray.origin + self.ray.direction * distance - origin;
        let normal_length = normal.norm_squared();
        let x = delta.cross(&down).dot(&normal) / normal_length;
        let y = right.cross(&delta).dot(&normal) / normal_length;
        ((0.0..panel.size[0]).contains(&x) && (0.0..panel.size[1]).contains(&y))
            .then_some(([x, y], distance))
    }

    fn nearest_ui(
        self,
        model: &SceneModel,
        geometry: &SceneGeometry,
        panels: impl Iterator<Item = ScenePanelBounds>,
        texture_input: bool,
    ) -> Option<SceneUiHit> {
        Some(match self.ui_surface(geometry, panels, texture_input)? {
            UiSurface::Panel {
                index, position, ..
            } => SceneUiHit::Panel { index, position },
            UiSurface::Texture(surface) => SceneUiHit::Texture(surface.texture_hit(model)),
            UiSurface::Blocked => SceneUiHit::Blocked,
        })
    }

    fn ui_surface<'b>(
        self,
        geometry: &'b SceneGeometry,
        panels: impl Iterator<Item = ScenePanelBounds>,
        texture_input: bool,
    ) -> Option<UiSurface<'b>> {
        let texture = texture_input.then(|| self.item_surface(geometry)).flatten();
        let limit = texture
            .as_ref()
            .and_then(Option::as_ref)
            .map_or(self.max, |texture| texture.hit.distance);
        if let Some((index, position, distance)) = self.nearest_panel(panels, limit)
            && (texture.as_ref().is_some_and(Option::is_some)
                || !self.occluded_before(geometry, distance))
        {
            return Some(UiSurface::Panel {
                index,
                position,
                distance,
            });
        }
        texture.map(|surface| surface.map_or(UiSurface::Blocked, UiSurface::Texture))
    }

    fn occluded_before(self, geometry: &SceneGeometry, distance: f32) -> bool {
        if !self.renderables.includes(false) || distance <= self.min {
            return false;
        }
        let ray = Self {
            max: self.max.min(distance),
            surface_interval: self
                .surface_interval
                .map(|[start, end]| [start, end.min(distance)]),
            renderables: effect::CaptureRenderables::Opaque,
            ..self
        };
        ray.nearest_matching(geometry, &RayRows::All, true, |object, max| {
            let [start, end] = ray.interval_for(object.section_rank())?;
            object.spatial_occluder(ray.ray, start, max.min(end))
        })
        .is_some_and(|(_, hit)| hit.distance < distance)
    }

    pub(crate) fn hit_item(
        self,
        model: &SceneModel,
        geometry: &SceneGeometry,
        sources: Option<&SceneTextureSources>,
        panels: &[SceneQueryPanel],
        scope: u64,
    ) -> Option<Hit3D> {
        self.hit_ui(model, geometry, sources, panels, scope)
            .filter(Hit3D::item_input)
    }

    fn hit_ui(
        self,
        model: &SceneModel,
        geometry: &SceneGeometry,
        sources: Option<&SceneTextureSources>,
        panels: &[SceneQueryPanel],
        scope: u64,
    ) -> Option<Hit3D> {
        match self.ui_surface(geometry, panels.iter().map(|panel| panel.bounds), true)? {
            UiSurface::Panel {
                index,
                position,
                distance,
            } => self.describe_panel(&panels[index], position, distance, scope),
            UiSurface::Texture(surface) => self.describe_texture(model, surface, sources?, scope),
            UiSurface::Blocked => None,
        }
    }

    pub(crate) fn hit_scene(
        self,
        model: &SceneModel,
        geometry: &SceneGeometry,
        sources: Option<&SceneTextureSources>,
        panels: &[SceneQueryPanel],
        scope: u64,
    ) -> Hit3D {
        let nearest = self.nearest(geometry, &RayRows::All);
        if sources.is_some_and(|sources| !sources.is_empty()) || !panels.is_empty() {
            // A farther 2D surface cannot win over the nearest pickable mesh.
            // Keep equal depths so a texture on that mesh can win.
            let max = nearest.map_or(self.max, |(_, hit)| hit.distance);
            let ray = Self {
                max,
                surface_interval: self
                    .surface_interval
                    .map(|[start, end]| [start, end.min(max)]),
                ..self
            };
            if let Some(hit) = ray.hit_ui(model, geometry, sources, panels, scope) {
                return hit;
            }
        }
        nearest.map_or_else(Hit3D::default, |(index, hit)| {
            geometry[index].describe_hit(self.ray, hit).into()
        })
    }

    pub(crate) fn hit_scene_all(
        self,
        model: &SceneModel,
        geometry: &SceneGeometry,
        sources: Option<&SceneTextureSources>,
        panels: &[SceneQueryPanel],
        scope: u64,
    ) -> VecModel<Hit3D> {
        if self.layers == 0 {
            return VecModel::default();
        }
        // Later-mounted panels win equal-depth ties. At equal distance a panel
        // also precedes any geometry, as it does in the single-hit query.
        let mut hits: Vec<_> = panels
            .iter()
            .rev()
            .filter_map(|panel| {
                let (position, distance) = self.panel_intersection(panel.bounds, self.max)?;
                self.describe_panel(panel, position, distance, scope)
            })
            .collect();
        let geometry_hits = self.collect_hits(geometry, &RayRows::All, |object, hit| {
            let item = sources.and_then(|sources| {
                self.describe_texture(model, ItemSurfaceHit::new(object, hit)?, sources, scope)
            });
            item.unwrap_or_else(|| object.describe_hit(self.ray, hit).into())
        });
        hits.extend(geometry_hits);
        hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        hits.into()
    }

    fn describe_panel(
        self,
        panel: &SceneQueryPanel,
        [x, y]: [f32; 2],
        distance: f32,
        scope: u64,
    ) -> Option<Hit3D> {
        let [u, v] = [x / panel.bounds.size[0], y / panel.bounds.size[1]];
        let content = panel.content.as_ref();
        let mapped = content.and_then(|content| content.mapping.item_point([u, v]));
        let source = mapped.and(panel.source.clone());
        let item_position = mapped.unwrap_or_else(|| {
            crate::Point2D::new(crate::Length(f64::from(x)), crate::Length(f64::from(y)))
        });
        let [_, right, down] = panel.bounds.plane.map(Vector3::from);
        let normal = down.cross(&right).try_normalize(0.0)?;
        let [nx, ny, nz] = normal.map(f64::from).into();
        let [wx, wy, wz] = (self.ray.origin + self.ray.direction * distance)
            .map(f64::from)
            .into();
        Some(Hit3D::from_data(Hit3DData {
            valid: true,
            entering: false,
            object_id: panel.id.to_string(),
            row_index: panel.row,
            mesh_node_index: -1,
            instance_index: -1,
            section_plane_index: -1,
            distance: f64::from(distance),
            position: Point3D::new(wx, wy, wz),
            normal: Vector3D::new(nx, ny, nz),
            local_position: Point3D::new(f64::from(x), f64::from(y), 0.0),
            local_normal: Vector3D::new(0.0, 0.0, 1.0),
            item: Some(Box::new(Hit3DItem {
                source,
                position: item_position,
                child: content.and_then(|content| content.child_at([u, v])),
                scope,
                texture: None,
            })),
            u: f64::from(u),
            v: f64::from(v),
        }))
    }

    fn item_surface(self, geometry: &SceneGeometry) -> Option<Option<ItemSurfaceHit<'_>>> {
        let (index, hit) =
            self.nearest_matching(geometry, &RayRows::All, true, |object, max| {
                self.surface_hit(object, max)
            })?;
        Some(ItemSurfaceHit::new(&geometry[index], hit))
    }

    fn describe_texture(
        self,
        model: &SceneModel,
        surface: ItemSurfaceHit<'_>,
        sources: &SceneTextureSources,
        scope: u64,
    ) -> Option<Hit3D> {
        let content = sources.get(surface.item.source())?.as_ref()?;
        Some(Hit3D::from_surface(
            surface.object.describe_hit(self.ray, surface.hit),
            Some(Box::new(Hit3DItem {
                source: Some(surface.item.source_key()),
                position: content.mapping.item_point(surface.uv)?,
                child: content.child_at(surface.uv),
                scope,
                texture: Some(SceneTextureContact {
                    surface: SceneTextureSurface::new(model, surface.object),
                    tile: surface.tile,
                }),
            })),
        ))
    }

    pub(crate) fn id(self, geometry: &SceneGeometry) -> String {
        self.nearest(geometry, &RayRows::All)
            .map_or_else(String::new, |(index, _)| geometry[index].id.clone())
    }

    pub(crate) fn first(self, geometry: &SceneGeometry, rows: &RayRows) -> Hit3D {
        self.nearest(geometry, rows)
            .map_or_else(Hit3D::default, |(index, hit)| {
                geometry[index].describe_hit(self.ray, hit).into()
            })
    }

    pub(crate) fn all(self, geometry: &SceneGeometry, rows: &RayRows) -> VecModel<Hit3D> {
        self.collect_hits(geometry, rows, |object, hit| {
            object.describe_hit(self.ray, hit).into()
        })
        .into()
    }

    fn collect_hits(
        self,
        geometry: &SceneGeometry,
        rows: &RayRows,
        describe: impl Fn(&SceneObject, SurfaceHit) -> Hit3D,
    ) -> Vec<Hit3D> {
        let mut hits = Vec::new();
        self.visit(
            geometry,
            rows,
            false,
            |object, max| self.hit_triangle(object, max),
            |hit, limit| {
                hits.push(hit);
                limit
            },
        );
        hits.sort_unstable_by(surface_order);
        // Ray traversal order is independent of authored order. By reducing the
        // sorted hits, keep one ordinary surface per row and one per
        // glTF instance address. The source node disambiguates instance tables.
        let mut seen = std::collections::HashSet::new();
        hits.into_iter()
            .filter_map(|(index, hit)| {
                let object = &geometry[index];
                let row = object.scene_row();
                let placement = object
                    .imported_placement()
                    .and_then(|(node, instance)| instance.map(|index| (node, index)));
                seen.insert((
                    row,
                    placement,
                    row.is_none().then_some(
                        object
                            .section_source
                            .as_ref()
                            .map_or(index, |source| source.object_index),
                    ),
                ))
                .then(|| describe(object, hit))
            })
            .collect()
    }
}

fn surface_order(a: &(usize, SurfaceHit), b: &(usize, SurfaceHit)) -> std::cmp::Ordering {
    let (a_index, a) = a;
    let (b_index, b) = b;
    if a.distance != b.distance {
        a.distance.total_cmp(&b.distance)
    } else {
        a.blended.cmp(&b.blended).then_with(|| {
            if a.blended {
                b_index.cmp(a_index).then_with(|| b.vertex.cmp(&a.vertex))
            } else {
                a_index.cmp(b_index).then_with(|| a.vertex.cmp(&b.vertex))
            }
        })
    }
}

fn sorted_surfaces(objects: &[SceneObject], ray: Ray3D, max: f32) -> Vec<(usize, SurfaceHit)> {
    let mut hits: Vec<_> = objects
        .iter()
        .enumerate()
        .filter_map(|(index, object)| {
            // Keep layer-zero objects out of the public slice queries.
            (object.layers != 0)
                .then(|| object.hit(ray, 0.0, max))
                .flatten()
                .map(|hit| (index, hit))
        })
        .collect();
    hits.sort_unstable_by(surface_order);
    hits
}

pub(crate) fn trace_surfaces<'a>(
    objects: &'a [SceneObject],
    query: SceneRay<'_>,
) -> Option<RayHit<'a>> {
    let (object, surface) = nearest_surface(objects, query)?;
    Some(object.describe_hit(query.ray, surface))
}

pub(crate) fn trace_id<'a>(objects: &'a [SceneObject], query: SceneRay<'_>) -> Option<&'a str> {
    nearest_surface(objects, query).map(|(object, _)| object.id.as_str())
}

fn nearest_surface<'a>(
    objects: &'a [SceneObject],
    query: SceneRay<'_>,
) -> Option<(&'a SceneObject, SurfaceHit)> {
    nearest_candidates(objects.iter().enumerate(), query)
}

/// Refine a conservative candidate mask in original draw order. Keep the
/// original indices for layer selection, ties and instance identities.
#[doc(hidden)]
pub fn ray_hit_candidates(
    objects: &[SceneObject],
    origin: Point3D,
    direction: Vector3D,
    max_distance: f64,
    layers: Option<i64>,
    mask: &[u32],
) -> Hit3D {
    let Some(query) = world_query(origin, direction, max_distance, layers) else {
        return Hit3D::default();
    };
    let candidates = mask
        .iter()
        .copied()
        .enumerate()
        .flat_map(|(word, mut bits)| {
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let index = word * 32 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                objects.get(index).map(|item| (index, item))
            })
        });
    nearest_candidates(candidates, query)
        .map(|(object, hit)| Hit3D::from(object.describe_hit(query.ray, hit)))
        .unwrap_or_default()
}

fn nearest_candidates<'a>(
    objects: impl Iterator<Item = (usize, &'a SceneObject)>,
    query: SceneRay<'_>,
) -> Option<(&'a SceneObject, SurfaceHit)> {
    let mut best: Option<(&SceneObject, SurfaceHit)> = None;
    let mut closest = query.max;
    for (index, item) in objects {
        if query.includes(index, item)
            && let Some(hit) = if query.raster.is_some() {
                query.hit_object(item, closest)
            } else {
                item.hit(query.ray, query.min, closest)
            }
            && hit.precedes(best.map(|(_, surface)| surface))
        {
            closest = hit.distance;
            best = Some((item, hit));
        }
    }
    best
}

pub fn direction(yaw: f64, elevation: f64) -> [f32; 3] {
    let yaw = yaw.rem_euclid(360.0).to_radians() as f32;
    let elevation = elevation.clamp(-90.0, 90.0).to_radians() as f32;
    [
        yaw.sin() * elevation.cos(),
        elevation.sin(),
        yaw.cos() * elevation.cos(),
    ]
}
