//! Camera projections shared by rendering, shadow cascades and viewport picking.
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

#[doc(hidden)]
pub const CAMERA_MATRIX_FIELDS: [[&str; 4]; 4] = [
    ["m11", "m12", "m13", "m14"],
    ["m21", "m22", "m23", "m24"],
    ["m31", "m32", "m33", "m34"],
    ["m41", "m42", "m43", "m44"],
];

/// A position in 3D scene coordinates, measured in world units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point3D {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Point3D {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub(crate) fn narrow(self) -> Option<[f32; 3]> {
        let point = [self.x as f32, self.y as f32, self.z as f32];
        point.into_iter().all(f32::is_finite).then_some(point)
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

/// Projection settings authored on a scene camera node.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCameraSettings {
    projection: Projection,
    aspect: Option<f64>,
    near: f32,
    far: f32,
    depth_tilt: [f32; 2],
    reverse_depth: bool,
    frustum_culling: Option<bool>,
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

impl SpatialCameraLens {
    pub(super) fn from_node(node: &Node) -> Option<Self> {
        let kind = node.text("camera-kind").unwrap_or_default();
        let axis = node.text("camera-fov-axis").unwrap_or_default();
        let lookup = |choices: &[(&'static str, &str)], value| {
            choices
                .iter()
                .find(|(name, _)| *name == value)
                .map(|(name, _)| *name)
        };
        let kind = match kind {
            "" => "",
            "custom" => return None,
            name => lookup(SCENE_CAMERA_KINDS, name)?,
        };
        let axis = match axis {
            "" => "",
            name => lookup(SCENE_CAMERA_FOV_AXES, name).unwrap_or("invalid"),
        };
        Some(Self {
            kind,
            axis,
            fov: node.number("field-of-view").unwrap_or(45.0),
            near: node.number("near-clip").unwrap_or(0.01),
            far: node.number("far-clip").unwrap_or(1000.0),
            height: node.number("orthographic-height"),
            width: node.number("orthographic-width"),
            bounds: SCENE_CAMERA_LENS_BOUNDS.map(|name| node.number(name)),
            clip_normal: match node.properties.get("camera-clip-normal") {
                Some(Value::Vector3D(normal)) => Some(*normal),
                _ => None,
            },
            reverse_depth: node.boolean("camera-reverse-depth", false),
            frustum_culling: Self::frustum_culling(node),
        })
    }

    pub(super) fn frustum_culling(node: &Node) -> Option<bool> {
        match node.properties.get("frustum-culling") {
            Some(Value::Bool(enabled)) => Some(*enabled),
            _ => None,
        }
    }

    pub(super) fn settings(
        &self,
        mut sampled: impl FnMut(&str) -> Option<Value>,
    ) -> Option<SceneCameraSettings> {
        let mut number = |name| match sampled(name) {
            Some(Value::Float(value)) => Some(value),
            _ => None,
        };
        let height = number("orthographic-height").or(self.height);
        let kind = match self.kind {
            "" if height.is_some_and(|height| height > 0.0) => "orthographic",
            "" => "perspective",
            kind => kind,
        };
        let lens = SceneCameraSettings::from_record(
            kind,
            number("field-of-view").unwrap_or(self.fov),
            height.unwrap_or(10.0),
            number("near-clip").unwrap_or(self.near),
            number("far-clip").unwrap_or(self.far),
            std::array::from_fn(|index| {
                number(SCENE_CAMERA_LENS_BOUNDS[index]).or(self.bounds[index])
            }),
            number("orthographic-width").or(self.width),
        );
        let normal = match sampled("camera-clip-normal") {
            Some(Value::Vector3D(normal)) => Some(normal),
            _ => self.clip_normal,
        };
        Some(
            lens?
                .with_fov_axis(self.axis)?
                .with_clip_normal(normal)?
                .with_reverse_depth(self.reverse_depth)
                .with_frustum_culling(self.frustum_culling),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Projection {
    Perspective(f32),
    HorizontalPerspective(f32),
    Orthographic(f32),
    FixedLens {
        lens: [f32; 4],
        orthographic: bool,
    },
    OrthographicWindow {
        horizontal: [Option<f64>; 2],
        vertical: [f32; 2],
    },
    Custom {
        rows: [[f32; 4]; 4],
        reverse_row: [f32; 4],
        viewer: [f32; 4],
        reverses_winding: bool,
    },
}

impl Projection {
    const fn is_orthographic(self) -> bool {
        matches!(
            self,
            Self::Orthographic(_)
                | Self::OrthographicWindow { .. }
                | Self::FixedLens {
                    orthographic: true,
                    ..
                }
        ) || matches!(self, Self::Custom { viewer, .. } if viewer[3] == 0.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ClipSpace {
    WebGpu,
    OpenGl,
}

impl ClipSpace {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "" | "webgpu" => Some(Self::WebGpu),
            "opengl" => Some(Self::OpenGl),
            _ => None,
        }
    }
}

const MATRIX_CACHE_CAPACITY: usize = 16;

#[derive(Default)]
pub(crate) struct CameraMatrixCache(RefCell<VecDeque<CachedCameraMatrix>>);

struct CachedCameraMatrix {
    coefficients: [[u64; 4]; 4],
    clip_space: ClipSpace,
    settings: Option<SceneCameraSettings>,
}

impl CameraMatrixCache {
    pub(crate) const fn new() -> Self {
        Self(RefCell::new(VecDeque::new()))
    }

    pub(crate) fn get(&self, rows: [[f64; 4]; 4], clip_space: &str) -> Option<SceneCameraSettings> {
        let clip_space = ClipSpace::parse(clip_space)?;
        let coefficients = rows.map(|row| row.map(f64::to_bits));
        let mut matrices = self.0.borrow_mut();
        if let Some(index) = matrices.iter().position(|matrix| {
            matrix.coefficients == coefficients && matrix.clip_space == clip_space
        }) && let Some(entry) = matrices.remove(index)
        {
            let settings = entry.settings;
            matrices.push_front(entry);
            return settings;
        }
        let settings = SceneCameraSettings::prepare_custom(rows, clip_space);
        matrices.truncate(MATRIX_CACHE_CAPACITY - 1);
        matrices.push_front(CachedCameraMatrix {
            coefficients,
            clip_space,
            settings,
        });
        settings
    }
}

fn lens_axis(lower: f64, upper: f64, reference: f64, extent_depth: f32) -> Option<[f32; 2]> {
    let span = upper - lower;
    let scale = (2.0 * reference / span) as f32;
    let shift = (-(upper + lower) / span) as f32;
    (lower < upper
        && scale.is_finite()
        && scale > 0.0
        && shift.is_finite()
        && (((1.0 + shift.abs()) / scale) * extent_depth).is_finite())
    .then_some([scale, shift])
}

impl SceneCameraSettings {
    pub(crate) fn custom_from_record(
        matrix: &RecordValue,
        clip_space: &str,
        cache: &CameraMatrixCache,
    ) -> Option<Self> {
        let mut rows = [[0.0; 4]; 4];
        for (row, fields) in rows.iter_mut().zip(CAMERA_MATRIX_FIELDS) {
            for (dst, field) in row.iter_mut().zip(fields) {
                let Value::Float(value) = matrix.field(field)? else {
                    return None;
                };
                *dst = *value;
            }
        }
        cache.get(rows, clip_space)
    }

    /// An authored camera-space projection, specified in row-major order.
    #[doc(hidden)]
    pub fn custom(rows: [[f64; 4]; 4], clip_space: &str) -> Option<Self> {
        Self::prepare_custom(rows, ClipSpace::parse(clip_space)?)
    }

    fn prepare_custom(mut rows: [[f64; 4]; 4], clip_space: ClipSpace) -> Option<Self> {
        if !rows.as_flattened().iter().all(|value| value.is_finite()) {
            return None;
        }
        // Homogeneous coordinates are invariant under positive global scale.
        // Bound the coefficients before inversion and narrowing to GPU f32.
        let magnitude = rows
            .as_flattened()
            .iter()
            .map(|value| value.abs())
            .fold(0.0, f64::max);
        if magnitude == 0.0 {
            return None;
        }
        // XR camera records look down -Z. The internal view coordinates use
        // positive forward depth.
        for row in &mut rows {
            for value in row.iter_mut() {
                *value /= magnitude;
            }
            row[2] = -row[2];
        }
        if clip_space == ClipSpace::OpenGl {
            rows[2] = std::array::from_fn(|i| rows[2][i].midpoint(rows[3][i]));
        }
        let inverse = Matrix4::from_row_slice(rows.as_flattened()).try_inverse()?;
        let reverse_row = if custom_depth_order(&inverse)? == DepthOrder::Reverse {
            let authored = rows[2];
            rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
            authored
        } else {
            std::array::from_fn(|i| rows[3][i] - rows[2][i])
        }
        .map(|value| value as f32);
        let rows = rows.map(|row| row.map(|value| value as f32));
        if !rows.as_flattened().iter().all(|value| value.is_finite()) {
            return None;
        }
        // Validate the coefficients which will actually reach the GPU.
        let uploaded = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
        let inverse = uploaded.try_inverse()?;
        if !inverse.iter().all(|value| (*value as f32).is_finite()) {
            return None;
        }
        if custom_depth_order(&inverse)? != DepthOrder::Forward {
            return None;
        }
        let [near, far] = custom_depth_range(&inverse)?;
        // At the viewport center the lateral Jacobian has this sign.
        // A validated forward projection has no lateral singularity within
        // the viewport, so the sign applies to the entire image.
        let reverses_winding =
            uploaded[(0, 0)] * uploaded[(1, 1)] < uploaded[(0, 1)] * uploaded[(1, 0)];
        let center = inverse.column(2);
        let viewer = if center.w == 0.0 {
            let direction = (center.xyz() * center.z.signum()).try_normalize(0.0)?;
            [
                direction.x as f32,
                direction.y as f32,
                direction.z as f32,
                0.0,
            ]
        } else {
            let eye = center.xyz() / center.w;
            [
                eye.x as f32,
                eye.y as f32,
                eye.z as f32,
                -center.w.signum() as f32,
            ]
        };
        viewer
            .iter()
            .all(|value| value.is_finite())
            .then_some(Self {
                projection: Projection::Custom {
                    rows,
                    reverse_row,
                    viewer,
                    reverses_winding,
                },
                aspect: None,
                near,
                far,
                depth_tilt: [0.0; 2],
                reverse_depth: false,
                frustum_culling: None,
            })
    }

    pub fn from_record(
        kind: &str,
        fov: f64,
        height: f64,
        near: f64,
        far: f64,
        bounds: [Option<f64>; 4],
        width: Option<f64>,
    ) -> Option<Self> {
        if !(0.001..=100_000.0).contains(&near) || !(near + 0.001..=100_000.0).contains(&far) {
            return None;
        }
        let projection = match kind {
            "perspective" if (1.0..=175.0).contains(&fov) => {
                Projection::Perspective((fov.to_radians() * 0.5).tan().recip() as f32)
            }
            "orthographic" => {
                let [left, right, bottom, top] = bounds;
                if (bottom.is_none() || top.is_none()) && !(0.001..=100_000.0).contains(&height) {
                    return None;
                }
                if (left.is_none() || right.is_none())
                    && width.is_some_and(|width| !(0.001..=100_000.0).contains(&width))
                {
                    return None;
                }
                if bounds.iter().all(Option::is_none) && width.is_none() {
                    Projection::Orthographic((2.0 / height) as f32)
                } else {
                    let half_height = height * 0.5;
                    let vertical = lens_axis(
                        bottom.unwrap_or(-half_height),
                        top.unwrap_or(half_height),
                        1.0,
                        1.0,
                    )?;
                    let horizontal = [
                        left.or_else(|| width.map(|width| -width * 0.5)),
                        right.or_else(|| width.map(|width| width * 0.5)),
                    ];
                    if let [Some(left), Some(right)] = horizontal {
                        let [sx, dx] = lens_axis(left, right, 1.0, 1.0)?;
                        let [sy, dy] = vertical;
                        Projection::FixedLens {
                            lens: [sx, sy, dx, dy],
                            orthographic: true,
                        }
                    } else {
                        Projection::OrthographicWindow {
                            horizontal,
                            vertical,
                        }
                    }
                }
            }
            "frustum" => {
                let half = near / f64::from(ORBIT_FOCAL);
                let [left, right, bottom, top] = std::array::from_fn(|i| {
                    bounds[i].unwrap_or(if i % 2 == 0 { -half } else { half })
                });
                let [sx, dx] = lens_axis(left, right, near, far as f32)?;
                let [sy, dy] = lens_axis(bottom, top, near, far as f32)?;
                Projection::FixedLens {
                    lens: [sx, sy, dx, dy],
                    orthographic: false,
                }
            }
            _ => return None,
        };
        let (near, far) = (near as f32, far as f32);
        (near < far).then_some(Self {
            projection,
            aspect: None,
            near,
            far,
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        })
    }

    #[doc(hidden)]
    pub const fn with_reverse_depth(mut self, reverse_depth: bool) -> Self {
        self.reverse_depth = reverse_depth;
        self
    }

    #[doc(hidden)]
    pub const fn with_frustum_culling(mut self, enabled: Option<bool>) -> Self {
        self.frustum_culling = enabled;
        self
    }

    #[doc(hidden)]
    pub fn with_fov_axis(mut self, axis: &str) -> Option<Self> {
        if let Projection::Perspective(scale) = self.projection {
            self.projection = match axis {
                "" | "vertical" => Projection::Perspective(scale),
                "horizontal" => Projection::HorizontalPerspective(scale),
                _ => return None,
            };
        }
        Some(self)
    }

    /// Tilt the depth planes around their intersections with the optical axis.
    /// The normal is expressed in camera-local coordinates, with forward along -Z.
    #[doc(hidden)]
    pub fn with_clip_normal(mut self, normal: Option<Vector3D>) -> Option<Self> {
        if let Some(normal) = normal {
            if !normal.z.is_finite() || normal.z >= 0.0 {
                return None;
            }
            self.depth_tilt = [(normal.x / -normal.z) as f32, (normal.y / -normal.z) as f32];
            if self.depth_tilt.iter().any(|value| !value.is_finite()) {
                return None;
            }
        }
        Some(self)
    }

    /// A glTF perspective camera can specify its sensor aspect or omit the
    /// far clipping plane. In that case the depth projection is truly infinite.
    pub fn perspective(
        yfov: f32,
        aspect: Option<f32>,
        near: f32,
        far: Option<f32>,
    ) -> Option<Self> {
        if !(0.0..std::f32::consts::PI).contains(&yfov)
            || yfov == 0.0
            || aspect.is_some_and(|ratio| !ratio.is_finite() || ratio <= 0.0)
            || !near.is_finite()
            || near <= 0.0
            || far.is_some_and(|far| !far.is_finite() || far <= near)
        {
            return None;
        }
        let scale = (yfov * 0.5).tan().recip();
        (scale.is_finite() && scale > 0.0).then_some(Self {
            projection: Projection::Perspective(scale),
            aspect: aspect.map(f64::from),
            near,
            far: far.unwrap_or(f32::INFINITY),
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        })
    }

    pub fn orthographic(xmag: f32, ymag: f32, near: f32, far: f32) -> Option<Self> {
        let scale = ymag.recip();
        if xmag <= 0.0
            || !xmag.is_finite()
            || ymag <= 0.0
            || !ymag.is_finite()
            || !scale.is_finite()
            || !near.is_finite()
            || near < 0.0
            || !far.is_finite()
            || far <= near
        {
            return None;
        }
        Some(Self {
            projection: Projection::Orthographic(scale),
            aspect: Some(f64::from(xmag) / f64::from(ymag)),
            near,
            far,
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DepthOrder {
    Forward,
    Reverse,
}

fn custom_depth_order(inverse: &Matrix4<f64>) -> Option<DepthOrder> {
    let mut order = None;
    for [x, y] in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
        let point = inverse * Vector4::new(x, y, 0.5, 1.0);
        let derivative = inverse[(2, 2)] * point.w - inverse[(3, 2)] * point.z;
        if !point.iter().all(|value| value.is_finite()) || point.w <= 0.0 || !derivative.is_finite()
        {
            return None;
        }
        let direction = if derivative > 0.0 {
            DepthOrder::Forward
        } else if derivative < 0.0 {
            DepthOrder::Reverse
        } else {
            return None;
        };
        if order.is_some_and(|previous| previous != direction) {
            return None;
        }
        order = Some(direction);
    }
    order
}

fn custom_depth_range(inverse: &Matrix4<f64>) -> Option<[f32; 2]> {
    let mut near = f64::INFINITY;
    let mut far: f64 = 0.0;
    for [x, y] in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
        let first = inverse * Vector4::new(x, y, 0.0, 1.0);
        let last = inverse * Vector4::new(x, y, 1.0, 1.0);
        if first.w <= 0.0 || last.w < 0.0 || first.z <= 0.0 || last.z <= 0.0 {
            return None;
        }
        let start = first.xyz() / first.w;
        if !start.iter().all(|value| (*value as f32).is_finite()) {
            return None;
        }
        near = near.min(start.z);
        if last.w == 0.0 {
            far = f64::INFINITY;
        } else {
            let end = last.xyz() / last.w;
            if !end.iter().all(|value| (*value as f32).is_finite()) {
                return None;
            }
            far = far.max(end.z);
        }
    }
    let [near, far] = [near as f32, far as f32];
    (near > 0.0 && near < far).then_some([near, far])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraNode {
    pub eye: Vector3<f32>,
    pub rotation: UnitQuaternion<f32>,
    pub settings: SceneCameraSettings,
    pub lod_bias: f64,
    pub layers: u64,
}

impl CameraNode {
    pub(crate) fn aim_at(&mut self, target: Point3D, up: Option<Vector3D>) {
        if target.narrow() == Some(self.eye.into()) {
            return;
        }
        let authored_right = self.rotation * Vector3::x();
        let up = up.unwrap_or_else(|| {
            let authored_up = self.rotation * Vector3::y();
            let [x, y, z] = <[f32; 3]>::from(authored_up).map(f64::from);
            Vector3D::new(x, y, z)
        });
        let [x, y, z] = <[f32; 3]>::from(self.eye).map(f64::from);
        let eye = Point3D::new(x, y, z);
        if let Some(basis) = look_at_basis(eye, target, up, Some(authored_right.cast())) {
            self.rotation = UnitQuaternion::from_rotation_matrix(&basis.cast());
        }
    }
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

impl CameraViewportMapping {
    pub(crate) fn new(camera: SceneCamera, viewport: [f64; 2]) -> Option<Self> {
        let rows = camera
            .custom_view_clip_rows()
            .unwrap_or_else(|| camera.standard_view_clip_rows());
        let clip = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
        let inverse_clip = clip.try_inverse()?;
        let view_from_world = Matrix3::from_columns(&[camera.right, camera.up, camera.forward])
            .transpose()
            .cast::<f64>();
        Some(Self {
            eye: camera.eye.cast(),
            world_from_view: view_from_world.try_inverse()?,
            view_from_world,
            clip,
            inverse_clip,
            content: camera.content_rect(),
            viewport,
            near_depth: if camera.reverse_depth() { 1.0 } else { 0.0 },
        })
    }

    pub(crate) fn map_to_viewport(&self, world: Point3D) -> Option<Point3D> {
        let local = self.view_from_world * (Vector3::new(world.x, world.y, world.z) - self.eye);
        let clip = self.clip * local.push(1.0);
        let ndc = homogeneous_point(clip)?;
        let (near, direction) = self.view_line(ndc.x, ndc.y)?;
        let [left, top, width, height] = self.content;
        let x = (left + (0.5 + 0.5 * ndc.x) * width) / self.viewport[0];
        let y = (top + (0.5 - 0.5 * ndc.y) * height) / self.viewport[1];
        let distance = (self.world_from_view * (local - near)).dot(&direction);
        [x, y, distance]
            .into_iter()
            .all(f64::is_finite)
            .then_some(Point3D::new(x, y, distance))
    }

    pub(crate) fn map_from_viewport(&self, point: Point3D) -> Option<Point3D> {
        let [left, top, width, height] = self.content;
        let x = 2.0 * (point.x * self.viewport[0] - left) / width - 1.0;
        let y = 1.0 - 2.0 * (point.y * self.viewport[1] - top) / height;
        let (near, direction) = self.view_line(x, y)?;
        let world = self.eye + self.world_from_view * near + direction * point.z;
        world
            .iter()
            .all(|value| value.is_finite())
            .then_some(Point3D::new(world.x, world.y, world.z))
    }

    /// Use the middle depth as the second point, since the far
    /// plane can be at infinity.
    fn view_line(&self, x: f64, y: f64) -> Option<(Vector3<f64>, Vector3<f64>)> {
        let near = homogeneous_point(self.inverse_clip * Vector4::new(x, y, self.near_depth, 1.0))?;
        let middle = homogeneous_point(self.inverse_clip * Vector4::new(x, y, 0.5, 1.0))?;
        let direction = (self.world_from_view * (middle - near)).try_normalize(0.0)?;
        direction
            .iter()
            .all(|value| value.is_finite())
            .then_some((near, direction))
    }
}

fn homogeneous_point(point: Vector4<f64>) -> Option<Vector3<f64>> {
    if point.w == 0.0 || !point.iter().all(|value| value.is_finite()) {
        return None;
    }
    let result = point.xyz() / point.w;
    result
        .iter()
        .all(|value| value.is_finite())
        .then_some(result)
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

impl LodProjection {
    /// Conservative size of the authored reference geometry in logical pixels.
    pub(crate) fn size(&self, bounds: Bounds3D) -> f64 {
        if !bounds.is_finite() {
            return f64::INFINITY;
        }
        let radius = || {
            Vector3::from(std::array::from_fn(|axis| {
                (f64::from(bounds.max[axis]) - f64::from(bounds.min[axis])) * 0.5
            }))
            .norm()
        };
        match self {
            Self::Orthographic(scale) => scale * radius(),
            Self::Perspective {
                eye,
                forward,
                near,
                vertical_scale,
                lateral,
            } => {
                let center = Vector3::from(std::array::from_fn(|axis| {
                    f32::midpoint(bounds.min[axis], bounds.max[axis])
                }));
                let delta = center - eye;
                let depth = f64::from(forward.dot(&delta));
                let radius = radius();
                let nearest = depth - radius;
                if nearest <= f64::from(*near) {
                    return f64::INFINITY;
                }
                if let Some([right, up]) = lateral {
                    // Depth variation widens a sphere's lateral screen extent.
                    let extent = |(axis, scale): &(Vector3<f32>, f64)| {
                        let slope = f64::from(axis.dot(&delta)) / depth;
                        scale * slope.hypot(1.0)
                    };
                    return extent(right).max(extent(up)) * (radius / nearest);
                }
                vertical_scale * radius / nearest
            }
            Self::Matrix { rows, viewport } => {
                let mut minimum = [f64::INFINITY; 2];
                let mut maximum = [f64::NEG_INFINITY; 2];
                for index in 0..8 {
                    let [x, y, z] = std::array::from_fn(|axis| {
                        if index & (1 << axis) == 0 {
                            bounds.min[axis]
                        } else {
                            bounds.max[axis]
                        }
                    });
                    let [x, y, w] = rows.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                    if w <= 0.0 || ![x, y, w].into_iter().all(f32::is_finite) {
                        return f64::INFINITY;
                    }
                    let ndc = [x, y].map(|value| f64::from(value) / f64::from(w));
                    for axis in 0..2 {
                        minimum[axis] = minimum[axis].min(ndc[axis]);
                        maximum[axis] = maximum[axis].max(ndc[axis]);
                    }
                }
                let extent = |axis: usize| (maximum[axis] - minimum[axis]) * viewport[axis] * 0.5;
                extent(0).max(extent(1))
            }
        }
    }
}

/// Resolved half-spaces shared by all faces of an in-flight reflection capture.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneSectionSnapshot {
    planes: super::SectionPlanes,
    cap: Option<crate::Color>,
}

impl SceneCamera {
    #[doc(hidden)]
    pub fn reflection_sections(
        node: &Node,
        position: [f32; 3],
        layers: u64,
    ) -> SceneSectionSnapshot {
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        if !node.properties.contains_key("section-normal")
            && !node.properties.contains_key("section-planes")
            && !model.is_some_and(SceneModel::has_spatial_sections)
        {
            return SceneSectionSnapshot::default();
        }
        let Some(camera) = Self::reflection_face(position, 0, layers) else {
            return SceneSectionSnapshot::default();
        };
        let camera = camera.with_view_section(node, model);
        if camera.sections.is_empty() {
            return SceneSectionSnapshot::default();
        }
        SceneSectionSnapshot {
            planes: camera.sections,
            cap: camera.section_cap_color,
        }
    }

    #[doc(hidden)]
    pub fn with_section_snapshot(mut self, sections: SceneSectionSnapshot) -> Self {
        self.sections = sections.planes;
        self.section_cap_color = sections.cap;
        self
    }

    #[doc(hidden)]
    pub fn for_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        Self::authored_for_view(node, viewport).map(|camera| camera.with_preview_fit(node))
    }

    pub(super) fn authored_for_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        Self::resolve_view(node, viewport).map(|(camera, _)| camera)
    }

    pub(super) fn with_preview_fit(self, node: &Node) -> Self {
        match node.properties.get(PREVIEW_CAMERA_FIT) {
            Some(Value::Bounds3D(bounds)) => {
                let Some(fitted) = self.fit_named_lens(*bounds, 1.18) else {
                    return self;
                };
                let orbit = match node.properties.get(PREVIEW_CAMERA_ORBIT) {
                    Some(Value::Vector3D(orbit)) => *orbit,
                    _ => Vector3D::default(),
                };
                let pan = match node.properties.get(PREVIEW_CAMERA_PAN) {
                    Some(Value::Point2D(pan)) => *pan,
                    _ => Point2D::default(),
                };
                fitted
                    .navigate_preview(bounds.center(), PreviewCameraNavigation { orbit, pan })
                    .unwrap_or(fitted)
            }
            _ => self,
        }
    }

    fn navigate_preview(
        mut self,
        center: Point3D,
        navigation: PreviewCameraNavigation,
    ) -> Option<Self> {
        if navigation == PreviewCameraNavigation::default() {
            return Some(self);
        }
        let orbit = navigation.orbit;
        let scale = orbit.z.exp();
        let pivot = Vector3::new(center.x, center.y, center.z);
        let yaw = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), orbit.x);
        let pitch =
            UnitQuaternion::from_axis_angle(&Unit::new_normalize(self.right.cast()), orbit.y);
        let rotation = yaw * pitch;
        let eye = pivot + rotation * (self.eye.cast() - pivot) * scale;
        self.right = (rotation * self.right.cast()).cast();
        self.up = (rotation * self.up.cast()).cast();
        self.forward = (rotation * self.forward.cast()).cast();
        self = self.place_scaled_lens(eye, scale)?;
        if navigation.pan != Point2D::default() {
            let [right, down] = self.panel_pixel_axes(Vector3::from(center.narrow()?))?;
            self.eye -= right * navigation.pan.x.0 as f32 + down * navigation.pan.y.0 as f32;
        }
        self.eye
            .iter()
            .all(|value| value.is_finite())
            .then_some(self)
    }

    fn resolve_view(node: &Node, viewport: [f64; 2]) -> Option<(Self, Option<SelectedCamera<'_>>)> {
        let camera_id = node.text("camera").unwrap_or_default();
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        let (camera, selection) = if !camera_id.is_empty() || node.boolean("auto-camera", false) {
            let model = model?;
            let selected = if camera_id.is_empty() {
                model.automatic_camera()
            } else {
                model.named_camera(camera_id)
            }?;
            let camera = Self::from_node(&selected.entry.pose, viewport)?;
            let camera = match node.properties.get("camera-fit") {
                Some(Value::Bounds3D(bounds)) if bounds.valid() => camera
                    .fit_named_lens(*bounds, node.number("camera-fit-margin").unwrap_or(1.12))
                    .unwrap_or(camera),
                _ => camera,
            };
            (camera, Some(selected))
        } else {
            (Self::orbit_view(node, viewport)?, None)
        };
        Some((
            camera
                .with_layer_mask(node.int("layer-mask"))
                .with_view_section(node, model),
            selection,
        ))
    }

    fn orbit_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        let yaw = node.number("camera-yaw").unwrap_or(25.0);
        let pitch = node.number("camera-pitch").unwrap_or(24.0);
        let distance = node.number("camera-distance").unwrap_or(10.0);
        let margin = node.number("camera-fit-margin").unwrap_or(1.12);
        let fitted = match node.properties.get("camera-fit") {
            Some(Value::Bounds3D(bounds)) if bounds.valid() => Some(*bounds),
            _ => None,
        };
        if let Some(height) = node.number("camera-orthographic-height") {
            let zoom = node.number("camera-orthographic-zoom").unwrap_or(1.0);
            if ![height, zoom]
                .into_iter()
                .all(|value| value.is_finite() && value > 0.0)
            {
                return None;
            }
            let mut camera = Self::new(yaw, pitch, distance, viewport)?;
            let pitch = pitch.clamp(-90.0, 90.0);
            let radial = if pitch.abs() == 90.0 {
                Vector3::y() * pitch.signum() as f32
            } else {
                Vector3::from(direction(yaw, pitch))
            };
            camera.forward = -radial;
            camera.right = Vector3::y().cross(&Vector3::from(direction(yaw, 0.0)));
            camera.up = camera.right.cross(&camera.forward);
            camera.eye = radial * distance.clamp(2.0, 60.0) as f32;
            return camera.with_orthographic_frame(fitted, height, zoom, margin, viewport);
        }
        fitted
            .and_then(|bounds| Self::fitted(bounds, yaw, pitch, margin, viewport))
            .or_else(|| Self::new(yaw, pitch, distance, viewport))
    }

    /// Frame a box with the active lens using a similarity of its view volume.
    fn fit_named_lens(self, bounds: crate::Bounds3D, margin: f64) -> Option<Self> {
        if !bounds.valid() || !margin.is_finite() {
            return None;
        }
        let basis = Matrix3::from_columns(&[self.right, self.up, self.forward]).cast::<f64>();
        let local = Self {
            eye: Vector3::zeros(),
            right: Vector3::x(),
            up: Vector3::y(),
            forward: Vector3::z(),
            ..self
        };
        let [x, y, z, w] = local
            .clip_rows()
            .map(|row| Vector4::from(row.map(f64::from)));
        let inverse =
            Matrix4::from_rows(&[x.transpose(), y.transpose(), z.transpose(), w.transpose()])
                .try_inverse()?;
        // Interior points give a finite center ray even when the far clip is infinite.
        let sample = |depth| {
            let p = inverse * Vector4::new(0.0, 0.0, depth, 1.0);
            (p.w > 0.0).then(|| p.xyz() / p.w)
        };
        let (front, back) = (sample(0.05)?, sample(0.95)?);
        let middle =
            if !self.is_orthographic() && front.z > 0.0 && back.z > 0.0 && front.z != back.z {
                let depth = front.z.sqrt() * back.z.sqrt();
                let t = ((depth - front.z) / (back.z - front.z)).clamp(0.0, 1.0);
                front.lerp(&back, t)
            } else {
                (front + back) * 0.5
            };
        let center = bounds.center();
        let center = Vector3::new(center.x, center.y, center.z);
        let size = bounds.size();
        let half = Vector3::new(size.x, size.y, size.z) * (0.5 * margin.clamp(1.0, 10.0));
        let padding = center.amax().max(half.amax()).max(1e-6) * f64::from(16.0 * f32::EPSILON);
        let half = half.add_scalar(padding);
        // Each half-space contributes a minimum scale for all eight box corners.
        // The support distance is measured around the center ray sample.
        let mut scale = 0.0_f64;
        for plane in [w + x, w - x, w + y, w - y, z, w - z] {
            let distance = plane.xyz().dot(&middle) + plane.w;
            if !distance.is_finite() || distance <= 0.0 {
                return None;
            }
            let extent = (basis * plane.xyz()).abs().dot(&half);
            scale = scale.max(extent / distance);
        }
        self.place_scaled_lens(center - basis * middle * scale, scale)
    }

    fn place_scaled_lens(mut self, eye: Vector3<f64>, scale: f64) -> Option<Self> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let eye = eye.cast::<f32>();
        let scale_depth = |depth| (f64::from(depth) * scale) as f32;
        let [min, max] = self.depth_range.map(scale_depth);
        let near = scale_depth(self.settings.near);
        let far = scale_depth(self.settings.far);
        if !eye.iter().copied().all(f32::is_finite)
            || !min.is_finite()
            || !(0.0 < min && min < max)
            || (self.depth_range[1].is_finite() && !max.is_finite())
            || !(0.0 < near && near < far)
            || (self.settings.far.is_finite() && !far.is_finite())
        {
            return None;
        }
        self.eye = eye;
        self.depth_range = [min, max];
        self.settings.near = near;
        self.settings.far = far;
        let rescale = |value| (f64::from(value) / scale) as f32;
        if let Projection::Custom {
            rows,
            reverse_row,
            viewer,
            ..
        } = &mut self.settings.projection
        {
            for row in rows.iter_mut().chain(std::iter::once(reverse_row)) {
                for coefficient in &mut row[..3] {
                    *coefficient = rescale(*coefficient);
                }
                if !row.iter().all(|value| value.is_finite()) {
                    return None;
                }
            }
            if viewer[3] != 0.0 {
                for coordinate in &mut viewer[..3] {
                    *coordinate = (f64::from(*coordinate) * scale) as f32;
                }
                if !viewer.iter().all(|value| value.is_finite()) {
                    return None;
                }
            }
            self.lens[0] = rescale(self.lens[0]);
            self.lens[1] = rescale(self.lens[1]);
        } else if self.is_orthographic() {
            self.lens[0] = rescale(self.lens[0]);
            self.lens[1] = rescale(self.lens[1]);
        }
        if !self.lens[..2].iter().all(|v| v.is_finite() && *v > 0.0) {
            return None;
        }
        Some(self)
    }

    fn with_orthographic_frame(
        mut self,
        bounds: Option<crate::Bounds3D>,
        mut height: f64,
        zoom: f64,
        margin: f64,
        viewport: [f64; 2],
    ) -> Option<Self> {
        if let Some(bounds) = bounds {
            let center = bounds.center();
            let center = Vector3::new(center.x, center.y, center.z);
            let size = bounds.size();
            let size = Vector3::new(size.x, size.y, size.z);
            let extent = |axis: Vector3<f32>| axis.cast::<f64>().abs().dot(&size);
            let width = extent(self.right) * viewport[1] / viewport[0];
            let margin = if margin.is_finite() {
                margin.clamp(1.0, 10.0)
            } else {
                1.12
            };
            height = height.max(extent(self.up).max(width)) * margin;

            let depth = extent(self.forward);
            let padding = (depth * 0.05)
                .max(center.amax() * f64::from(32.0 * f32::EPSILON))
                .max(1.0e-4);
            let eye = center - self.forward.cast::<f64>() * (depth * 0.5 + padding);
            self.eye = eye.cast::<f32>();
            self.settings.near = (padding * 0.5) as f32;
            self.settings.far = (depth + padding * 2.0) as f32;
        }
        let focal = (2.0 * zoom / height) as f32;
        if !self.eye.iter().copied().all(f32::is_finite)
            || !self.settings.far.is_finite()
            || !(0.0 < self.settings.near && self.settings.near < self.settings.far)
            || !focal.is_finite()
            || focal <= 0.0
        {
            return None;
        }
        self.settings.projection = Projection::Orthographic(focal);
        (self.lens, self.content) = camera_frame(self.settings, viewport)?;
        self.depth_range = [self.settings.near, self.settings.far];
        Some(self)
    }

    /// A cube face follows the GPU's cubemap orientation. It reverses raster winding.
    #[doc(hidden)]
    pub fn reflection_face(origin: [f32; 3], face: usize, layers: u64) -> Option<Self> {
        let axes = [
            [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
            [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        ];
        let [forward, right, up] = axes.get(face)?.map(Vector3::from);
        Some(Self {
            eye: Vector3::from(origin),
            forward,
            right,
            up,
            lens: [1.0, 1.0, 0.0, 0.0],
            content: [0.0, 0.0, 1.0, 1.0],
            // Keep original meshes across cube faces while selecting branches by probe distance.
            lod_bias: 0.0,
            subtree_lod_bias: 1.0,
            layers,
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: super::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
            depth_range: [0.05, FAR],
            settings: SceneCameraSettings {
                projection: Projection::Perspective(1.0),
                aspect: None,
                near: 0.05,
                far: FAR,
                depth_tilt: [0.0; 2],
                reverse_depth: false,
                frustum_culling: None,
            },
        })
    }

    /// The orbit camera also used when a view has an empty `camera` binding.
    pub fn new(yaw: f64, pitch: f64, distance: f64, viewport: [f64; 2]) -> Option<Self> {
        if ![yaw, pitch, distance].into_iter().all(f64::is_finite) {
            return None;
        }
        let radial = Vector3::from(direction(yaw, pitch.clamp(-80.0, 80.0)));
        let forward = -radial;
        let right = forward.cross(&Vector3::y()).normalize();
        let up = right.cross(&forward);
        let settings = SceneCameraSettings {
            projection: Projection::Perspective(ORBIT_FOCAL),
            aspect: None,
            near: NEAR,
            far: FAR,
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        };
        Some(Self {
            eye: radial * distance.clamp(2.0, 60.0) as f32,
            forward,
            right,
            up,
            lens: camera_frame(settings, viewport)?.0,
            content: [0.0, 0.0, viewport[0], viewport[1]],
            lod_bias: 1.0,
            subtree_lod_bias: 1.0,
            layers: crate::scene3d::MAIN_LAYER,
            settings,
            depth_range: [NEAR, FAR],
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: super::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
        })
    }

    /// Frame an axis-aligned box using the view's 45-degree orbit lens.
    pub fn fitted(
        bounds: crate::Bounds3D,
        yaw: f64,
        pitch: f64,
        margin: f64,
        viewport: [f64; 2],
    ) -> Option<Self> {
        if !bounds.valid() || !margin.is_finite() {
            return None;
        }
        let mut camera = Self::new(yaw, pitch, 10.0, viewport)?;
        let margin = margin.clamp(1.0, 10.0);
        let center = bounds.center();
        let target = Vector3::new(center.x, center.y, center.z);
        let size = bounds.size();
        let half = Vector3::new(size.x, size.y, size.z) * 0.5;
        let forward = camera.forward.cast::<f64>();
        let right = camera.right.cast::<f64>();
        let up = camera.up.cast::<f64>();
        let [focal_x, focal_y, _, _] = camera.lens;
        let mut required: f64 = 0.0;
        let mut depth_extent: f64 = 0.0;
        for corner in 0..8 {
            let offset = Vector3::from(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    -half[axis]
                } else {
                    half[axis]
                }
            }));
            let depth = forward.dot(&offset);
            let horizontal = right.dot(&offset).abs() * f64::from(focal_x);
            let vertical = up.dot(&offset).abs() * f64::from(focal_y);
            required = required.max(margin * horizontal.max(vertical) - depth);
            depth_extent = depth_extent.max(depth.abs());
        }
        let world_scale = target.amax().max(half.amax());
        let gap = (half.amax() * 0.02)
            .max(world_scale * f64::from(32.0 * f32::EPSILON))
            .max(1.0e-6);
        let distance = required.max(depth_extent) + gap;
        let near = ((distance - depth_extent) * 0.6) as f32;
        let far = ((distance + depth_extent) * 1.15) as f32;
        let eye = (target - forward * distance).cast::<f32>();
        if !eye.iter().copied().all(f32::is_finite)
            || !far.is_finite()
            || !(0.0 < near && near < far)
        {
            return None;
        }
        camera.eye = eye;
        camera.settings.near = near;
        camera.settings.far = far;
        camera.depth_range = [near, far];
        Some(camera)
    }

    pub(crate) fn from_node(node: &CameraNode, viewport: [f64; 2]) -> Option<Self> {
        let (lens, content) = camera_frame(node.settings, viewport)?;
        let depth_range = depth_range(node.settings, lens)?;
        Some(Self {
            eye: node.eye,
            right: node.rotation * Vector3::x(),
            up: node.rotation * Vector3::y(),
            forward: node.rotation * -Vector3::z(),
            lens,
            content,
            lod_bias: node.lod_bias,
            subtree_lod_bias: node.lod_bias,
            layers: node.layers,
            settings: node.settings,
            depth_range,
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: super::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
        })
    }

    /// Select the camera's matching objects using a viewport-specific mask.
    pub fn with_layer_mask(mut self, layers: Option<i64>) -> Self {
        if let Some(layers) = layers {
            self.layers = layers as u64;
        }
        self
    }

    pub const fn layer_mask(&self) -> u64 {
        self.layers
    }

    /// Reflect the current frustum across a posed XY plane and retain the
    /// viewer's side of that plane as the reflection's visible half-space.
    pub(crate) fn reflected(
        mut self,
        (origin, normal, bias): (Vector3<f32>, Vector3<f32>, f32),
    ) -> Option<Self> {
        let distance = normal.dot(&(self.eye - origin));
        if !distance.is_finite() || distance.abs() <= 1e-6 {
            return None;
        }
        let reflect = |direction: Vector3<f32>| direction - 2.0 * normal.dot(&direction) * normal;
        self.eye -= 2.0 * distance * normal;
        self.right = reflect(self.right);
        self.up = reflect(self.up);
        self.forward = reflect(self.forward);
        self.reflected_view = !self.reflected_view;
        let facing = if distance > 0.0 { normal } else { -normal };
        self.sections = self.sections.with_projection_clip([
            facing.x,
            facing.y,
            facing.z,
            -facing.dot(&origin) - bias,
        ]);
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_section(mut self, equation: [f32; 4]) -> Self {
        self.sections = super::SectionPlanes::default();
        self.sections.push(equation);
        self
    }

    pub(super) fn with_view_section(mut self, node: &Node, model: Option<&SceneModel>) -> Self {
        self.sections = super::SectionPlanes::default();
        if let Some(Value::Vector3D(normal)) = node.properties.get("section-normal") {
            let point = match node.properties.get("section-point") {
                Some(Value::Point3D(point)) => *point,
                _ => Point3D::default(),
            };
            self.sections.push(super::section::equation(point, *normal));
        }
        if let Some(Value::SceneSectionPlanes(planes)) = node.properties.get("section-planes") {
            for (index, &row) in planes.active().iter().enumerate() {
                self.sections
                    .push_with_source(row, planes.cap_color(index), planes.source(index));
            }
        }
        if let Some(model) = model.filter(|model| model.has_spatial_sections())
            && self.sections.active().len() < super::MAX_SECTION_PLANES
        {
            let selection = model.has_subtree_lods().then(|| model.base_geometry(&self));
            self.sections
                .extend_spatial(model, self.layers, selection.as_deref());
        }
        self.section_cap_color = node
            .color("section-cap-color")
            .filter(|color| color.0 as u8 != 0)
            .map(|color| crate::Color(color.0 | 0xff));
        self
    }

    pub(super) fn section_cap_color(&self) -> Option<crate::Color> {
        self.section_cap_color
    }

    #[doc(hidden)]
    pub fn sections(&self) -> &super::SectionPlanes {
        &self.sections
    }

    pub(crate) fn section_interval(&self, ray: Ray3D, interval: [f32; 2]) -> Option<[f32; 2]> {
        self.sections.ray_interval(ray, interval, 0)
    }

    /// Compare the world-space frustum independently of the viewport's logical size.
    #[doc(hidden)]
    pub fn same_frustum(&self, other: &Self) -> bool {
        self.eye == other.eye
            && self.right == other.right
            && self.up == other.up
            && self.forward == other.forward
            && self.lens == other.lens
            && self.settings.with_frustum_culling(None) == other.settings.with_frustum_culling(None)
            && self.clip_offset == other.clip_offset
            && self.clip_viewport == other.clip_viewport
            && self.reflected_view == other.reflected_view
            && self.sections.same_clip(&other.sections)
    }

    /// Whether to reject off-frustum draw submissions for this camera and viewport.
    #[doc(hidden)]
    pub fn frustum_culling(&self, viewport: &Node) -> bool {
        self.settings
            .frustum_culling
            .unwrap_or_else(|| viewport.boolean("frustum-culling", true))
    }

    /// Offset a raster sample in NDC, leaving the camera pose and depth range intact.
    #[doc(hidden)]
    pub fn with_clip_offset(mut self, offset: [f32; 2]) -> Self {
        self.clip_offset = offset;
        self
    }

    /// Map the projection into a normalized framebuffer rectangle without changing depth.
    #[doc(hidden)]
    pub fn with_clip_viewport(mut self, bounds: [f32; 4]) -> Self {
        self.clip_viewport = Some(bounds);
        self
    }

    /// Rows of the homogeneous world-to-clip transform (wgpu depth 0..1).
    pub fn clip_rows(&self) -> [[f32; 4]; 4] {
        if let Some(rows) = self.custom_view_clip_rows() {
            return rows.map(|[x, y, depth, offset]| {
                self.row(self.right * x + self.up * y + self.forward * depth, offset)
            });
        }
        self.standard_view_clip_rows().map(|[x, y, depth, offset]| {
            self.row(self.forward * depth + self.right * x + self.up * y, offset)
        })
    }

    /// Matrices for fullscreen effects. View space uses -Z as the forward axis.
    #[doc(hidden)]
    pub fn effect_matrix_rows(&self) -> Option<[[[f32; 4]; 4]; 3]> {
        let view = [
            self.row(self.right, 0.0),
            self.row(self.up, 0.0),
            self.row(-self.forward, 0.0),
            [0.0, 0.0, 0.0, 1.0],
        ];
        let projection = self
            .custom_view_clip_rows()
            .unwrap_or_else(|| self.standard_view_clip_rows())
            .map(|[x, y, depth, offset]| [x, y, -depth, offset]);
        Some([view, projection, inverse_rows(projection)?])
    }

    fn standard_view_clip_rows(&self) -> [[f32; 4]; 4] {
        let [near, far] = [self.settings.near, self.settings.far];
        let orthographic = self.is_orthographic();
        let (depth_scale, w) = if orthographic {
            ((far - near).recip(), [0.0, 0.0, 0.0, 1.0])
        } else if far.is_infinite() {
            (1.0, [0.0, 0.0, 1.0, 0.0])
        } else {
            (far / (far - near), [0.0, 0.0, 1.0, 0.0])
        };
        let [sx, sy, dx, dy] = self.clip_lens();
        // Form the reversed coefficients directly. Subtracting the *evaluated*
        // forward depth from W would discard the distant depth distinctions.
        let reversed = self.reverse_depth();
        let (forward_scale, depth_offset) = if reversed {
            let (near, far) = (f64::from(near), f64::from(far));
            if orthographic {
                (-depth_scale, (far / (far - near)) as f32)
            } else if far.is_infinite() {
                (0.0, near as f32)
            } else {
                (
                    (-near / (far - near)) as f32,
                    (near * far / (far - near)) as f32,
                )
            }
        } else {
            (depth_scale, -near * depth_scale)
        };
        let lateral_scale = if reversed { -depth_scale } else { depth_scale };
        let [x, y] = self.settings.depth_tilt;
        let depth = [
            x * lateral_scale,
            y * lateral_scale,
            forward_scale,
            depth_offset,
        ];
        if orthographic {
            [[sx, 0.0, 0.0, dx], [0.0, sy, 0.0, dy], depth, w]
        } else {
            [[sx, 0.0, dx, 0.0], [0.0, sy, dy, 0.0], depth, w]
        }
    }

    /// Clip-to-world transform for a reversed Z input, even when rasterizing
    /// with forward depth. Convert the clip equations before inversion. The
    /// shader can then use 1 - z without cancelling two large terms of the
    /// inverse matrix at distant surfaces. X/Y lens jitter is preserved.
    #[doc(hidden)]
    pub fn inverse_reversed_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        let mut rows = self.clip_rows();
        if !self.reverse_depth() {
            rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
        }
        inverse_rows(rows)
    }

    /// Rows of the clip-to-world transform for reconstruction from depth.
    #[doc(hidden)]
    pub fn inverse_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        if self.has_custom_projection() {
            return inverse_rows(self.clip_rows());
        }
        let inverse = Matrix4::from_row_slice(self.clip_rows().as_flattened()).try_inverse()?;
        inverse
            .iter()
            .all(|value| value.is_finite())
            .then(|| std::array::from_fn(|row| std::array::from_fn(|col| inverse[(row, col)])))
    }

    #[doc(hidden)]
    pub const fn has_custom_projection(&self) -> bool {
        matches!(self.settings.projection, Projection::Custom { .. })
    }

    #[doc(hidden)]
    pub const fn reverse_depth(&self) -> bool {
        self.settings.reverse_depth
    }

    #[doc(hidden)]
    pub const fn depth_clear(&self) -> f32 {
        if self.reverse_depth() { 0.0 } else { 1.0 }
    }

    #[doc(hidden)]
    pub const fn reverses_winding(&self) -> bool {
        self.reflected_view
            ^ matches!(
                self.settings.projection,
                Projection::Custom {
                    reverses_winding: true,
                    ..
                }
            )
    }

    /// Camera-space rows, in right/up/positive-depth coordinates.
    #[doc(hidden)]
    pub fn custom_view_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        let Projection::Custom {
            mut rows,
            reverse_row,
            ..
        } = self.settings.projection
        else {
            return None;
        };
        if self.reverse_depth() {
            rows[2] = reverse_row;
        }
        let [width, height, x, y] =
            self.clip_viewport
                .map_or([1.0, 1.0, 0.0, 0.0], |[left, top, right, bottom]| {
                    [
                        right - left,
                        bottom - top,
                        left + right - 1.0,
                        1.0 - top - bottom,
                    ]
                });
        let [dx, dy] = self.clip_offset;
        rows[0] = std::array::from_fn(|i| width * rows[0][i] + (x + dx * width) * rows[3][i]);
        rows[1] = std::array::from_fn(|i| height * rows[1][i] + (y + dy * height) * rows[3][i]);
        Some(rows)
    }

