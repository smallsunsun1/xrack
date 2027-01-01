//! Camera projections shared by rendering, shadow cascades and viewport picking.

mod framing;
mod input;
mod inspection;
mod lens;
mod picking;
mod projection;
mod query;

use input::project_clipped_bounds;
use inspection::resolve_anchors_in_geometry;
pub use inspection::{
    inspect_scene_instances, inspect_scene_section, inspect_scene_surface_anchor,
    inspect_scene_transform, inspect_scene_view, measure_path, resolve_scene_surface_anchors,
    resolve_surface_anchor,
};
use lens::lens_axis;
pub use picking::{
    hit_all_camera, hit_all_objects, hit_camera, hit_instance, hit_instance_camera, hit_model,
    hit_objects, hit_row, hit_row_camera, hit_subset, hit_subset_camera, pick_camera, pick_in_rect,
    pick_in_rect_camera, pick_model, pick_objects,
};
use picking::{pick_rect_rows, rect_geometry_rows, sorted_rect_rows};
use projection::depth_range;
pub use projection::{project, project_camera, unproject, unproject_camera};

pub(crate) use crate::scene3d::prepared::camera::CameraNode;
use crate::scene3d::prepared::camera::Projection;
pub use crate::scene3d::prepared::camera::{CAMERA_MATRIX_FIELDS, Point3D, SceneCameraSettings};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use crate::scene3d::visibility::{Frustum, SceneVisibility};
use nalgebra::{Matrix3, Matrix4, Unit, UnitQuaternion, Vector3, Vector4};
use xrack_syntax::builtins::{SCENE_CAMERA_FOV_AXES, SCENE_CAMERA_KINDS, SCENE_CAMERA_LENS_BOUNDS};

use crate::{
    Bounds2D, Length, Node, Point2D, RecordValue, Value, VecModel, Vector3D,
    scene3d::bounds::Bounds3D,
    scene3d::effect::{CaptureModels, CaptureRenderables, SceneScissor, viewport_models},
    scene3d::hierarchy::{SceneGeometry, SceneModel, SelectedCamera},
    scene3d::rotation::look_at_basis,
    scene3d::{
        Hit3D, Instance3D, Ray3D, RayRows, SceneObject, ScenePanelBounds, SceneQueryPanel,
        SceneRay, SceneSurfaceAnchor, SceneSurfaceIdentity, SceneTextureSources, SceneUiHit,
        SurfaceAnchor3D, direction, nearest_point_in, trace_id, trace_surfaces, world_query,
    },
};

const NEAR: f32 = 0.1;
const FAR: f32 = 100.0;
const ORBIT_FOCAL: f32 = 2.414_213_7; // 45 degree vertical field of view

/// A camera target injected into a prepared preview frame.
#[doc(hidden)]
pub const PREVIEW_CAMERA_FIT: &str = "__xr-preview-camera-fit";
#[doc(hidden)]
pub const PREVIEW_CAMERA_ORBIT: &str = "__xr-preview-camera-orbit";
#[doc(hidden)]
pub const PREVIEW_CAMERA_PAN: &str = "__xr-preview-camera-pan";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[doc(hidden)]
pub struct PreviewCameraNavigation {
    pub orbit: Vector3D,
    pub pan: Point2D,
}

impl PreviewCameraNavigation {
    /// Apply deltas measured in logical pixels, or wheel units for zoom.
    pub fn nudge(&mut self, orbit: [f64; 2], pan: [f64; 2], zoom: f64) -> bool {
        if orbit
            .into_iter()
            .chain(pan)
            .chain([zoom])
            .any(|v| !v.is_finite())
        {
            return false;
        }
        let bounded = |v: f64| v.clamp(-32000.0, 32000.0);
        let next = Self {
            orbit: Vector3D::new(
                (self.orbit.x + bounded(orbit[0]) * 0.006).rem_euclid(std::f64::consts::TAU),
                (self.orbit.y + bounded(orbit[1]) * 0.006).clamp(-1.48, 1.48),
                (self.orbit.z + bounded(zoom) * 0.003).clamp(-3.5, 3.5),
            ),
            pan: Point2D::new(
                Length(bounded(self.pan.x.0 + bounded(pan[0]))),
                Length(bounded(self.pan.y.0 + bounded(pan[1]))),
            ),
        };
        let changed = next != *self;
        *self = next;
        changed
    }
}

/// The projected logical-pixel position and its positive camera-space depth.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectedPoint3D {
    pub point: Point2D,
    pub depth: f64,
    pub valid: bool,
    pub inside: bool,
}

