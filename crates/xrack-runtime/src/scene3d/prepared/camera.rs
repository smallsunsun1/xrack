use crate::Vector3D;
use nalgebra::{UnitQuaternion, Vector3};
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
/// Projection settings authored on a scene camera node.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCameraSettings {
    pub(in crate::scene3d) projection: Projection,
    pub(in crate::scene3d) aspect: Option<f64>,
    pub(in crate::scene3d) near: f32,
    pub(in crate::scene3d) far: f32,
    pub(in crate::scene3d) depth_tilt: [f32; 2],
    pub(in crate::scene3d) reverse_depth: bool,
    pub(in crate::scene3d) frustum_culling: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene3d) enum Projection {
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

impl SceneCameraSettings {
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraNode {
    pub eye: Vector3<f32>,
    pub rotation: UnitQuaternion<f32>,
    pub settings: SceneCameraSettings,
    pub lod_bias: f64,
    pub layers: u64,
}