    #[doc(hidden)]
    pub fn custom_inverse_view_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        inverse_rows(self.custom_view_clip_rows()?)
    }

    /// Projection center in camera space, or a forward direction when w is zero.
    #[doc(hidden)]
    pub const fn custom_viewer(&self) -> Option<[f32; 4]> {
        match self.settings.projection {
            Projection::Custom { viewer, .. } => Some(viewer),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn custom_world_viewer(&self) -> Option<[f32; 4]> {
        let [x, y, z, kind] = self.custom_viewer()?;
        let mut viewer = self.world_vector(Vector3::new(x, y, z));
        if kind != 0.0 {
            viewer += self.eye;
        }
        Some([viewer.x, viewer.y, viewer.z, kind])
    }

    #[doc(hidden)]
    pub fn lateral_axes(&self) -> [[f32; 3]; 2] {
        [self.right.into(), self.up.into()]
    }

    fn world_vector(&self, point: Vector3<f32>) -> Vector3<f32> {
        self.right * point.x + self.up * point.y + self.forward * point.z
    }

    fn custom_view_point(&self, ndc: [f32; 2], depth: f32) -> Option<Vector3<f32>> {
        let rows = self.custom_view_clip_rows()?.map(|row| row.map(f64::from));
        // At a fixed positive depth, x/w and y/w give two linear equations
        // for the lateral position. No inverse is needed on the picking path.
        let [px, py] = ndc.map(f64::from);
        let z = f64::from(depth);
        let [a, b, c, d] = std::array::from_fn(|i| rows[0][i] - px * rows[3][i]);
        let [e, f, g, h] = std::array::from_fn(|i| rows[1][i] - py * rows[3][i]);
        let det = a * f - b * e;
        let (r, s) = (-(c * z + d), -(g * z + h));
        let x = ((r * f - b * s) / det) as f32;
        let y = ((a * s - r * e) / det) as f32;
        (x.is_finite() && y.is_finite()).then(|| Vector3::new(x, y, depth))
    }

    /// The lateral clip scales and NDC offsets before the depth divide.
    #[doc(hidden)]
    pub fn clip_lens(&self) -> [f32; 4] {
        let [sx, sy, dx, dy] = self.lens;
        let (dx, dy) = (dx + self.clip_offset[0], dy + self.clip_offset[1]);
        if let Some([left, top, right, bottom]) = self.clip_viewport {
            let width = right - left;
            let height = bottom - top;
            [
                sx * width,
                sy * height,
                dx * width + left + right - 1.0,
                dy * height + 1.0 - top - bottom,
            ]
        } else {
            [sx, sy, dx, dy]
        }
    }

    fn row(&self, axis: Vector3<f32>, offset: f32) -> [f32; 4] {
        [axis.x, axis.y, axis.z, offset - axis.dot(&self.eye)]
    }

    pub fn clip_position(&self, [x, y, z]: [f32; 3]) -> [f32; 4] {
        self.clip_rows()
            .map(|[a, b, c, offset]| a * x + b * y + c * z + offset)
    }

    pub fn view_depth(&self, point: [f32; 3]) -> f32 {
        self.forward.dot(&(Vector3::from(point) - self.eye))
    }

    pub fn depth_row(&self) -> [f32; 4] {
        self.row(self.forward, 0.0)
    }

    /// The centred active picture in viewport coordinates, without letterbox bars.
    pub fn content_rect(&self) -> [f64; 4] {
        self.content
    }

    pub(super) fn panel_viewport_rect(&self) -> [f64; 4] {
        let [x, y, width, height] = self.content;
        self.clip_viewport.map_or(self.content, |clip| {
            let [left, top, right, bottom] = clip.map(f64::from);
            [
                x + width * left,
                y + height * top,
                width * (right - left),
                height * (bottom - top),
            ]
        })
    }

    pub const fn depth_limits(&self) -> [f32; 2] {
        self.depth_range
    }

    #[doc(hidden)]
    pub fn has_oblique_depth(&self) -> bool {
        self.settings.depth_tilt != [0.0; 2]
    }

    /// Reference depths on the optical axis and camera-local depth slopes.
    #[doc(hidden)]
    pub const fn depth_projection(&self) -> [f32; 4] {
        let [x, y] = self.settings.depth_tilt;
        [self.settings.near, self.settings.far, x, y]
    }

    pub const fn is_orthographic(&self) -> bool {
        self.settings.projection.is_orthographic()
    }

    #[doc(hidden)]
    pub fn frustum_slice(&self, near: f32, far: f32) -> ([[f32; 3]; 8], [f32; 3], f32) {
        let [sx, sy, dx, dy] = self.lens;
        if matches!(
            self.settings.projection,
            Projection::FixedLens { .. }
                | Projection::OrthographicWindow { .. }
                | Projection::Custom { .. }
        ) {
            let corners: [Vector3<f32>; 8] = std::array::from_fn(|index| {
                let depth = if index & 4 == 0 { near } else { far };
                let x = if index & 1 == 0 { -1.0 } else { 1.0 };
                let y = if index & 2 == 0 { -1.0 } else { 1.0 };
                if self.has_custom_projection() {
                    return self
                        .custom_view_point([x, y], depth)
                        .unwrap_or_else(|| Vector3::new(0.0, 0.0, depth));
                }
                let scale = if self.is_orthographic() { 1.0 } else { depth };
                Vector3::new((x - dx) / sx * scale, (y - dy) / sy * scale, depth)
            });
            let (min, max) = corners
                .iter()
                .fold((corners[0], corners[0]), |(min, max), p| {
                    (min.inf(p), max.sup(p))
                });
            let center = min.zip_map(&max, f32::midpoint);
            let radius = corners
                .iter()
                .map(|p| (p - center).norm())
                .fold(0.0, f32::max);
            let world = |p: Vector3<f32>| {
                (self.eye + self.right * p.x + self.up * p.y + self.forward * p.z).into()
            };
            return (corners.map(world), world(center), radius);
        }
        let middle = (near + far) * 0.5;
        let center = self.eye + self.forward * middle;
        let extent = |depth| {
            let size = if self.is_orthographic() { 1.0 } else { depth };
            [size / sx, size / sy]
        };
        let corners = std::array::from_fn(|index| {
            let depth = if index & 4 == 0 { near } else { far };
            let [width, height] = extent(depth);
            let x = if index & 1 == 0 { -width } else { width };
            let y = if index & 2 == 0 { -height } else { height };
            (self.eye + self.forward * depth + self.right * x + self.up * y).into()
        });
        // The far corners are farthest from the slice center. Compute
        // the radius without using camera orientation or position.
        let [width, height] = extent(far);
        let radius = Vector3::new(width, height, far - middle).norm();
        (corners, center.into(), radius)
    }

    pub(crate) fn toward_viewer(&self, position: Vector3<f32>) -> Vector3<f32> {
        if let Some([x, y, z, kind]) = self.custom_world_viewer() {
            let viewer = Vector3::new(x, y, z);
            return if kind == 0.0 {
                -viewer
            } else {
                (viewer - position) * kind
            };
        }
        if self.is_orthographic() {
            -self.forward
        } else {
            self.eye - position
        }
    }

    pub fn eye_position(&self) -> [f32; 3] {
        self.eye.into()
    }

    /// World axes used for screen-aligned particle quads on this draw's camera.
    #[doc(hidden)]
    pub fn particle_billboard_axes(&self) -> [[f32; 3]; 2] {
        [self.right.into(), self.up.into()]
    }

    pub(super) fn panel_billboard_axes(
        &self,
        anchor: Vector3<f32>,
        upright: bool,
    ) -> [Vector3<f32>; 2] {
        // A cube has a reflected camera basis. A panel faces the probe as a
        // whole so neighbouring faces use the same world-space orientation.
        let cube = self.right.cross(&self.up).dot(&self.forward) > 0.0;
        if !upright && !cube {
            return [self.right, self.up];
        }
        let toward = if self.is_orthographic() {
            -self.forward
        } else {
            self.eye - anchor
        };
        let world_up = Vector3::y();
        let right = world_up
            .cross(&toward)
            .try_normalize(1.0e-6)
            .or_else(|| {
                (!cube)
                    .then(|| Vector3::new(self.right.x, 0.0, self.right.z).try_normalize(1.0e-6))
                    .flatten()
            })
            .unwrap_or_else(Vector3::x);
        let up = if upright {
            world_up
        } else {
            toward
                .cross(&right)
                .try_normalize(1.0e-6)
                .unwrap_or(world_up)
        };
        [right, up]
    }

    /// World deltas for one logical pixel right and down at a panel anchor.
    pub(super) fn panel_pixel_axes(&self, anchor: Vector3<f32>) -> Option<[Vector3<f32>; 2]> {
        if !self.reflected_view && self.right.cross(&self.up).dot(&self.forward) > 0.0 {
            // The six faces of an environment probe use a common world plane.
            return None;
        }
        let [_, _, width, height] = self.content;
        let [right, down] = if self.has_custom_projection() {
            let [x, y, _, w] = self.clip_rows();
            let clip_w = f64::from(self.clip_position(anchor.into())[3]);
            if !clip_w.is_finite() || clip_w <= 0.0 {
                return None;
            }
            let gradient = |[x, y, z, _]: [f32; 4]| Vector3::new(x, y, z).cast::<f64>();
            let (x, y, w) = (gradient(x), gradient(y), gradient(w));
            let normal = w
                .try_normalize(0.0)
                .or_else(|| x.cross(&y).try_normalize(0.0))?;
            // Keep clip W constant so even a skewed projective lens maps
            // the whole panel to a pixel-aligned rectangle, not just its center.
            let inverse = Matrix3::from_rows(&[x.transpose(), y.transpose(), normal.transpose()])
                .try_inverse()?;
            [
                (inverse.column(0) * (2.0 * clip_w / width)).cast::<f32>(),
                (inverse.column(1) * (-2.0 * clip_w / height)).cast::<f32>(),
            ]
        } else {
            let depth = self.forward.dot(&(anchor - self.eye));
            if !depth.is_finite() || depth <= 0.0 {
                return None;
            }
            let [sx, sy, ..] = self.clip_lens();
            let w = if self.is_orthographic() {
                1.0
            } else {
                f64::from(depth)
            };
            [
                self.right * (2.0 * w / (width * f64::from(sx))) as f32,
                self.up * (-2.0 * w / (height * f64::from(sy))) as f32,
            ]
        };
        [right, down]
            .iter()
            .all(|axis| axis.iter().all(|value| value.is_finite()) && axis.norm_squared() > 0.0)
            .then_some([right, down])
    }

    /// Logical pixel scale and near plane for the rigid, standard lens GPU classifier.
    #[doc(hidden)]
    pub fn instance_lod_projection(&self) -> Option<[f32; 3]> {
        if self.lod_bias <= 0.0 {
            return None;
        }
        let params = match self.lod_projection() {
            LodProjection::Orthographic(scale) => [(scale / self.lod_bias) as f32, 0., 0.],
            LodProjection::Perspective {
                vertical_scale,
                near,
                lateral: None,
                ..
            } => [(vertical_scale / self.lod_bias) as f32, near, 1.],
            _ => return None,
        };
        params.iter().all(|v| v.is_finite()).then_some(params)
    }

    pub(crate) fn lod_projection(&self) -> LodProjection {
        let [_, _, width, height] = self.content;
        if self.has_custom_projection() {
            let [x, y, _, w] = self.clip_rows();
            return LodProjection::Matrix {
                rows: [x, y, w],
                viewport: [width, height],
            };
        }
        let [sx, sy, ..] = self.lens;
        let horizontal_scale = width * f64::from(sx);
        let vertical_scale = height * f64::from(sy);
        if self.is_orthographic() {
            return LodProjection::Orthographic(vertical_scale.max(horizontal_scale));
        }
        LodProjection::Perspective {
            eye: self.eye,
            forward: self.forward,
            near: self.depth_range[0],
            vertical_scale,
            lateral: matches!(self.settings.projection, Projection::FixedLens { .. })
                .then_some([(self.right, horizontal_scale), (self.up, vertical_scale)]),
        }
    }

    /// Project into the camera viewport in logical pixels.
    /// The depth is measured along the forward axis from the camera origin.
    pub fn project(&self, point: Point3D) -> ProjectedPoint3D {
        let Some(point) = point.narrow() else {
            return ProjectedPoint3D::default();
        };
        let retained = self
            .sections
            .contains(Vector3::from(point.map(f64::from)), 0);
        let [x, y, z, w] = self.clip_position(point);
        let depth = self.view_depth(point);
        if depth <= 0.0 || w <= 0.0 || ![x, y, w, depth].into_iter().all(f32::is_finite) {
            return ProjectedPoint3D::default();
        }
        let x = f64::from(x) / f64::from(w);
        let y = f64::from(y) / f64::from(w);
        let point = Point2D::new(
            Length(self.content[0] + (0.5 + x * 0.5) * self.content[2]),
            Length(self.content[1] + (0.5 - y * 0.5) * self.content[3]),
        );
        if ![point.x.0, point.y.0].into_iter().all(f64::is_finite) {
            return ProjectedPoint3D::default();
        }
        let [near, far] = self.depth_limits();
        ProjectedPoint3D {
            point,
            depth: f64::from(depth),
            valid: true,
            inside: retained
                && (-1.0..=1.0).contains(&x)
                && (-1.0..=1.0).contains(&y)
                && if self.has_oblique_depth() || self.has_custom_projection() {
                    (0.0..=w).contains(&z)
                } else {
                    (near..=far).contains(&depth)
                },
        }
    }

    /// Measure one horizontal logical pixel at the specified world depth.
    pub fn world_units_per_pixel(&self, point: Point3D) -> f64 {
        let Some(anchor) = point.narrow() else {
            return 0.0;
        };
        let [_, _, z, w] = self.clip_position(anchor);
        if !w.is_finite() || w <= 0.0 || !(0.0..=w).contains(&z) {
            return 0.0;
        }
        self.panel_pixel_axes(Vector3::from(anchor))
            .map_or(0.0, |[right, _]| right.cast::<f64>().norm())
    }

    /// Unproject a logical-pixel point at a positive forward-axis depth.
    /// Screen points outside the viewport still map into world space.
    pub fn unproject(&self, point: Point2D, depth: f64) -> Option<Point3D> {
        let depth = depth as f32;
        if !(depth > 0.0 && depth.is_finite()) {
            return None;
        }
        if self.has_custom_projection() {
            let local = self.custom_view_point(self.screen_ndc(point), depth)?;
            let world = self.eye + self.world_vector(local);
            return world
                .iter()
                .all(|value| value.is_finite())
                .then(|| Point3D::new(f64::from(world.x), f64::from(world.y), f64::from(world.z)));
        }
        let offset = self.screen_offset(point);
        let lateral = if self.is_orthographic() {
            offset
        } else {
            offset * depth
        };
        let world = self.eye + self.forward * depth + lateral;
        world
            .iter()
            .all(|value| value.is_finite())
            .then(|| Point3D::new(f64::from(world.x), f64::from(world.y), f64::from(world.z)))
    }

    fn screen_ndc(&self, point: Point2D) -> [f32; 2] {
        [
            ((point.x.0 - self.content[0]) / self.content[2] * 2.0 - 1.0) as f32,
            (1.0 - (point.y.0 - self.content[1]) / self.content[3] * 2.0) as f32,
        ]
    }

    fn screen_offset(&self, point: Point2D) -> Vector3<f32> {
        let [x, y] = self.screen_ndc(point);
        let [sx, sy, dx, dy] = self.clip_lens();
        ((x - dx) / sx) * self.right + ((y - dy) / sy) * self.up
    }

    fn pointer_ray(&self, point: Point2D) -> Option<(Ray3D, f32, f32)> {
        let [x, y, width, height] = self.content;
        if !(x..x + width).contains(&point.x.0) || !(y..y + height).contains(&point.y.0) {
            return None;
        }
        let (origin, direction) = if self.has_custom_projection() {
            let ndc = self.screen_ndc(point);
            let first = self.custom_view_point(ndc, 0.0)?;
            let last = self.custom_view_point(ndc, 1.0)?;
            (
                self.eye + self.world_vector(first),
                self.world_vector(last - first),
            )
        } else {
            let offset = self.screen_offset(point);
            if self.is_orthographic() {
                (self.eye + offset, self.forward)
            } else {
                (self.eye, self.forward + offset)
            }
        };
        let ray = Ray3D::new(origin.into(), direction.into())?;
        if self.has_oblique_depth() || self.has_custom_projection() {
            let [_, _, z, w] = self.clip_rows();
            let far = std::array::from_fn(|index| w[index] - z[index]);
            let mut start: f32 = 0.0;
            let mut end = f32::INFINITY;
            for [x, y, z, offset] in [z, far] {
                let normal = Vector3::new(x, y, z);
                let rate = normal.dot(&ray.direction);
                let value = normal.dot(&origin) + offset;
                if rate > 0.0 {
                    start = start.max(-value / rate);
                } else if rate < 0.0 {
                    end = end.min(-value / rate);
                } else if value < 0.0 {
                    return None;
                }
            }
            return (start < end).then_some((ray, start, end));
        }
        let depth_at_origin = self.forward.dot(&(origin - self.eye));
        let depth_per_unit = self.forward.dot(&ray.direction);
        let [near, far] = self.depth_limits();
        Some((
            ray,
            (near - depth_at_origin) / depth_per_unit,
            (far - depth_at_origin) / depth_per_unit,
        ))
    }

    fn view_ray(&self, point: Point2D) -> Option<ViewRay3D> {
        let (ray, near, far) = self.pointer_ray(point)?;
        if !near.is_finite() {
            return None;
        }
        let origin = ray.origin().cast::<f64>();
        let direction = ray.direction.cast::<f64>();
        let near = near.max(0.0) as f64;
        let far = f64::from(far);
        (far > near).then_some(ViewRay3D {
            origin: Point3D::new(origin.x, origin.y, origin.z),
            direction: Vector3D::new(direction.x, direction.y, direction.z),
            near_distance: near,
            far_distance: far,
            valid: true,
        })
    }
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

    fn resolve(node: &Node, viewport: [f64; 2], camera: Option<SceneCamera>) -> Option<Self> {
        let name = node.text("input-capture").unwrap_or_default();
        if name.is_empty() {
            return Some(Self {
                camera: camera?,
                models: viewport_models(node).cloned(),
                renderables: CaptureRenderables::All,
                scissor: SceneScissor::for_view(node),
                capture: None,
            });
        }
        let Value::SceneCaptures(captures) = node.properties.get("scene-captures")? else {
            return None;
        };
        let Value::SceneObjects(model) = node.properties.get("model")? else {
            return None;
        };
        let feed = captures.get(name)?;
        if !(feed.renderables.includes_3d() || feed.renderables.includes_item_2d())
            || feed.pipeline_state.color_write_mask == 0
        {
            return None;
        }
        let [width, height] = viewport;
        let content = camera.map_or([0.0, 0.0, width, height], |camera| camera.content_rect());
        let capture_camera =
            feed.camera_for_view(Some(model), camera, node, name, [content[2], content[3]])?;
        let rect = feed.raster.clip_rect();
        let scissor = SceneScissor::for_capture(node, content, rect);
        let mut camera = capture_camera;
        camera.content = content;
        if let Some(region) = feed.raster.viewport {
            camera = camera.with_clip_viewport(region.bounds());
        }
        Some(Self {
            camera,
            models: Some(feed.models.clone()),
            renderables: feed.renderables,
            scissor: Some(scissor),
            capture: Some(InputCapture {
                camera: capture_camera,
                material: feed.override_material.clone(),
                scale: feed.scale,
            }),
        })
    }

    pub fn contains(&self, point: Point2D) -> bool {
        self.scissor
            .is_none_or(|scissor| scissor.contains([point.x.0, point.y.0]))
    }

    pub fn has_visible_region(&self) -> bool {
        self.scissor.is_none_or(|clip| {
            let [left, top, right, bottom] = clip.relative_to(self.camera.content_rect());
            right > left && bottom > top
        })
    }

    fn selection_rectangle(&self, corners: [Point2D; 2]) -> Option<[Point2D; 2]> {
        let [min, max] = projection_clip_rect(&self.camera, self.scissor)?;
        SceneScissor::from_corners(min, max).intersect_selection(corners)
    }

    #[doc(hidden)]
    pub fn project_polyline(
        &self,
        points: &[Point3D],
        [min, max]: [Point2D; 2],
    ) -> Option<ProjectedPolyline3D> {
        let [lower, upper] = projection_clip_rect(&self.camera, self.scissor)?;
        let min = Point2D::new(
            Length(min.x.0.max(lower.x.0)),
            Length(min.y.0.max(lower.y.0)),
        );
        let max = Point2D::new(
            Length(max.x.0.min(upper.x.0)),
            Length(max.y.0.min(upper.y.0)),
        );
        if min.x.0 >= max.x.0 || min.y.0 >= max.y.0 {
            return None;
        }
        let clip = [min, max];
        let frustum = Frustum::selection(&self.camera, clip)?;
        let project = |point| self.camera.project(point);
        let markers = points
            .iter()
            .copied()
            .map(project)
            .filter_map(|p| {
                (p.inside
                    && (min.x.0..=max.x.0).contains(&p.point.x.0)
                    && (min.y.0..=max.y.0).contains(&p.point.y.0))
                .then_some(p.point)
            })
            .collect();
        let segments = points
            .windows(2)
            .filter_map(|pair| {
                let [a, b] = frustum.clipped_segment([pair[0], pair[1]])?.map(project);
                (a.valid && b.valid).then(|| {
                    [a.point, b.point].map(|point| {
                        Point2D::new(
                            Length(point.x.0.clamp(min.x.0, max.x.0)),
                            Length(point.y.0.clamp(min.y.0, max.y.0)),
                        )
                    })
                })
            })
            .collect();
        Some(ProjectedPolyline3D {
            clip,
            markers,
            segments,
        })
    }

    pub fn lod_camera(&self) -> &SceneCamera {
        self.capture
            .as_ref()
            .map_or(&self.camera, |capture| &capture.camera)
    }

    #[doc(hidden)]
    pub fn panel_camera(&self) -> SceneCamera {
        let mut camera = *self.lod_camera();
        // Resolve the plane in the draw's logical extent. The input ray uses
        // the same projection remapped into the rectangle showing the capture.
        camera.clip_viewport = self.camera.clip_viewport;
        camera
    }

    /// Bounds of the surfaces and mounted panels represented by a preview selection.
    #[doc(hidden)]
    pub fn selection_bounds<'a>(
        &self,
        model: &SceneModel,
        row: u32,
        instance: Option<[i64; 2]>,
        panels: impl IntoIterator<Item = (&'a str, ScenePanelBounds)>,
    ) -> SceneSelectionBounds {
        let Some(branch) = model.subtree_roots_at(row) else {
            return SceneSelectionBounds::default();
        };
        let geometry = self.base_geometry(model);
        let models = self
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let eye = self.lod_camera().eye_position();
        let layers = self.camera.layer_mask();
        let sections = self.camera.sections();
        let mut world: Option<Bounds3D> = None;
        let mut include = |bounds: Bounds3D| {
            if bounds.is_finite() {
                world = Some(world.map_or(bounds, |outer| outer.union(bounds)));
            }
        };
        let projected = project_clipped_bounds(&self.camera, self.scissor, |frustum, visit| {
            let scoped = |rank| {
                sections
                    .has_scoped_planes()
                    .then(|| frustum.with_scoped_planes(sections, rank))
            };
            for (index, object) in geometry.iter().enumerate() {
                if object.layers & layers == 0
                    || !object.visible_at_distance(eye)
                    || models
                        .as_ref()
                        .is_some_and(|mask| !mask.contains(index as u32))
                {
                    continue;
                }
                let selected = match instance {
                    None => branch.contains(object),
                    Some([mesh, index]) => {
                        object.instance_address() == Some([i64::from(row), mesh, index])
                    }
                };
                if selected {
                    let bounds = object.world_bounds();
                    include(bounds);
                    let local = scoped(object.section_rank());
                    local
                        .as_ref()
                        .unwrap_or(frustum)
                        .clipped_box(crate::Bounds3D::from_spatial(Some(bounds)), &mut *visit);
                }
            }
            if instance.is_none() {
                for (name, panel) in panels {
                    let row = model
                        .named_row(name)
                        .and_then(|row| u32::try_from(row).ok());
                    let rank = model.source_rank_for_node(name).unwrap_or(0);
                    if !branch.contains_node(row, rank) {
                        continue;
                    }
                    let corners = panel.corners();
                    if let Some(bounds) = corners
                        .into_iter()
                        .map(Bounds3D::point)
                        .reduce(Bounds3D::union)
                    {
                        include(bounds);
                    }
                    let local = scoped(panel.section_rank);
                    local
                        .as_ref()
                        .unwrap_or(frustum)
                        .clipped_quad(corners, &mut *visit);
                }
            }
        });
        SceneSelectionBounds {
            projected,
            world: crate::Bounds3D::from_spatial(world),
        }
    }

    pub fn geometry(&self, model: &SceneModel) -> Arc<SceneGeometry> {
        self.base_geometry(model)
            .with_section_caps(&self.camera, self.renderables)
    }

    fn base_geometry(&self, model: &SceneModel) -> Arc<SceneGeometry> {
        let geometry = model.base_geometry(self.lod_camera());
        if let Some(capture) = &self.capture
            && let Some(models) = &self.models
        {
            geometry.for_capture(
                model,
                self.camera.layer_mask(),
                self.renderables,
                capture.material.as_ref(),
                models,
            )
        } else {
            geometry
        }
    }

    fn raster_scale(&self, raster: Option<[u32; 2]>) -> [f64; 2] {
        let Some(size) = raster.filter(|size| !size.contains(&0)) else {
            return [1.0; 2];
        };
        let [_, _, width, height] = self.camera.content_rect();
        let mut pixels = size.map(f64::from);
        if let Some(capture) = &self.capture {
            let [_, _, w, h] = capture.camera.content_rect();
            pixels[0] = (pixels[0] * capture.scale * w / width).round().max(1.0);
            pixels[1] = (pixels[1] * capture.scale * h / height).round().max(1.0);
        }
        [pixels[0] / width, pixels[1] / height]
    }

    pub fn viewport_ui_at(
        &self,
        model: &SceneModel,
        point: Point2D,
        panels: impl Iterator<Item = ScenePanelBounds>,
        texture_input: bool,
    ) -> Option<SceneUiHit> {
        if !self.contains(point) {
            return None;
        }
        let geometry = self.geometry(model);
        let selection = self
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        self.camera
            .scene_ray(point)?
            .with_visibility(selection.as_deref())
            .with_renderables(self.renderables)
            .nearest_ui(model, &geometry, panels, texture_input)
    }
}

fn depth_range(settings: SceneCameraSettings, lens: [f32; 4]) -> Option<[f32; 2]> {
    let [tx, ty] = settings.depth_tilt;
    if [tx, ty] == [0.0; 2] {
        return Some([settings.near, settings.far]);
    }
    let [sx, sy, dx, dy] = lens.map(f64::from);
    let bound = |tilt: f32, scale: f64, shift: f64| {
        let a = f64::from(tilt) * (-1.0 - shift) / scale;
        let b = f64::from(tilt) * (1.0 - shift) / scale;
        [a.min(b), a.max(b)]
    };
    let [xmin, xmax] = bound(tx, sx, dx);
    let [ymin, ymax] = bound(ty, sy, dy);
    let min = xmin + ymin;
    let max = xmax + ymax;
    let near = f64::from(settings.near);
    let far = f64::from(settings.far);
    let [start, end] = if settings.projection.is_orthographic() {
        [near - max, far - min]
    } else {
        if min <= -1.0 {
            return None;
        }
        let far_denominator = min + near / far;
        [
            near / (1.0 + max),
            if far_denominator > 0.0 {
                near / far_denominator
            } else {
                f64::INFINITY
            },
        ]
    };
    let (start, end) = (start as f32, end as f32);
    (start > 0.0 && start.is_finite() && end > start).then_some([start, end])
}

fn inverse_rows(rows: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let matrix = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
    let inverse = matrix.try_inverse()?.cast::<f32>();
    inverse
        .iter()
        .all(|value| value.is_finite())
        .then(|| std::array::from_fn(|row| std::array::from_fn(|col| inverse[(row, col)])))
}

fn camera_frame(
    settings: SceneCameraSettings,
    [width, height]: [f64; 2],
) -> Option<([f32; 4], [f64; 4])> {
    if ![width, height]
        .into_iter()
        .all(|size| size.is_finite() && size > 0.0)
    {
        return None;
    }
    let aspect = settings.aspect.unwrap_or(width / height);
    let (frame_width, frame_height) = match settings.aspect {
        Some(_) => (width.min(height * aspect), height.min(width / aspect)),
        None => (width, height),
    };
    let lens = match settings.projection {
        Projection::FixedLens { lens, .. } => lens,
        Projection::Custom { rows, .. } => [
            rows[0][0].hypot(rows[0][1]),
            rows[1][0].hypot(rows[1][1]),
            0.0,
            0.0,
        ],
        Projection::Perspective(sy) | Projection::Orthographic(sy) => {
            let sx = if settings.aspect.is_some() {
                (f64::from(sy) / aspect) as f32
            } else {
                sy * (height / width) as f32
            };
            [sx, sy, 0.0, 0.0]
        }
        Projection::HorizontalPerspective(sx) => [sx, (f64::from(sx) * aspect) as f32, 0.0, 0.0],
        Projection::OrthographicWindow {
            horizontal: [left, right],
            vertical: [sy, dy],
        } => {
            // Match the resolved vertical span when the author leaves an edge open.
            let half_width = (width / height) / f64::from(sy);
            let [sx, dx] = lens_axis(
                left.unwrap_or(-half_width),
                right.unwrap_or(half_width),
                1.0,
                1.0,
            )?;
            [sx, sy, dx, dy]
        }
    };
    (frame_width > 0.0
        && frame_height > 0.0
        && lens[..2]
            .iter()
            .all(|scale| scale.is_finite() && *scale > 0.0))
    .then_some((
        lens,
        [
            (width - frame_width) * 0.5,
            (height - frame_height) * 0.5,
            frame_width,
            frame_height,
        ],
    ))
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

impl SceneViewQuery {
    pub(crate) fn for_view(node: &Node, viewport: [f64; 2]) -> Self {
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model.clone()),
            _ => None,
        };
        let (camera, selection) = SceneCamera::resolve_view(node, viewport)
            .map_or((None, None), |(camera, selection)| {
                (Some(camera.with_preview_fit(node)), selection)
            });
        Self {
            camera,
            active_camera: selection.map(|selected| ActiveCamera {
                name: selected.name.cloned(),
                row: selected.row,
                node: selected.entry.imported_node,
            }),
            model,
            panels: Rc::default(),
            input: SceneInputView::resolve(node, viewport, camera),
            draw_models: viewport_models(node).cloned(),
            scissor: SceneScissor::for_view(node),
            viewport,
            raster: None,
        }
    }

    pub(crate) fn with_raster(mut self, raster: Option<[u32; 2]>) -> Self {
        self.raster = raster;
        self
    }

    pub(crate) fn with_panels(mut self, panels: Vec<SceneQueryPanel>) -> Self {
        self.panels = panels.into();
        self
    }

    pub(crate) fn has_controller_panels(&self) -> bool {
        self.panels.iter().any(|panel| panel.source.is_some())
    }

    fn raster_scale(&self) -> [f64; 2] {
        self.raster
            .filter(|size| !size.contains(&0))
            .map_or([1.0; 2], |size| {
                std::array::from_fn(|axis| f64::from(size[axis]) / self.viewport[axis])
            })
    }

    pub fn prepared_model(&self) -> Arc<SceneModel> {
        self.model.clone().unwrap_or_default()
    }

    pub fn has_active_camera(&self) -> bool {
        self.camera.is_some()
    }

    pub fn active_camera(&self) -> String {
        self.active_camera
            .as_ref()
            .and_then(|camera| camera.name.as_deref())
            .unwrap_or_default()
            .to_owned()
    }

    pub fn active_camera_row(&self) -> i64 {
        self.active_camera
            .as_ref()
            .map_or(-1, |camera| i64::from(camera.row))
    }

    pub fn active_camera_node(&self) -> i64 {
        self.active_camera
            .as_ref()
            .and_then(|camera| camera.node)
            .and_then(|node| i64::try_from(node).ok())
            .unwrap_or(-1)
    }

    pub fn project(&self, point: Point3D) -> ProjectedPoint3D {
        let mut projected = self
            .camera
            .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point));
        projected.inside &= self.contains(projected.point);
        projected
    }

    pub fn screen_ray(&self, point: Point2D) -> ViewRay3D {
        self.camera
            .as_ref()
            .filter(|_| self.contains(point))
            .and_then(|camera| camera.view_ray(point))
            .unwrap_or_default()
    }

    pub fn input_ray(&self, point: Point2D) -> ViewRay3D {
        self.input
            .as_ref()
            .filter(|input| input.contains(point))
            .and_then(|input| input.camera.view_ray(point))
            .unwrap_or_default()
    }

    pub fn world_units_per_pixel(&self, point: Point3D) -> f64 {
        self.camera
            .as_ref()
            .map_or(0.0, |camera| camera.world_units_per_pixel(point))
    }

    pub fn input_world_units_per_pixel(&self, point: Point3D) -> f64 {
        self.input
            .as_ref()
            .filter(|input| input.has_visible_region())
            .map_or(0.0, |input| input.camera.world_units_per_pixel(point))
    }

    /// Project the portion of a world box inside the viewport and its section planes.
    pub fn project_bounds(&self, bounds: crate::Bounds3D) -> Bounds2D {
        let Some(camera) = self.camera.as_ref().filter(|_| bounds.valid()) else {
            return Bounds2D::default();
        };
        project_clipped_bounds(camera, self.scissor, |frustum, visit| {
            frustum.clipped_box(bounds, visit);
        })
    }

    /// Test visibility against the CPU geometry of the primary scene draw.
    pub fn point_visible(&self, point: Point3D, bias: f64) -> bool {
        let Some(camera) = &self.camera else {
            return false;
        };
        let projected = camera.project(point);
        if !projected.inside || !self.contains(projected.point) || !bias.is_finite() || bias < 0.0 {
            return false;
        }
        let Some(model) = self.model.as_deref() else {
            return true;
        };
        let Some((point, ray)) = point
            .narrow()
            .zip(camera.scene_ray_with_scale(projected.point, self.raster_scale()))
        else {
            return false;
        };
        let distance = (Vector3::from(point) - ray.ray.origin).dot(&ray.ray.direction);
        let geometry = model.geometry(camera);
        let visibility = self
            .draw_models
            .as_ref()
            .and_then(|selection| geometry.model_visibility(model, selection));
        !ray.with_visibility(visibility.as_deref())
            .occluded_before(&geometry, distance - bias as f32)
    }

    pub fn unproject(&self, point: Point2D, depth: f64, fallback: Point3D) -> Point3D {
        self.camera
            .and_then(|camera| camera.unproject(point, depth))
            .unwrap_or(fallback)
    }

    pub fn pick(&self, point: Point2D) -> String {
        self.trace(point, |ray, geometry| ray.id(geometry))
            .unwrap_or_default()
    }

    pub fn pick_node(&self, point: Point2D) -> String {
        self.model.as_ref().map_or_else(String::new, |model| {
            model.node_reference(self.hit(point).row_index)
        })
    }

    pub fn pick_instance_reference(&self, point: Point2D) -> String {
        let Some(model) = self.model.as_deref() else {
            return String::new();
        };
        self.trace_input(point, |ray, geometry| {
            ray.nearest(geometry, &RayRows::All)
                .map_or_else(String::new, |(index, _)| {
                    SceneSurfaceIdentity::from_picked_object(model, geometry, index)
                })
        })
        .unwrap_or_default()
    }

    pub fn ray_pick_instance_reference(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
    ) -> String {
        let Some(model) = self.model.as_deref() else {
            return String::new();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.nearest(geometry, &RayRows::All)
                .map_or_else(String::new, |(index, _)| {
                    SceneSurfaceIdentity::from_picked_object(model, geometry, index)
                })
        })
        .unwrap_or_default()
    }

    pub fn resolve_instance_reference(&self, reference: &str) -> Instance3D {
        let resolve = || {
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            let model = self.model.as_deref()?;
            let input = self.input.as_ref()?;
            let geometry = input.base_geometry(model);
            let index = target.locate_instance(model, &geometry)?;
            let object = &geometry[index];
            let layers = input.camera.layer_mask();
            if object.layers & layers == 0
                || !object.visible_at_distance(input.lod_camera().eye_position())
                || input
                    .models
                    .as_ref()
                    .and_then(|models| geometry.model_visibility(model, models))
                    .is_some_and(|selection| !selection.contains(index as u32))
                || input.renderables != CaptureRenderables::All
                    && !object
                        .mesh
                        .materials()
                        .iter()
                        .any(|material| input.renderables.includes(material.is_blended()))
            {
                return None;
            }
            Some(Instance3D::from_object(object, object.instance_address()?))
        };
        resolve().unwrap_or_default()
    }

    pub fn hit_instance_reference(&self, point: Point2D, reference: &str) -> Hit3D {
        let selected = || {
            let model = self.model.as_deref()?;
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            self.trace_input(point, |ray, geometry| {
                let index = target.locate_instance(model, geometry)?;
                Some(ray.first(
                    geometry,
                    &RayRows::Instance(geometry[index].instance_address()?),
                ))
            })
            .flatten()
        };
        selected().unwrap_or_default()
    }

    pub fn ray_hit_instance_reference(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        reference: &str,
    ) -> Hit3D {
        let selected = || {
            let model = self.model.as_deref()?;
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            self.trace_world(origin, direction, max, |ray, geometry| {
                let index = target.locate_instance(model, geometry)?;
                Some(ray.first(
                    geometry,
                    &RayRows::Instance(geometry[index].instance_address()?),
                ))
            })
            .flatten()
        };
        selected().unwrap_or_default()
    }

    pub fn hit(&self, point: Point2D) -> Hit3D {
        self.first(point, &RayRows::All)
    }

    /// Attach a point to the triangle seen through this viewport's input camera.
    pub fn surface_anchor(&self, point: Point2D) -> SurfaceAnchor3D {
        self.capture_surface_anchor(point)
            .map_or_else(SurfaceAnchor3D::default, |(anchor, position)| {
                SurfaceAnchor3D::captured(anchor, position)
            })
    }

    fn capture_surface_anchor(&self, point: Point2D) -> Option<(SceneSurfaceAnchor, Point3D)> {
        let model = self.model.as_deref()?;
        self.trace_input(point, |ray, geometry| {
            let (index, hit) = ray.nearest(geometry, &RayRows::All)?;
            let object = &geometry[index];
            let anchor = SceneSurfaceAnchor::new(model, object, hit)?;
            let position = anchor.position(object)?;
            Some((anchor, position))
        })
        .flatten()
    }

    /// Resolve a previously captured point against the current input scene.
    pub fn resolve_surface_anchor(&self, anchor: SurfaceAnchor3D) -> SurfaceAnchor3D {
        let position = anchor.anchor.as_deref().and_then(|reference| {
            self.resolve_surface_anchors(&[reference])
                .into_iter()
                .next()
                .flatten()
        });
        anchor.resolved(position)
    }

    fn resolve_surface_anchors(&self, anchors: &[&SceneSurfaceAnchor]) -> Vec<Option<Point3D>> {
        if anchors.is_empty() {
            return Vec::new();
        }
        let Some((model, input)) = self.model.as_deref().zip(self.input.as_ref()) else {
            return vec![None; anchors.len()];
        };
        let geometry = input.base_geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let layers = input.camera.layer_mask();
        let eye = input.lod_camera().eye_position();
        resolve_anchors_in_geometry(model, &geometry, anchors, |index, object| {
            object.layers & layers != 0
                && object.visible_at_distance(eye)
                && selection
                    .as_ref()
                    .is_none_or(|mask| mask.contains(index as u32))
        })
    }

    pub(crate) fn hit_item(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_input(point, |ray, geometry| {
            ray.hit_item(
                self.model.as_deref()?,
                geometry,
                sources,
                &self.panels,
                scope,
            )
        })
        .flatten()
        .unwrap_or_default()
    }

    pub(crate) fn hit_scene(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        let Some(model) = self.model.as_deref() else {
            return Hit3D::default();
        };
        self.trace_input(point, |ray, geometry| {
            ray.hit_scene(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub(crate) fn hit_scene_all(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> VecModel<Hit3D> {
        let Some(model) = self.model.as_deref() else {
            return VecModel::default();
        };
        self.trace_input(point, |ray, geometry| {
            ray.hit_scene_all(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub fn hit_all(&self, point: Point2D) -> VecModel<Hit3D> {
        self.all(point, &RayRows::All)
    }

    pub fn hit_row(&self, point: Point2D, row: i64) -> Hit3D {
        self.first(point, &RayRows::Row(row))
    }

    pub fn hit_subset(&self, point: Point2D, rows: &[i64]) -> VecModel<Hit3D> {
        self.all(point, &RayRows::subset(rows))
    }

    pub fn hit_node(&self, point: Point2D, node: &str) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| self.hit_row(point, row))
    }

    pub fn hit_node_subset(&self, point: Point2D, nodes: &[String]) -> VecModel<Hit3D> {
        self.target_node_subset(nodes)
            .map_or_else(VecModel::default, |rows| self.all(point, &rows))
    }

    pub fn hit_instance(&self, point: Point2D, row: i64, node: i64, index: i64) -> Hit3D {
        RayRows::instance([row, node, index])
            .map_or_else(Hit3D::default, |rows| self.first(point, &rows))
    }

    pub fn ray_hit(&self, origin: Point3D, direction: Vector3D, max: f64) -> Hit3D {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &RayRows::All)
        })
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_item(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_item(model, geometry, sources, &self.panels, scope)
        })
        .flatten()
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_scene(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_scene(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_scene_all(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> VecModel<Hit3D> {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_scene_all(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    fn trace_world_input<T>(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        query: impl FnOnce(SceneRay<'_>, &SceneModel, &SceneGeometry) -> T,
    ) -> Option<T> {
        let input = self.input.as_ref()?;
        let model = self.model.as_deref()?;
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let ray = world_query(
            origin,
            direction,
            max,
            Some(input.camera.layer_mask() as i64),
        )?
        .with_camera(input.camera.eye_position())
        .with_section(&input.camera)
        .with_visibility(selection.as_deref())
        .with_renderables(input.renderables);
        Some(query(ray, model, &geometry))
    }

    pub fn ray_hit_all(&self, origin: Point3D, direction: Vector3D, max: f64) -> VecModel<Hit3D> {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &RayRows::All)
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_row(&self, origin: Point3D, direction: Vector3D, max: f64, row: i64) -> Hit3D {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &RayRows::Row(row))
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_subset(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        rows: &[i64],
    ) -> VecModel<Hit3D> {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &RayRows::subset(rows))
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_node(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        node: &str,
    ) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| {
                self.ray_hit_row(origin, direction, max, row)
            })
    }

    pub fn ray_hit_node_subset(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        nodes: &[String],
    ) -> VecModel<Hit3D> {
        let Some(rows) = self.target_node_subset(nodes) else {
            return VecModel::default();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &rows)
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_instance(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        row: i64,
        node: i64,
        instance: i64,
    ) -> Hit3D {
        let Some(rows) = RayRows::instance([row, node, instance]) else {
            return Hit3D::default();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &rows)
        })
        .unwrap_or_default()
    }

    pub fn closest_point(&self, origin: Point3D, radius: f64) -> Hit3D {
        self.nearest(origin, radius, None)
    }

    pub fn closest_point_row(&self, origin: Point3D, radius: f64, row: i64) -> Hit3D {
        u32::try_from(row).ok().map_or_else(Hit3D::default, |row| {
            self.nearest(origin, radius, Some(row))
        })
    }

    pub fn closest_point_node(&self, origin: Point3D, radius: f64, node: &str) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| {
                self.closest_point_row(origin, radius, row)
            })
    }

    fn target_node_row(&self, node: &str) -> Option<i64> {
        let row = self.model.as_ref()?.resolve_node(node);
        (row >= 0).then_some(row)
    }

    fn target_node_subset(&self, nodes: &[String]) -> Option<RayRows> {
        let rows = self.model.as_ref()?.resolve_nodes(nodes);
        (!rows.is_empty()).then_some(RayRows::Subset(rows))
    }

    fn trace_world<T>(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let camera = self.camera.filter(|camera| camera.layer_mask() != 0)?;
        let model = self.model.as_ref()?;
        let geometry = model.geometry(&camera);
        let ray = world_query(origin, direction, max, Some(camera.layer_mask() as i64))?
            .with_camera(camera.eye_position())
            .with_section(&camera);
        Some(query(ray, &geometry))
    }

    fn nearest(&self, origin: Point3D, radius: f64, row: Option<u32>) -> Hit3D {
        let Some((camera, model)) = self.camera.zip(self.model.as_ref()) else {
            return Hit3D::default();
        };
        let layers = camera.layer_mask();
        if layers == 0 {
            return Hit3D::default();
        }
        let eye = camera.eye_position();
        nearest_point_in(
            &model.geometry(&camera),
            origin,
            radius,
            camera.sections(),
            |object| {
                object.layers & layers != 0
                    && row.is_none_or(|row| object.scene_row() == Some(row))
                    && object.visible_at_distance(eye)
            },
        )
    }

    pub fn pick_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<i64> {
        let Some(model) = &self.model else {
            return VecModel::default();
        };
        let points = match self.scissor {
            Some(scissor) => {
                let Some(points) = scissor.intersect_selection([start, end]) else {
                    return VecModel::default();
                };
                points
            }
            None => [start, end],
        };
        pick_rect_rows(model, self.camera, points, self.raster_scale())
    }

    pub fn pick_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        self.rect_node_references(self.pick_in_rect(start, end))
    }

    /// Select model and Item2D nodes intersecting the displayed input rectangle.
    pub fn pick_scene_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        let Some((input, model)) = self.input.as_ref().zip(self.model.as_deref()) else {
            return VecModel::default();
        };
        let camera = &input.camera;
        let Some(corners) = input.selection_rectangle([start, end]) else {
            return VecModel::default();
        };
        let Some(region) = Frustum::selection(camera, corners).filter(|_| camera.layer_mask() != 0)
        else {
            return VecModel::default();
        };
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let mut rows = rect_geometry_rows(
            &geometry,
            camera,
            &region,
            corners,
            self.input_raster_scale(input),
            input.renderables,
            selection.as_deref(),
        );
        let sections = camera.sections();
        rows.extend(self.panels.iter().filter_map(|panel| {
            let row = u32::try_from(panel.row).ok()?;
            let local = sections
                .has_scoped_planes()
                .then(|| region.with_scoped_planes(sections, panel.bounds.section_rank));
            local
                .as_ref()
                .unwrap_or(&region)
                .clipped_quad(panel.bounds.corners(), |_| {})
                .then_some(row)
        }));
        self.rect_node_references(sorted_rect_rows(rows))
    }

    /// Find rows represented by the frontmost selectable surfaces under the input rectangle.
    pub fn pick_visible_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<i64> {
        self.visible_rect_rows(start, end, &[])
    }

    /// Select the frontmost models and mounted panels at sampled pixels.
    pub fn pick_visible_scene_nodes_in_rect(
        &self,
        start: Point2D,
        end: Point2D,
    ) -> VecModel<String> {
        self.rect_node_references(self.visible_rect_rows(start, end, &self.panels))
    }

    fn visible_rect_rows(
        &self,
        start: Point2D,
        end: Point2D,
        panels: &[SceneQueryPanel],
    ) -> VecModel<i64> {
        let Some((input, model)) = self.input.as_ref().zip(self.model.as_deref()) else {
            return VecModel::default();
        };
        let camera = &input.camera;
        let Some([min, max]) = input.selection_rectangle([start, end]) else {
            return VecModel::default();
        };
        let Some(([left, top], [columns, rows], step)) =
            rectangle_probe_grid([min.x.0, min.y.0], [max.x.0, max.y.0])
        else {
            return VecModel::default();
        };
        let geometry = input.geometry(model);
        if (geometry.is_empty() && panels.is_empty()) || camera.layer_mask() == 0 {
            return VecModel::default();
        }
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let scale = self.input_raster_scale(input);
        let mut selected = BTreeSet::new();
        for y in 0..rows {
            for x in 0..columns {
                let point = Point2D::new(
                    Length(left + x as f64 * step),
                    Length(top + y as f64 * step),
                );
                let Some(ray) = camera.scene_ray_with_scale(point, scale) else {
                    continue;
                };
                let ray = ray
                    .with_visibility(selection.as_deref())
                    .with_renderables(input.renderables);
                let nearest = ray.nearest(&geometry, &RayRows::All);
                let limit = nearest.map_or(ray.max, |(_, surface)| surface.distance);
                let front = match ray.nearest_panel(panels.iter().map(|panel| panel.bounds), limit)
                {
                    Some((index, _, distance)) => u32::try_from(panels[index].row)
                        .ok()
                        .map(|row| (row, distance)),
                    None => nearest.and_then(|(index, surface)| {
                        geometry[index]
                            .scene_row()
                            .map(|row| (row, surface.distance))
                    }),
                };
                if let Some((row, distance)) = front
                    && !selected.contains(&row)
                    && !ray.occluded_before(&geometry, distance)
                {
                    selected.insert(row);
                }
            }
        }
        selected
            .into_iter()
            .map(i64::from)
            .collect::<Vec<_>>()
            .into()
    }

    pub fn pick_visible_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        self.rect_node_references(self.pick_visible_in_rect(start, end))
    }

    fn rect_node_references(&self, rows: VecModel<i64>) -> VecModel<String> {
        let Some(model) = &self.model else {
            return VecModel::default();
        };
        rows.snapshot()
            .into_iter()
            .map(|row| model.node_reference(row))
            .filter(|reference| !reference.is_empty())
            .collect::<Vec<_>>()
            .into()
    }

    fn contains(&self, point: Point2D) -> bool {
        self.scissor
            .is_none_or(|scissor| scissor.contains([point.x.0, point.y.0]))
    }

    fn input_raster_scale(&self, input: &SceneInputView) -> [f64; 2] {
        if input.capture.is_some() {
            input.raster_scale(self.raster)
        } else {
            self.raster_scale()
        }
    }

    fn trace_input<T>(
        &self,
        point: Point2D,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let input = self.input.as_ref().filter(|input| input.contains(point))?;
        let model = self.model.as_deref()?;
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let scale = self.input_raster_scale(input);
        let ray = input
            .camera
            .scene_ray_with_scale(point, scale)?
            .with_visibility(selection.as_deref())
            .with_renderables(input.renderables);
        Some(query(ray, &geometry))
    }

    fn trace<T>(
        &self,
        point: Point2D,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let camera = self.camera.as_ref().filter(|_| self.contains(point))?;
        let model = self.model.as_ref()?;
        let geometry = model.geometry(camera);
        let ray = camera.scene_ray_with_scale(point, self.raster_scale())?;
        Some(query(ray, &geometry))
    }

    fn first(&self, point: Point2D, rows: &RayRows) -> Hit3D {
        self.trace(point, |ray, geometry| ray.first(geometry, rows))
            .unwrap_or_default()
    }

    fn all(&self, point: Point2D, rows: &RayRows) -> VecModel<Hit3D> {
        self.trace(point, |ray, geometry| ray.all(geometry, rows))
            .unwrap_or_default()
    }
}

fn rectangle_probe_grid(min: [f64; 2], max: [f64; 2]) -> Option<([f64; 2], [usize; 2], f64)> {
    const MAX_PROBES: f64 = 16_384.0;
    let size = std::array::from_fn::<_, 2, _>(|axis| max[axis] - min[axis]);
    if !size.iter().all(|side| side.is_finite() && *side > 0.0) {
        return None;
    }
    let mut step = 1.0;
    loop {
        let grid = std::array::from_fn::<_, 2, _>(|axis| {
            let first = ((min[axis] / step - 0.5).ceil() + 0.5) * step;
            if first < max[axis] {
                (first, ((max[axis] - first) / step).ceil())
            } else {
                (min[axis] + size[axis] * 0.5, 1.0)
            }
        });
        if grid[0].1 * grid[1].1 <= MAX_PROBES {
            return Some((
                grid.map(|axis| axis.0),
                grid.map(|axis| axis.1 as usize),
                step,
            ));
        }
        step *= 2.0;
    }
}

fn projection_clip_rect(
    camera: &SceneCamera,
    scissor: Option<SceneScissor>,
) -> Option<[Point2D; 2]> {
    let [x, y, width, height] = camera.content_rect();
    let viewport = [
        Point2D::new(Length(x), Length(y)),
        Point2D::new(Length(x + width), Length(y + height)),
    ];
    scissor.map_or(Some(viewport), |s| s.intersect_selection(viewport))
}

/// Project the clipped vertices of geometry in the current viewport.
fn project_clipped_bounds(
    camera: &SceneCamera,
    scissor: Option<SceneScissor>,
    collect: impl FnOnce(&Frustum, &mut dyn FnMut(Vector3<f64>)),
) -> Bounds2D {
    let [x, y, width, height] = camera.content_rect();
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let Some(clip) = projection_clip_rect(camera, scissor) else {
        return Bounds2D::default();
    };
    let Some(frustum) = Frustum::selection(camera, clip) else {
        return Bounds2D::default();
    };
    let [clip_x, clip_y, _, clip_w] = camera.clip_rows().map(|row| row.map(f64::from));
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    collect(&frustum, &mut |p| {
        let eval = |[a, b, c, d]: [f64; 4]| a * p.x + b * p.y + c * p.z + d;
        let w = eval(clip_w);
        if w <= 0.0 || !w.is_finite() {
            return;
        }
        let sx = x + (eval(clip_x) / w * 0.5 + 0.5) * width;
        let sy = y + (0.5 - eval(clip_y) / w * 0.5) * height;
        if !sx.is_finite() || !sy.is_finite() {
            return;
        }
        let sx = sx.clamp(clip[0].x.0, clip[1].x.0);
        let sy = sy.clamp(clip[0].y.0, clip[1].y.0);
        min = [min[0].min(sx), min[1].min(sy)];
        max = [max[0].max(sx), max[1].max(sy)];
    });
    Bounds2D::new(point(min[0], min[1]), point(max[0], max[1]))
}

fn pick(geometry: &[SceneObject], camera: Option<SceneCamera>, point: Point2D) -> String {
    camera
        .as_ref()
        .and_then(|camera| camera.scene_ray(point))
        .and_then(|query| trace_id(geometry, query))
        .map_or_else(String::new, str::to_owned)
}

#[doc(hidden)]
pub fn pick_objects(
    geometry: &[SceneObject],
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
) -> String {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]);
    pick(geometry, camera, point)
}