/// A world-space view ray and the distances retained by its lens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewRay3D {
    pub origin: Point3D,
    pub direction: Vector3D,
    pub near_distance: f64,
    pub far_distance: f64,
    pub valid: bool,
}

impl ViewRay3D {
    /// Intersect the retained segment with a world plane.
    pub fn plane_hit(self, plane_point: Point3D, plane_normal: Vector3D) -> Hit3D {
        let vector = |point: Point3D| Vector3::new(point.x, point.y, point.z);
        let origin = vector(self.origin);
        let point = vector(plane_point);
        let ray_direction = self.direction.normalized();
        let plane_normal = plane_normal.normalized();
        let direction = Vector3::new(ray_direction.x, ray_direction.y, ray_direction.z);
        let normal = Vector3::new(plane_normal.x, plane_normal.y, plane_normal.z);
        if !self.valid
            || !origin
                .iter()
                .chain(point.iter())
                .chain(normal.iter())
                .all(|v| v.is_finite())
            || !self.near_distance.is_finite()
            || self.near_distance < 0.0
            || self.far_distance <= self.near_distance
            || self.far_distance.is_nan()
        {
            return Hit3D::default();
        }
        let denominator = direction.dot(&normal);
        if !denominator.is_finite() || denominator.abs() < 1e-8 {
            return Hit3D::default();
        }
        let distance = (point - origin).dot(&normal) / denominator;
        let position = origin + direction * distance;
        if !(self.near_distance..=self.far_distance).contains(&distance)
            || !position.iter().all(|coordinate| coordinate.is_finite())
        {
            return Hit3D::default();
        }
        let normal = Vector3D::new(normal.x, normal.y, normal.z);
        Hit3D::from_data(super::Hit3DData {
            valid: true,
            entering: denominator < 0.0,
            object_id: String::new(),
            row_index: -1,
            mesh_node_index: -1,
            instance_index: -1,
            section_plane_index: -1,
            distance,
            position: Point3D::new(position.x, position.y, position.z),
            normal,
            local_position: Point3D::default(),
            local_normal: Vector3D::default(),
            item: None,
            u: 0.0,
            v: 0.0,
        })
    }
}

/// Authored inputs for a parametric Camera3D lens. Keep the source units and
/// optional bounds so mounted cameras interpolate the same inputs as live nodes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SpatialCameraLens {
    kind: &'static str,
    axis: &'static str,
    fov: f64,
    near: f64,
    far: f64,
    height: Option<f64>,
    width: Option<f64>,
    bounds: [Option<f64>; 4],
    clip_normal: Option<Vector3D>,
    reverse_depth: bool,
    frustum_culling: Option<bool>,
}

#[derive(Clone, Copy, PartialEq)]
enum ClipSpace {
    WebGpu,
    OpenGl,
}

const MATRIX_CACHE_CAPACITY: usize = 16;

#[derive(Default)]
pub(crate) struct CameraMatrixCache(RefCell<VecDeque<CachedCameraMatrix>>);

struct CachedCameraMatrix {
    coefficients: [[u64; 4]; 4],
    clip_space: ClipSpace,
    settings: Option<SceneCameraSettings>,
}

#[derive(Clone, Copy, PartialEq)]
enum DepthOrder {
    Forward,
    Reverse,
}

#[derive(Clone, Copy, PartialEq)]
pub struct SceneCamera {
    eye: Vector3<f32>,
    right: Vector3<f32>,
    up: Vector3<f32>,
    forward: Vector3<f32>,
    lens: [f32; 4],
    content: [f64; 4],
    pub(crate) lod_bias: f64,
    pub(crate) subtree_lod_bias: f64,
    layers: u64,
    settings: SceneCameraSettings,
    depth_range: [f32; 2],
    clip_offset: [f32; 2],
    clip_viewport: Option<[f32; 4]>,
    sections: super::SectionPlanes,
    section_cap_color: Option<crate::Color>,
    reflected_view: bool,
}

/// Bidirectional coordinate conversion for a camera in a laid-out viewport.
#[derive(Clone, PartialEq)]
pub(crate) struct CameraViewportMapping {
    eye: Vector3<f64>,
    view_from_world: Matrix3<f64>,
    world_from_view: Matrix3<f64>,
    clip: Matrix4<f64>,
    inverse_clip: Matrix4<f64>,
    content: [f64; 4],
    viewport: [f64; 2],
    near_depth: f64,
}

/// The inputs to screen-space LOD. In particular, orthographic sizing
/// depends on pixels per world unit and is independent of the camera pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LodProjection {
    Orthographic(f64),
    Perspective {
        eye: Vector3<f32>,
        forward: Vector3<f32>,
        near: f32,
        vertical_scale: f64,
        lateral: Option<[(Vector3<f32>, f64); 2]>,
    },
    Matrix {
        rows: [[f32; 4]; 3],
        viewport: [f64; 2],
    },
}