#[doc(hidden)]
pub fn pick_model(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> String {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]).map_or_else(
        String::new,
        |camera| {
            let camera = camera.with_layer_mask(layers);
            camera
                .scene_ray(point)
                .map_or_else(String::new, |ray| ray.id(&model.geometry(&camera)))
        },
    )
}

#[doc(hidden)]
pub fn pick_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> String {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(String::new, |camera| {
            let camera = camera.with_layer_mask(layers);
            camera
                .scene_ray(point)
                .map_or_else(String::new, |ray| ray.id(&model.geometry(&camera)))
        })
}

fn hit(geometry: &[SceneObject], camera: Option<SceneCamera>, point: Point2D) -> Hit3D {
    camera
        .as_ref()
        .and_then(|camera| camera.scene_ray(point))
        .and_then(|query| trace_surfaces(geometry, query))
        .map_or_else(Hit3D::default, Hit3D::from)
}

#[doc(hidden)]
pub fn hit_objects(
    geometry: &[SceneObject],
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
) -> Hit3D {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]);
    hit(geometry, camera, point)
}

#[doc(hidden)]
pub fn hit_model(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> Hit3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]).map_or_else(
        Hit3D::default,
        |camera| {
            let camera = camera.with_layer_mask(layers);
            camera.scene_ray(point).map_or_else(Hit3D::default, |ray| {
                ray.first(&model.geometry(&camera), &RayRows::All)
            })
        },
    )
}

#[doc(hidden)]
pub fn hit_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> Hit3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(Hit3D::default, |camera| {
            let camera = camera.with_layer_mask(layers);
            camera.scene_ray(point).map_or_else(Hit3D::default, |ray| {
                ray.first(&model.geometry(&camera), &RayRows::All)
            })
        })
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

/// Pick in a laid-out viewport, including views without geometry observers.
#[doc(hidden)]
pub fn inspect_scene_view(
    node: &Node,
    viewport: [f64; 2],
    point: Point2D,
    select_parent: bool,
) -> (Hit3D, Option<String>, Option<SceneTranslationGizmo>) {
    let query = inspect_view_query(node, viewport);
    let hit = query
        .trace_input(point, |ray, geometry| ray.first(geometry, &RayRows::All))
        .unwrap_or_default();
    let parent = (select_parent && hit.valid && hit.instance_index < 0)
        .then(|| {
            let (name, _) = hit.object_id.rsplit_once('/')?;
            let row = query.model.as_ref()?.named_row(name)?;
            Some((name.to_owned(), row))
        })
        .flatten();
    let row = parent.as_ref().map_or(hit.row_index, |(_, row)| *row);
    let gizmo = (hit.valid && hit.instance_index < 0)
        .then(|| translation_gizmo(&query, row))
        .flatten();
    (hit, parent.map(|(name, _)| name), gizmo)
}