/// Resolved half-spaces shared by all faces of an in-flight reflection capture.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneSectionSnapshot {
    planes: super::SectionPlanes,
    cap: Option<crate::Color>,
}

/// The scene draw selected for viewport input. Ordinary scene queries retain
/// their original camera and scene model.
#[doc(hidden)]
#[derive(Clone, PartialEq)]
pub struct SceneInputView {
    pub camera: SceneCamera,
    pub models: Option<CaptureModels>,
    pub renderables: CaptureRenderables,
    scissor: Option<SceneScissor>,
    capture: Option<InputCapture>,
}

/// Logical pixels for a polyline clipped by the current input view.
#[doc(hidden)]
pub struct ProjectedPolyline3D {
    pub clip: [Point2D; 2],
    pub markers: Vec<Point2D>,
    pub segments: Vec<[Point2D; 2]>,
}

#[derive(Clone, PartialEq)]
struct InputCapture {
    camera: SceneCamera,
    material: Option<Arc<super::CaptureMaterial>>,
    scale: f64,
}

#[doc(hidden)]
#[derive(Default)]
pub struct SceneSelectionBounds {
    pub projected: Bounds2D,
    pub world: crate::Bounds3D,
}

impl SceneInputView {
    pub fn for_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        Self::resolve(node, viewport, SceneCamera::for_view(node, viewport))
    }
}

/// The camera and model published by a laid-out SceneView3D.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct SceneViewQuery {
    camera: Option<SceneCamera>,
    active_camera: Option<ActiveCamera>,
    model: Option<Arc<SceneModel>>,
    panels: Rc<[SceneQueryPanel]>,
    input: Option<SceneInputView>,
    draw_models: Option<CaptureModels>,
    scissor: Option<SceneScissor>,
    viewport: [f64; 2],
    raster: Option<[u32; 2]>,
}

#[derive(Clone, PartialEq)]
struct ActiveCamera {
    name: Option<Arc<str>>,
    row: u32,
    node: Option<usize>,
}

impl PartialEq for SceneViewQuery {
    fn eq(&self, other: &Self) -> bool {
        self.camera == other.camera
            && self.active_camera == other.active_camera
            && self.panels == other.panels
            && self.input == other.input
            && self.draw_models == other.draw_models
            && self.scissor == other.scissor
            && self.viewport == other.viewport
            && self.raster == other.raster
            && match (&self.model, &other.model) {
                // Layout-dependent bindings can rebuild an equivalent authored
                // scene. Keep their query stable across those rebuilt snapshots.
                (Some(model), Some(other)) => {
                    Arc::ptr_eq(model, other) || (model.same_node_sources(other) && model == other)
                }
                (None, None) => true,
                _ => false,
            }
    }
}

/// Screen-space derivative of a local translation. A delta of `t` projects
/// to `t * screen_delta / (1 + t * perspective)`.
#[doc(hidden)]
pub struct SceneTranslationAxis {
    pub screen_delta: [f64; 2],
    pub perspective: f64,
}

#[doc(hidden)]
pub struct SceneTranslationGizmo {
    pub origin: Point2D,
    pub axes: [SceneTranslationAxis; 3],
    pub scale_axes: [SceneTranslationAxis; 3],
    pub rotation_axes: [SceneTranslationAxis; 3],
    pub yaw_horizontal: [f32; 2],
    pub quaternion_rotation: bool,
    pub scale_limits: [f64; 2],
    pub local_limit: f64,
}

/// A fixed world point or a point attached to a surface in a prepared scene.
#[doc(hidden)]
pub enum MeasurePoint3D {
    Fixed(Point3D),
    Surface(SurfaceAnchor3D),
}

#[doc(hidden)]
pub struct MeasuredPoint3D {
    pub position: Point3D,
    pub valid: bool,
    pub segment: f64,
    pub distance: f64,
}

/// Instance data and an anchor in the laid-out viewport, for the scene inspector.
#[doc(hidden)]
pub struct SceneInstanceInspection {
    pub instance: Instance3D,
    pub count: usize,
    pub anchor: Option<Point2D>,
}

/// A section plane and its normal handle, anchored at the visible hit.
#[doc(hidden)]
pub struct SceneSectionGizmo {
    pub source_row: Option<u8>,
    pub node_row: Option<u32>,
    pub equation: [f32; 4],
    pub origin: Point2D,
    pub axis: SceneTranslationAxis,
}

#[cfg(test)]
mod tests;