/// Sample the same posed surface used by viewport picking and keep its triangle identity.
#[doc(hidden)]
pub fn inspect_scene_surface_anchor(
    node: &Node,
    viewport: [f64; 2],
    point: Point2D,
) -> Option<(SceneSurfaceAnchor, Point3D)> {
    inspect_view_query(node, viewport).capture_surface_anchor(point)
}

/// Resolve tracked triangles in one pass over the current posed input scene.
#[doc(hidden)]
pub fn resolve_scene_surface_anchors(
    node: &Node,
    viewport: [f64; 2],
    anchors: &[&SceneSurfaceAnchor],
) -> Vec<Option<Point3D>> {
    inspect_view_query(node, viewport).resolve_surface_anchors(anchors)
}

fn resolve_anchors_in_geometry(
    model: &SceneModel,
    geometry: &SceneGeometry,
    anchors: &[&SceneSurfaceAnchor],
    includes: impl Fn(usize, &SceneObject) -> bool,
) -> Vec<Option<Point3D>> {
    let mut candidates: HashMap<_, Vec<_>> = anchors
        .iter()
        .map(|anchor| (&anchor.identity, Vec::new()))
        .collect();
    for (index, object) in geometry.iter().enumerate() {
        if !object.projected_decal
            && object.section_source.is_none()
            && includes(index, object)
            && let Some(identity) = SceneSurfaceIdentity::stable(model, object)
            && let Some(matches) = candidates.get_mut(&identity)
        {
            matches.push(object);
        }
    }
    anchors
        .iter()
        .map(|anchor| {
            let mut matches = candidates
                .get(&anchor.identity)?
                .iter()
                .filter_map(|object| anchor.position(object));
            let position = matches.next()?;
            matches.next().is_none().then_some(position)
        })
        .collect()
}

/// Resolve the attachment in the prepared model's primary geometry, without a viewport.
#[doc(hidden)]
pub fn resolve_surface_anchor(model: &SceneModel, anchor: SurfaceAnchor3D) -> SurfaceAnchor3D {
    let position = anchor.anchor.as_deref().and_then(|reference| {
        resolve_anchors_in_geometry(model, model.primary_geometry(), &[reference], |_, _| true)
            .into_iter()
            .next()
            .flatten()
    });
    anchor.resolved(position)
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

/// Update a measurement path against one scene snapshot, keeping gaps in the path.
#[doc(hidden)]
pub fn measure_path<T: Clone + 'static>(
    model: &SceneModel,
    rows: &crate::VecModel<T>,
    point: impl Fn(&T) -> MeasurePoint3D,
    update: impl Fn(T, MeasuredPoint3D) -> T,
) -> crate::VecModel<T> {
    let rows = rows.snapshot();
    let points: Vec<_> = rows.iter().map(point).collect();
    let anchors: Vec<_> = points
        .iter()
        .filter_map(|point| match point {
            MeasurePoint3D::Surface(anchor) => anchor.anchor.as_deref(),
            MeasurePoint3D::Fixed(_) => None,
        })
        .collect();
    let mut resolved = if anchors.is_empty() {
        Vec::new()
    } else {
        resolve_anchors_in_geometry(model, model.primary_geometry(), &anchors, |_, _| true)
    }
    .into_iter();
    let mut previous: Option<Point3D> = None;
    let mut distance = 0.0;
    rows.into_iter()
        .zip(&points)
        .enumerate()
        .map(|(index, (row, point))| {
            let position = match point {
                MeasurePoint3D::Fixed(position) => Some(*position),
                MeasurePoint3D::Surface(anchor) => anchor
                    .anchor
                    .as_ref()
                    .and_then(|_| resolved.next().flatten()),
            }
            .filter(|point| [point.x, point.y, point.z].into_iter().all(f64::is_finite));
            let segment = match (previous, position) {
                (Some(from), Some(to)) => {
                    (to.x - from.x).hypot((to.y - from.y).hypot(to.z - from.z))
                }
                (None, Some(_)) if index == 0 => 0.0,
                _ => -1.0,
            };
            let segment = if segment.is_finite() { segment } else { -1.0 };
            distance = if distance >= 0.0 && segment >= 0.0 && (distance + segment).is_finite() {
                distance + segment
            } else {
                -1.0
            };
            previous = position;
            update(
                row,
                MeasuredPoint3D {
                    position: position.unwrap_or_default(),
                    valid: position.is_some(),
                    segment,
                    distance,
                },
            )
        })
        .collect::<Vec<_>>()
        .into()
}

fn inspect_view_query(node: &Node, viewport: [f64; 2]) -> SceneViewQuery {
    node.geometry_handle()
        .map(|handle| handle.scene_view())
        .filter(|query| query.model.is_some())
        .unwrap_or_else(|| SceneViewQuery::for_view(node, viewport))
}

/// Instance data and an anchor in the laid-out viewport, for the scene inspector.
#[doc(hidden)]
pub struct SceneInstanceInspection {
    pub instance: Instance3D,
    pub count: usize,
    pub anchor: Option<Point2D>,
}

/// Inspect a drawable instance by address, or pick the first address in a row.
#[doc(hidden)]
pub fn inspect_scene_instances(
    view: &Node,
    viewport: [f64; 2],
    row: u32,
    address: Option<[i64; 2]>,
) -> Option<SceneInstanceInspection> {
    let query = inspect_view_query(view, viewport);
    let input = query.input.as_ref()?;
    let camera = input.lod_camera();
    let model = query.model.as_ref()?;
    let geometry = input.base_geometry(model);
    let models = input
        .models
        .as_ref()
        .and_then(|models| geometry.model_visibility(model, models));
    let frustum = camera
        .frustum_culling(view)
        .then(|| geometry.visibility(camera));
    let eye = camera.eye_position();
    let layers = camera.layer_mask();
    let mut count = 0;
    let mut selected = None;
    for (index, object) in geometry.iter().enumerate() {
        if object.scene_row() != Some(row)
            || object.layers & layers == 0
            || !object.visible_at_distance(eye)
            || input.renderables != CaptureRenderables::All
                && !object
                    .mesh
                    .materials()
                    .iter()
                    .any(|material| input.renderables.includes(material.is_blended()))
            || models
                .as_ref()
                .is_some_and(|mask| !mask.contains(index as u32))
            || frustum
                .as_ref()
                .is_some_and(|mask| !mask.contains(index as u32))
        {
            continue;
        }
        let Some(candidate @ [_, node, instance]) = object.instance_address() else {
            continue;
        };
        if instance < 0 {
            continue;
        }
        count += 1;
        if selected.is_none() && address.is_none_or(|address| address == [node, instance]) {
            selected = Some(Instance3D::from_object(object, candidate));
        }
    }
    let instance = selected?;
    let projected = input.camera.project(instance.origin);
    Some(SceneInstanceInspection {
        instance,
        count,
        anchor: (projected.inside && input.contains(projected.point)).then_some(projected.point),
    })
}

/// Reuse the same projection and local axes for a row selected without a ray hit.
#[doc(hidden)]
pub fn inspect_scene_transform(
    node: &Node,
    viewport: [f64; 2],
    row: u32,
) -> Option<SceneTranslationGizmo> {
    translation_gizmo(&inspect_view_query(node, viewport), i64::from(row))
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

#[doc(hidden)]
pub fn inspect_scene_section(
    node: &Node,
    viewport: [f64; 2],
    hit: &Hit3D,
) -> Option<SceneSectionGizmo> {
    if !hit.valid {
        return None;
    }
    let index = usize::try_from(hit.section_plane_index).ok()?;
    let query = inspect_view_query(node, viewport);
    let input = query.input.as_ref()?;
    let camera = &input.camera;
    let &equation = camera.sections().active().get(index)?;
    let [a, b, c, d] = equation.map(f64::from);
    let normal = Vector3::new(a, b, c);
    let hit = Vector3::new(hit.position.x, hit.position.y, hit.position.z);
    // The generated cap is biased slightly inward. Place the handle on the
    // actual section plane and use its normal in world units.
    let anchor = hit - normal * ((normal.dot(&hit) + d) / normal.norm_squared());
    let point = Point3D::new(anchor.x, anchor.y, anchor.z);
    let (projected, project_axis) = edit_projection(camera, point)?;
    if !input.contains(projected.point) {
        return None;
    }
    Some(SceneSectionGizmo {
        source_row: match camera.sections().source(index) {
            super::section::SectionSource::Record(row) => Some(row),
            _ => None,
        },
        node_row: match camera.sections().source(index) {
            super::section::SectionSource::Node(row) => Some(row),
            _ => None,
        },
        equation,
        origin: projected.point,
        axis: project_axis(normal.normalize().cast()),
    })
}

fn translation_gizmo(query: &SceneViewQuery, row: i64) -> Option<SceneTranslationGizmo> {
    let input = query.input.as_ref()?;
    let edit = query.model.as_ref()?.edit_frame(row)?;
    let [x, y, z] = <[f32; 3]>::from(edit.pivot).map(f64::from);
    let (projected, project_axis) = edit_projection(&input.camera, Point3D::new(x, y, z))?;
    if !projected.inside || !input.contains(projected.point) {
        return None;
    }
    let rotation = edit.rotation.matrix();
    let unscaled = edit.parent * rotation;
    Some(SceneTranslationGizmo {
        origin: projected.point,
        axes: std::array::from_fn(|axis| project_axis(edit.parent.column(axis).into_owned())),
        scale_axes: std::array::from_fn(|axis| project_axis(edit.local.column(axis).into_owned())),
        rotation_axes: std::array::from_fn(|axis| project_axis(unscaled.column(axis).into_owned())),
        yaw_horizontal: [rotation[(0, 0)], rotation[(1, 0)]],
        quaternion_rotation: edit.quaternion_rotation,
        scale_limits: [
            super::hierarchy::MIN_AUTHORED_SCALE,
            super::hierarchy::MAX_AUTHORED_SCALE,
        ]
        .map(f64::from),
        local_limit: f64::from(super::hierarchy::MAX_AUTHORED_POSITION),
    })
}

impl SceneInputView {
    /// Project the world-space axes of a game placement, including perspective
    /// and the active capture's clipping, without needing a render row ID.
    #[doc(hidden)]
    pub fn world_translation(
        &self,
        point: Point3D,
    ) -> Option<(Point2D, [SceneTranslationAxis; 3])> {
        let (projected, axis) = edit_projection(&self.camera, point)?;
        (projected.inside && self.contains(projected.point)).then(|| {
            (
                projected.point,
                [axis(Vector3::x()), axis(Vector3::y()), axis(Vector3::z())],
            )
        })
    }
}

fn edit_projection(
    camera: &SceneCamera,
    point: Point3D,
) -> Option<(
    ProjectedPoint3D,
    impl Fn(Vector3<f32>) -> SceneTranslationAxis + use<>,
)> {
    let projected = camera.project(point);
    if !projected.valid {
        return None;
    }
    let [x, y, _, w] = camera.clip_position(point.narrow()?).map(f64::from);
    if w <= 0.0 {
        return None;
    }
    let [_, _, width, height] = camera.content_rect();
    let [clip_x, clip_y, _, clip_w] = camera.clip_rows().map(|row| row.map(f64::from));
    let project_axis = move |delta: Vector3<f32>| {
        let delta = delta.cast::<f64>();
        let derivative = |[a, b, c, _]: [f64; 4]| a * delta.x + b * delta.y + c * delta.z;
        let perspective = derivative(clip_w) / w;
        SceneTranslationAxis {
            screen_delta: [
                (derivative(clip_x) / w - x / w * perspective) * width * 0.5,
                (derivative(clip_y) / w - y / w * perspective) * -height * 0.5,
            ],
            perspective,
        }
    };
    Some((projected, project_axis))
}

fn pick_rect_rows(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    corners: [Point2D; 2],
    scale: [f64; 2],
) -> VecModel<i64> {
    let Some(camera) = camera.filter(|camera| camera.layer_mask() != 0) else {
        return VecModel::default();
    };
    let Some(region) = Frustum::selection(&camera, corners) else {
        return VecModel::default();
    };
    let geometry = model.geometry(&camera);
    sorted_rect_rows(rect_geometry_rows(
        &geometry,
        &camera,
        &region,
        corners,
        scale,
        CaptureRenderables::All,
        None,
    ))
}

fn rect_geometry_rows(
    geometry: &SceneGeometry,
    camera: &SceneCamera,
    region: &Frustum,
    corners: [Point2D; 2],
    scale: [f64; 2],
    renderables: CaptureRenderables,
    selection: Option<&SceneVisibility>,
) -> Vec<u32> {
    if !renderables.includes_3d() {
        return Vec::new();
    }
    let eye = camera.eye_position();
    let eligible = |index, object: &SceneObject| {
        object.layers & camera.layer_mask() != 0
            && object.visible_at_distance(eye)
            && selection.is_none_or(|set| set.contains(index as u32))
    };
    let mut rows = Vec::new();
    geometry.visit_selection(region, |index, planes| {
        let object = &geometry[index];
        if !eligible(index, object) {
            return;
        }
        let scoped = camera
            .sections()
            .has_scoped_planes()
            .then(|| region.with_scoped_planes(camera.sections(), object.section_rank()));
        let (region, planes) = if let Some(scoped) = &scoped {
            let Some(planes) = scoped.bounds_planes(object.world_bounds()) else {
                return;
            };
            (scoped, planes)
        } else {
            (region, planes)
        };
        if let Some(row) = object.scene_row()
            && object.intersects_selection(camera, region, planes, renderables)
        {
            rows.push(row);
        }
    });
    if geometry.raster_size() > 0.0 {
        let view = super::screen_pick::RasterView::new(camera, scale);
        if let Some(rectangle) = view.rectangle(corners)
            && let Some(region) = view.candidate_region(rectangle, geometry.raster_size())
        {
            geometry.visit_selection(&region, |index, _| {
                let object = &geometry[index];
                if eligible(index, object)
                    && let Some(row) = object.scene_row()
                    && object.raster_intersects(view, &region, rectangle, renderables)
                {
                    rows.push(row);
                }
            });
        }
    }
    rows
}

fn sorted_rect_rows(mut rows: Vec<u32>) -> VecModel<i64> {
    rows.sort_unstable();
    rows.dedup();
    rows.into_iter().map(i64::from).collect::<Vec<_>>().into()
}

/// Geometry intersecting a view rectangle, reported in authored row order.
#[doc(hidden)]
pub fn pick_in_rect(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    corners: [Point2D; 2],
    layers: Option<i64>,
) -> VecModel<i64> {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    pick_rect_rows(model, camera, corners, [1.0; 2])
}

#[doc(hidden)]
pub fn pick_in_rect_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    corners: [Point2D; 2],
    layers: Option<i64>,
) -> VecModel<i64> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    pick_rect_rows(model, camera, corners, [1.0; 2])
}

impl SceneCamera {
    fn scene_ray(&self, point: Point2D) -> Option<SceneRay<'_>> {
        self.scene_ray_with_scale(point, [1.0; 2])
    }

    fn scene_ray_with_scale(&self, point: Point2D, scale: [f64; 2]) -> Option<SceneRay<'_>> {
        let (ray, min, max) = self.pointer_ray(point)?;
        Some(
            SceneRay::new(ray, min, max, self.layer_mask())
                .with_viewport(self, point, scale)
                .with_section(self),
        )
    }
}

fn hit_all(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    point: Point2D,
    rows: &RayRows,
) -> VecModel<Hit3D> {
    camera
        .and_then(|camera| {
            let ray = camera.scene_ray(point)?;
            Some(ray.all(&model.geometry(&camera), rows))
        })
        .unwrap_or_default()
}

#[doc(hidden)]
pub fn hit_row(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    row: i64,
    layers: Option<i64>,
) -> Hit3D {
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &RayRows::Row(row))
}

#[doc(hidden)]
pub fn hit_row_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    row: i64,
    layers: Option<i64>,
) -> Hit3D {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &RayRows::Row(row))
}

#[doc(hidden)]
pub fn hit_instance(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    address: [i64; 3],
    layers: Option<i64>,
) -> Hit3D {
    let Some(rows) = RayRows::instance(address) else {
        return Hit3D::default();
    };
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &rows)
}

#[doc(hidden)]
pub fn hit_instance_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    address: [i64; 3],
    layers: Option<i64>,
) -> Hit3D {
    let Some(rows) = RayRows::instance(address) else {
        return Hit3D::default();
    };
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &rows)
}

fn hit_filtered(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    point: Point2D,
    rows: &RayRows,
) -> Hit3D {
    camera
        .and_then(|camera| {
            let ray = camera.scene_ray(point)?;
            Some(ray.first(&model.geometry(&camera), rows))
        })
        .unwrap_or_default()
}

#[doc(hidden)]
pub fn hit_subset(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    rows: &[i64],
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::subset(rows))
}

#[doc(hidden)]
pub fn hit_subset_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    rows: &[i64],
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::subset(rows))
}

#[doc(hidden)]
pub fn hit_all_objects(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::All)
}

#[doc(hidden)]
pub fn hit_all_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::All)
}

#[doc(hidden)]
pub fn project(
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point3D,
) -> ProjectedPoint3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point))
}

#[doc(hidden)]
pub fn project_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point3D,
) -> ProjectedPoint3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point))
}

#[doc(hidden)]
pub fn unproject(
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    depth: f64,
    fallback: Point3D,
) -> Point3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .and_then(|camera| camera.unproject(point, depth))
        .unwrap_or(fallback)
}

#[doc(hidden)]
pub fn unproject_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    depth: f64,
    fallback: Point3D,
) -> Point3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .and_then(|camera| camera.unproject(point, depth))
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_polylines_cross_the_clip_even_with_both_anchors_outside() -> Result<(), &'static str>
    {
        let camera = SceneCamera::new(0.0, 0.0, 8.0, [400.0, 220.0]).ok_or("camera")?;
        let view = SceneInputView {
            camera,
            models: None,
            renderables: CaptureRenderables::All,
            scissor: None,
            capture: None,
        };
        let pixel = |x, y| Point2D::new(Length(x), Length(y));
        let clip = [pixel(40.0, 40.0), pixel(320.0, 180.0)];
        let path = view
            .project_polyline(
                &[Point3D::new(-20.0, 0.0, 0.0), Point3D::new(20.0, 0.0, 0.0)],
                clip,
            )
            .ok_or("clipped line")?;
        assert!(path.markers.is_empty());
        assert_eq!(path.segments.len(), 1);
        let [left, right] = path.segments[0];
        assert!((left.x.0 - 40.0).abs() < 0.001 && (right.x.0 - 320.0).abs() < 0.001);
        assert_eq!([left.y.0, right.y.0], [110.0; 2]);

        let path = view
            .project_polyline(
                &[Point3D::new(0.0, 0.0, 10.0), Point3D::new(0.0, 1.0, 0.0)],
                clip,
            )
            .ok_or("near plane crossing")?;
        assert_eq!(path.markers.len(), 1);
        assert_eq!(path.segments.len(), 1);
        assert!((path.segments[0][0].y.0 - 40.0).abs() < 0.001);
        Ok(())
    }

    #[test]
    fn view_ray_plane_hits_retain_lens_depth_and_world_units() -> Result<(), &'static str> {
        let settings = SceneCameraSettings::perspective(1.0, None, 0.4, None).ok_or("lens")?;
        let node = CameraNode {
            eye: Vector3::new(3.5, 1.2, 6.0),
            rotation: UnitQuaternion::from_euler_angles(0.23, 0.18, -0.08),
            settings,
            lod_bias: 1.0,
            layers: 1,
        };
        let camera = SceneCamera::from_node(&node, [460.0, 240.0]).ok_or("camera")?;
        let pixel = Point2D::new(Length(145.0), Length(63.0));
        let ray = camera.view_ray(pixel).ok_or("screen ray")?;
        assert!(ray.valid && ray.near_distance > 0.0 && ray.far_distance.is_infinite());
        let normal = Vector3D::new(
            camera.forward.x.into(),
            camera.forward.y.into(),
            camera.forward.z.into(),
        );
        let expected = camera.unproject(pixel, 4.0).ok_or("unprojection")?;
        let next = camera
            .unproject(Point2D::new(Length(pixel.x.0 + 1.0), pixel.y), 4.0)
            .ok_or("adjacent pixel")?;
        let one_pixel = Vector3::new(
            next.x - expected.x,
            next.y - expected.y,
            next.z - expected.z,
        )
        .norm();
        assert!((camera.world_units_per_pixel(expected) - one_pixel).abs() < 1e-6);
        let hit = ray.plane_hit(expected, normal);
        assert!(hit.valid && hit.distance >= 4.0);
        assert!((hit.position.x - expected.x).abs() < 0.0001);
        assert!((hit.position.y - expected.y).abs() < 0.0001);
        assert!((hit.position.z - expected.z).abs() < 0.0001);
        let before_near = camera
            .unproject(pixel, 0.2)
            .ok_or("unprojection before near clip")?;
        assert_eq!(camera.world_units_per_pixel(before_near), 0.0);
        assert!(!ray.plane_hit(before_near, normal).valid);
        assert!(!ray.plane_hit(expected, Vector3D::default()).valid);
        let tangent = Vector3D::new(ray.direction.y, -ray.direction.x, 0.0);
        assert!(!ray.plane_hit(expected, tangent).valid);
        assert!(
            camera
                .view_ray(Point2D::new(Length(-1.0), Length(62.0)))
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn preview_camera_orbit_pan_and_dolly_share_the_selected_pivot() -> Result<(), &'static str> {
        let camera = SceneCamera::new(20.0, 14.0, 8.0, [420.0, 220.0]).ok_or("camera")?;
        let center = Point3D::new(2.8, 1.1, -0.9);
        let bounds =
            crate::Bounds3D::new(Point3D::new(1.8, 0.1, -1.9), Point3D::new(3.8, 2.1, 0.1));
        let base = camera.fit_named_lens(bounds, 1.18).ok_or("frame")?;
        let mut navigation = PreviewCameraNavigation::default();
        assert!(navigation.nudge([80.0, -35.0], [0.0, 0.0], 0.0));
        let orbited = base.navigate_preview(center, navigation).ok_or("orbit")?;
        assert_ne!(orbited.forward, base.forward);
        assert!((orbited.project(center).point.x.0 - 210.0).abs() < 0.001);
        let edge = Point3D::new(3.5, 1.1, -0.9);
        let span = |camera: SceneCamera| {
            (camera.project(edge).point.x.0 - camera.project(center).point.x.0).abs()
        };
        assert!(navigation.nudge([0.0, 0.0], [0.0, 0.0], -100.0));
        let zoomed = base.navigate_preview(center, navigation).ok_or("dolly")?;
        assert!(span(zoomed) > span(orbited) * 1.3);
        assert!(navigation.nudge([0.0, 0.0], [29.0, -16.0], 0.0));
        let panned = base.navigate_preview(center, navigation).ok_or("pan")?;
        let projected = panned.project(center).point;
        assert!((projected.x.0 - 239.0).abs() < 0.001, "{projected:?}");
        assert!((projected.y.0 - 94.0).abs() < 0.001, "{projected:?}");
        let before = navigation;
        assert!(!navigation.nudge([f64::NAN, 0.0], [0.0, 0.0], 0.0));
        assert_eq!(navigation, before);
        Ok(())
    }

    #[test]
    fn named_lenses_frame_a_box_in_both_aspect_ratios() -> Result<(), &'static str> {
        let shifted = SceneCameraSettings::from_record(
            "frustum",
            40.0,
            2.0,
            0.5,
            120.0,
            [Some(-0.22), Some(0.44), Some(-0.24), Some(0.29)],
            None,
        )
        .ok_or("off-axis lens")?;
        let ortho = SceneCameraSettings::from_record(
            "orthographic",
            45.0,
            2.5,
            0.5,
            120.0,
            [Some(-1.0), None, None, Some(1.8)],
            None,
        )
        .ok_or("orthographic lens")?
        .with_clip_normal(Some(Vector3D::new(0.04, 0.03, -1.0)))
        .ok_or("oblique depth")?;
        let custom = SceneCameraSettings::custom(
            [
                [1.2, 0.14, 0.2, 0.0],
                [0.05, 1.6, 0.1, 0.0],
                [0.08, 0.02, -1.0, -0.2],
                [0.08, 0.02, -1.0, 0.0],
            ],
            "webgpu",
        )
        .ok_or("custom lens")?
        .with_reverse_depth(true);
        let min = Point3D::new(-3125.0, -11.0, 52.0);
        let max = Point3D::new(-3115.0, -5.0, 56.0);
        let bounds = crate::Bounds3D::new(min, max);
        for settings in [shifted, ortho, custom] {
            for viewport in [[168.0, 310.0], [640.0, 240.0]] {
                let node = CameraNode {
                    eye: Vector3::new(0.0, 0.0, 6.0),
                    rotation: UnitQuaternion::from_euler_angles(0.17, -0.38, 0.25),
                    settings,
                    lod_bias: 1.25,
                    layers: 3,
                };
                let authored = SceneCamera::from_node(&node, viewport).ok_or("camera")?;
                let fitted = authored.fit_named_lens(bounds, 1.2).ok_or("camera fit")?;
                assert_eq!(fitted.forward, authored.forward);
                assert_eq!(fitted.up, authored.up);
                assert_eq!(fitted.reverse_depth(), authored.reverse_depth());
                assert_eq!(fitted.content_rect(), authored.content_rect());
                assert_eq!(fitted.layers, authored.layers);
                let center = fitted.project(bounds.center());
                assert!(center.inside);
                assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 0.03);
                assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 0.03);
                for x in [min.x, max.x] {
                    for y in [min.y, max.y] {
                        for z in [min.z, max.z] {
                            let corner = fitted.project(Point3D::new(x, y, z));
                            assert!(corner.inside, "{corner:?}");
                            let [xp, yp] = [corner.point.x.0, corner.point.y.0];
                            assert!((xp - viewport[0] * 0.5).abs() < viewport[0] * 0.46);
                            assert!((yp - viewport[1] * 0.5).abs() < viewport[1] * 0.46);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn panel_pixels_remain_linear_through_a_skewed_projective_lens() -> Result<(), &'static str> {
        let projection = SceneCameraSettings::custom(
            [
                [1.2, 0.14, 0.2, 0.0],
                [0.05, 1.6, 0.1, 0.0],
                [0.08, 0.02, -1.0, -0.2],
                [0.08, 0.02, -1.0, 0.0],
            ],
            "webgpu",
        )
        .ok_or("custom lens")?;
        let node = CameraNode {
            eye: Vector3::new(0.0, 0.0, 6.0),
            rotation: UnitQuaternion::identity(),
            settings: projection,
            lod_bias: 1.0,
            layers: 1,
        };
        let camera = SceneCamera::from_node(&node, [560.0, 320.0])
            .ok_or("view")?
            .with_clip_viewport([0.1, 0.15, 0.8, 0.9]);
        let anchor = Vector3::new(0.3, 0.1, 0.0);
        let [right, down] = camera.panel_pixel_axes(anchor).ok_or("panel axes")?;
        let project = |p: Vector3<f32>| {
            camera
                .project(Point3D::new(p.x.into(), p.y.into(), p.z.into()))
                .point
        };
        let center = project(anchor);
        for [x, y] in [[-43.0, -21.0], [43.0, -21.0], [-43.0, 21.0], [43.0, 21.0]] {
            let corner = project(anchor + right * x + down * y);
            assert!((corner.x.0 - center.x.0 - f64::from(x)).abs() < 0.001);
            assert!((corner.y.0 - center.y.0 - f64::from(y)).abs() < 0.001);
        }
        Ok(())
    }

    #[test]
    fn fitted_camera_contains_translated_bounds_in_portrait_and_landscape() {
        let min = Point3D::new(3000.0, -100.0, -140.0);
        let max = Point3D::new(3400.0, 100.0, 190.0);
        let bounds = crate::Bounds3D::new(min, max);
        for viewport in [[180.0, 620.0], [600.0, 200.0]] {
            let camera =
                SceneCamera::fitted(bounds, 31.0, -23.0, 1.15, viewport).expect("finite fit");
            for x in [min.x, max.x] {
                for y in [min.y, max.y] {
                    for z in [min.z, max.z] {
                        let p = camera.project(Point3D::new(x, y, z));
                        assert!(p.inside && p.depth > 0.0, "{p:?}");
                    }
                }
            }
            let center = camera.project(bounds.center());
            assert!(center.inside);
            assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 0.01);
            assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 0.01);
        }
        assert!(
            SceneCamera::fitted(crate::Bounds3D::default(), 0.0, 0.0, 1.0, [100.0, 100.0])
                .is_none()
        );
    }

    #[test]
    fn reversed_inverse_keeps_distant_receivers_still_across_subpixel_samples() {
        let perspective = |far| SceneCameraSettings::perspective(0.62, None, 0.01, far).unwrap();
        for lens in [
            perspective(Some(1000.)),
            perspective(None),
            SceneCameraSettings::orthographic(7., 4., 0.01, 1000.).unwrap(),
        ] {
            for reversed in [false, true] {
                let node = CameraNode {
                    eye: Vector3::new(0.17, 1.57, 3.90),
                    rotation: UnitQuaternion::from_euler_angles(-0.043, 0.031, 0.),
                    settings: lens.with_reverse_depth(reversed),
                    lod_bias: 1.,
                    layers: 1,
                };
                let camera = SceneCamera::from_node(&node, [2560., 1440.]).unwrap();
                let wall = camera.eye + camera.forward * 32. + camera.right * 3. + camera.up;
                let sample = |dx: f32| {
                    let c = camera.with_clip_offset([dx / 2560., dx / 1440.]);
                    let forward =
                        Matrix4::from_row_slice(c.clip_rows().as_flattened()).cast::<f64>();
                    let p = forward * Vector4::new(wall.x, wall.y, wall.z, 1.).cast::<f64>();
                    let ndc = (p.xyz() / p.w).cast::<f32>();
                    let inverse = Matrix4::from_row_slice(
                        c.inverse_reversed_clip_rows().unwrap().as_flattened(),
                    );
                    let at = |z| inverse * Vector4::new(ndc.x, ndc.y, z, 1.);
                    let pos = at(if reversed { ndc.z } else { 1. - ndc.z });
                    let near = at(1.);
                    let far = at(0.);
                    let direction = (far.xyz() - near.xyz() * (far.w / near.w)).normalize();
                    (pos.xyz() / pos.w, direction)
                };
                let (a, d) = sample(-0.5);
                let (b, e) = sample(0.5);
                // Forward Z is quantized in the depth buffer, so the two
                // world points may share a small but constant offset.
                assert!((a - wall).norm() < 0.005, "{a:?} vs {wall:?}");
                assert!((a - b).norm() < 0.00005, "{a:?} vs {b:?}");
                assert!((d - e).norm() < 1e-6 && d.dot(&camera.forward) > 0.99);
            }
        }
    }

    #[test]
    fn reverse_depth_keeps_distant_values_separate_and_preserves_infinite_matrix_rows() {
        let settings = SceneCameraSettings::from_record(
            "perspective",
            45.0,
            10.0,
            0.001,
            100_000.0,
            [None; 4],
            None,
        )
        .expect("valid perspective");
        let mut node = CameraNode {
            eye: Vector3::new(0.0, 0.0, 100.0),
            rotation: UnitQuaternion::identity(),
            settings,
            lod_bias: 1.0,
            layers: 1,
        };
        let viewport = [432.0, 252.0];
        let values = |camera: SceneCamera| {
            [0.0, 0.02].map(|z| {
                let clip = camera.clip_position([0.0, 0.0, z]);
                clip[2] / clip[3]
            })
        };
        let [far, near] = values(SceneCamera::from_node(&node, viewport).expect("valid viewport"));
        assert_eq!(far, near);
        node.settings = settings.with_reverse_depth(true);
        let reversed = SceneCamera::from_node(&node, viewport).expect("valid reversed viewport");
        let [far, near] = values(reversed);
        assert!(near > far);
        assert_eq!(reversed.depth_clear(), 0.0);

        node.settings = SceneCameraSettings::custom(
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 0.001],
                [0.0, 0.0, -1.0, 0.0],
            ],
            "webgpu",
        )
        .expect("infinite reversed matrix")
        .with_reverse_depth(true);
        let custom = SceneCamera::from_node(&node, viewport).expect("valid custom viewport");
        assert!(custom.depth_limits()[1].is_infinite());
        let [far, near] = values(custom);
        assert!(near > far);
    }

    #[test]
    fn camera_matrix_cache_reuses_depth_aliases_and_bounds_live_matrix_edits() {
        let cache = CameraMatrixCache::new();
        let matrix = [
            [1.4, 0.2, 0.0, 0.0],
            [0.0, 1.6, 0.0, 0.0],
            [0.0, 0.0, -1.25, -1.25],
            [0.0, 0.0, -1.0, 0.0],
        ];
        let original = cache.get(matrix, "").expect("valid camera");
        assert_eq!(cache.get(matrix, "webgpu"), Some(original));
        assert_eq!(cache.0.borrow().len(), 1);
        assert_ne!(cache.get(matrix, "opengl"), Some(original));
        assert_eq!(cache.0.borrow().len(), 2);
        let mut invalid = matrix;
        invalid[0][0] = f64::NAN;
        assert!(cache.get(invalid, "webgpu").is_none());
        assert!(cache.get(invalid, "webgpu").is_none());
        assert_eq!(cache.0.borrow().len(), 3);
        for step in 1..=MATRIX_CACHE_CAPACITY + 1 {
            let mut edited = matrix;
            edited[0][1] += step as f64 * 0.0025;
            assert!(cache.get(edited, "webgpu").is_some());
        }
        assert_eq!(cache.0.borrow().len(), MATRIX_CACHE_CAPACITY);
        assert_eq!(cache.get(matrix, "webgpu"), Some(original));
    }

    #[test]
    fn a_custom_camera_round_trips_homogeneous_projection_through_pose_and_capture_rect() {
        let source = [
            [1.44, 0.35, 0.06, 0.12],
            [0.12, 1.6, -0.02, 0.08],
            [0.01, -0.02, -1.25, -1.25],
            [0.045, -0.035, -1.0, 0.0],
        ];
        let reference = Matrix4::from_row_slice(source.as_flattened());
        let point = Vector3::new(0.9_f32, 0.5, 3.0);
        let expected = reference
            * Vector4::new(
                f64::from(point.x),
                f64::from(point.y),
                -f64::from(point.z),
                1.0,
            );
        let viewport = [432.0, 272.0];
        let rect = [0.1, 0.2, 0.8, 0.9];
        for (reverse, gl, scale) in [
            (false, false, 1.0),
            (true, false, 1.0),
            (false, true, 1e-140),
            (true, true, 1e140),
        ] {
            let mut rows = source.map(|row| row.map(|value| value * scale));
            if reverse {
                rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
            }
            if gl {
                rows[2] = std::array::from_fn(|i| 2.0 * rows[2][i] - rows[3][i]);
            }
            let settings = SceneCameraSettings::custom(rows, if gl { "opengl" } else { "webgpu" })
                .expect("valid matrix");
            let node = CameraNode {
                eye: Vector3::new(3.0, -2.0, 8.0),
                rotation: UnitQuaternion::from_euler_angles(0.15, -0.23, 0.12),
                settings,
                lod_bias: 1.0,
                layers: 1,
            };
            let camera = SceneCamera::from_node(&node, viewport).expect("valid viewport");
            let world = camera.eye + camera.world_vector(point);
            let [x, y, z] = <[f32; 3]>::from(world).map(f64::from);
            let world_point = Point3D::new(x, y, z);
            let base = camera.project(world_point);
            assert!(base.valid && base.inside);
            assert!(
                (base.point.x.0 - viewport[0] * (0.5 + 0.5 * expected.x / expected.w)).abs() < 1e-3
            );
            assert!(
                (base.point.y.0 - viewport[1] * (0.5 - 0.5 * expected.y / expected.w)).abs() < 1e-3
            );
            let clipped = camera.with_clip_viewport(rect);
            let projected = clipped.project(world_point);
            let [left, top, right, bottom] = rect.map(f64::from);
            assert!(
                (projected.point.x.0 - (left * viewport[0] + (right - left) * base.point.x.0))
                    .abs()
                    < 1e-3
            );
            assert!(
                (projected.point.y.0 - (top * viewport[1] + (bottom - top) * base.point.y.0)).abs()
                    < 1e-3
            );
            let restored = clipped
                .unproject(projected.point, projected.depth)
                .expect("invertible ray");
            assert!(
                (restored.x - x)
                    .abs()
                    .max((restored.y - y).abs())
                    .max((restored.z - z).abs())
                    < 1e-4
            );
            let (ray, start, end) = clipped.pointer_ray(projected.point).expect("viewport ray");
            let delta = world - ray.origin();
            assert!(delta.cross(&ray.direction).norm() < 1e-4);
            assert!((start..=end).contains(&delta.dot(&ray.direction)));
            let actual = clipped.clip_position(world.into());
            assert!((f64::from(actual[2] / actual[3]) - expected.z / expected.w).abs() < 1e-5);
        }
        assert!(SceneCameraSettings::custom([[0.0; 4]; 4], "webgpu").is_none());
        let mut behind = source;
        behind[3] = [0.0, 0.0, 1.0, 0.0];
        assert!(SceneCameraSettings::custom(behind, "webgpu").is_none());
    }

    #[test]
    fn planar_reflection_keeps_mirror_coordinates_and_reverses_camera_winding() {
        let viewer = SceneCamera::new(11.0, 12.0, 6.0, [496.0, 268.0]).expect("viewer");
        let mirror = viewer
            .reflected((Vector3::zeros(), Vector3::z(), 0.001))
            .expect("reflected camera");
        assert!(!viewer.reverses_winding());
        assert!(mirror.reverses_winding());
        assert!(viewer.eye_position()[2] > 0.0 && mirror.eye_position()[2] < 0.0);
        assert_eq!(mirror.sections().cap_color(0), Some(crate::Color(0)));
        let on_plane = Point3D::new(0.8, -0.55, 0.0);
        let original = viewer.project(on_plane).point;
        let captured = mirror.project(on_plane).point;
        assert!((original.x.0 - captured.x.0).abs() < 1e-5);
        assert!((original.y.0 - captured.y.0).abs() < 1e-5);
        assert!(mirror.project(Point3D::new(0.0, 0.0, 0.5)).inside);
        assert!(!mirror.project(Point3D::new(0.0, 0.0, -0.5)).inside);
    }

    #[test]
    fn oblique_depth_planes_clip_the_same_world_points_as_projection_and_rays() {
        let tilt = Vector3D::new(0.5, 0.0, -1.0);
        for kind in ["orthographic", "perspective"] {
            let settings =
                SceneCameraSettings::from_record(kind, 45.0, 5.0, 7.5, 12.0, [None; 4], Some(8.0))
                    .and_then(|settings| settings.with_clip_normal(Some(tilt)))
                    .expect("valid oblique camera");
            let node = CameraNode {
                eye: Vector3::new(0.0, 0.0, 8.0),
                rotation: UnitQuaternion::identity(),
                settings,
                lod_bias: 1.0,
                layers: 1,
            };
            let camera = SceneCamera::from_node(&node, [432.0, 252.0]).expect("valid viewport");
            let [start, end] = camera.depth_limits();
            assert!(start < 7.5 && end > 12.0);
            let inverse = Matrix4::from_row_slice(
                camera
                    .inverse_clip_rows()
                    .expect("invertible projection")
                    .as_flattened(),
            );
            for ([x, z], inside) in [
                ([-2.0, 0.0], false),
                ([2.0, 0.0], true),
                ([-2.0, -3.8], true),
                ([2.0, -3.8], false),
            ] {
                let point = Point3D::new(x, 0.0, z);
                let projected = camera.project(point);
                assert!(projected.valid);
                assert_eq!(projected.inside, inside);
                let (ray, near, far) = camera.pointer_ray(projected.point).expect("valid ray");
                let world = Vector3::new(x as f32, 0.0, z as f32);
                let distance = (world - ray.origin()).dot(&ray.direction);
                assert_eq!((near..=far).contains(&distance), inside);
                let clip = camera.clip_position(world.into());
                let restored = inverse * nalgebra::Vector4::from(clip);
                assert!((restored.xyz() / restored.w - world).norm() < 1e-4);
            }
        }
    }

    #[test]
    fn partial_orthographic_edges_use_the_resolved_vertical_span_on_resize() {
        let settings = SceneCameraSettings::from_record(
            "orthographic",
            45.0,
            10.0,
            0.1,
            100.0,
            [Some(-2.0), None, Some(-1.0), Some(3.0)],
            None,
        )
        .expect("valid authored bounds");
        let node = CameraNode {
            eye: Vector3::new(0.0, 0.0, 8.0),
            rotation: UnitQuaternion::identity(),
            settings,
            lod_bias: 1.0,
            layers: 1,
        };
        for (viewport, [center_x, right]) in
            [([400.0, 200.0], [1.0, 4.0]), ([200.0, 200.0], [0.0, 2.0])]
        {
            let camera = SceneCamera::from_node(&node, viewport).expect("valid viewport");
            let center = camera.project(Point3D::new(center_x, 1.0, 0.0));
            assert!(center.inside);
            assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 1e-4);
            assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 1e-4);
            let edge = camera.project(Point3D::new(right, 1.0, 0.0));
            assert!((edge.point.x.0 - viewport[0]).abs() < 1e-4);
            let ray = camera
                .pointer_ray(center.point)
                .expect("center defines a parallel ray");
            assert!((f64::from(ray.0.origin().x) - center_x).abs() < 1e-5);
            assert_eq!(ray.0.direction, -Vector3::z());
        }
    }
}
