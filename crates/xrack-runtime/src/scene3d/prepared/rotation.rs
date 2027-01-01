//! Unit quaternions for authored 3D rotations and interpolation.

use crate::{Point3D, Vector3D};
use nalgebra::{Matrix3, Quaternion, Rotation3, Unit, UnitQuaternion, Vector3};
/// Extract rotation and signed scale from a basis without shear.
pub(crate) fn decompose_rotation_scale(
    basis: Matrix3<f32>,
) -> Option<(UnitQuaternion<f32>, [f32; 3])> {
    // glTF uses a signed first scale axis when decomposing a reflection.
    let mut scale = std::array::from_fn(|axis| basis.column(axis).norm());
    if scale
        .iter()
        .any(|value| !value.is_finite() || value.abs() <= 1e-8)
    {
        return None;
    }
    if basis.determinant() < 0.0 {
        scale[0] = -scale[0];
    }
    let normalized = Matrix3::from_columns(&std::array::from_fn::<_, 3, _>(|axis| {
        basis.column(axis).into_owned() / scale[axis]
    }));
    // Preserve shear instead of discarding it while converting to TRS.
    if (normalized.transpose() * normalized - Matrix3::identity()).amax() > 1e-4 {
        return None;
    }
    let rotation =
        UnitQuaternion::from_rotation_matrix(&Rotation3::from_matrix_unchecked(normalized));
    Some((rotation, scale))
}

/// A unit rotation in 3D. Components use the (x, y, z, w) convention.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quaternion3D([f64; 4]);

impl Default for Quaternion3D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quaternion3D {
    pub const IDENTITY: Self = Self([0.0, 0.0, 0.0, 1.0]);

    /// Normalize the supplied components. Invalid and zero-length values yield identity.
    pub fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        let values = [x, y, z, w];
        let Some(scale) = normalization_scale(values) else {
            return Self::IDENTITY;
        };
        // A serialized rotation is already unit length. Dividing by the
        // largest component again can move it by one ULP on every reload.
        if scale <= 2.0 && Self::is_unit(values) {
            return Self::canonical(values);
        }
        let [x, y, z, w] = values.map(|value| value / scale);
        let unit = UnitQuaternion::new_normalize(Quaternion::new(w, x, y, z));
        Self::canonical(unit.into_inner().coords.into())
    }

    /// Construct a rotation from a nonzero axis and an angle in degrees.
    pub fn from_axis_angle(axis: Vector3D, degrees: f64) -> Self {
        let values = [axis.x, axis.y, axis.z];
        let Some(scale) = normalization_scale(values) else {
            return Self::IDENTITY;
        };
        if !degrees.is_finite() {
            return Self::IDENTITY;
        }
        let axis = Unit::new_normalize(Vector3::from(values.map(|value| value / scale)));
        Self::from_unit(UnitQuaternion::from_axis_angle(
            &axis,
            degrees.rem_euclid(360.0).to_radians(),
        ))
    }

    /// Use the scene's X, Y, Z Euler convention, in degrees.
    pub fn from_euler(angles: Vector3D) -> Self {
        let values = [angles.x, angles.y, angles.z];
        if !values.into_iter().all(f64::is_finite) {
            return Self::IDENTITY;
        }
        let [x, y, z] = values.map(|value| value.rem_euclid(360.0).to_radians());
        Self::from_unit(UnitQuaternion::from_euler_angles(x, y, z))
    }

    /// Point local -Z along `forward` and local +Y toward the projected up direction.
    pub fn look_rotation(forward: Vector3D, up: Vector3D) -> Self {
        look_basis(Vector3::new(forward.x, forward.y, forward.z), up, None)
            .map_or(Self::IDENTITY, Self::from_rotation)
    }

    /// Aim local -Z from one point toward another.
    pub fn look_at(from: Point3D, target: Point3D, up: Vector3D) -> Self {
        look_at_basis(from, target, up, None).map_or(Self::IDENTITY, Self::from_rotation)
    }

    fn from_rotation(rotation: Rotation3<f64>) -> Self {
        Self::from_unit(UnitQuaternion::from_rotation_matrix(&rotation))
    }

    /// Apply this rotation, then the next one.
    pub fn then(self, next: Self) -> Self {
        if self == Self::IDENTITY {
            return next;
        }
        if next == Self::IDENTITY {
            return self;
        }
        Self::from_unit(next.unit() * self.unit())
    }

    pub fn inverse(self) -> Self {
        Self::from_unit(self.unit().inverse())
    }

    /// Interpolate along the shortest arc, clamped to the endpoints.
    pub fn slerp(self, next: Self, progress: f64) -> Self {
        if progress <= 0.0 || progress.is_nan() || self == next {
            return self;
        }
        if progress >= 1.0 {
            return next;
        }
        let first = self.unit();
        let mut second = next.unit();
        if first.coords.dot(&second.coords) < 0.0 {
            second = UnitQuaternion::new_unchecked(-second.into_inner());
        }
        Self::from_unit(
            first
                .try_slerp(&second, progress, 1.0e-12)
                .unwrap_or_else(|| first.nlerp(&second, progress)),
        )
    }

    pub fn rotate(self, vector: Vector3D) -> Vector3D {
        let result = self.unit() * Vector3::new(vector.x, vector.y, vector.z);
        Vector3D::new(result.x, result.y, result.z)
    }

    pub const fn components(self) -> [f64; 4] {
        self.0
    }

    pub const fn x(self) -> f64 {
        self.0[0]
    }

    pub const fn y(self) -> f64 {
        self.0[1]
    }

    pub const fn z(self) -> f64 {
        self.0[2]
    }

    pub const fn w(self) -> f64 {
        self.0[3]
    }

    pub(crate) fn rotation_f32(self) -> Rotation3<f32> {
        self.unit().to_rotation_matrix().cast()
    }

    fn unit(self) -> UnitQuaternion<f64> {
        let [x, y, z, w] = self.0;
        UnitQuaternion::new_unchecked(Quaternion::new(w, x, y, z))
    }

    fn is_unit([x, y, z, w]: [f64; 4]) -> bool {
        (x * x + y * y + z * z + w * w - 1.0).abs() <= 8.0 * f64::EPSILON
    }

    pub(in crate::scene3d) fn from_unit(unit: UnitQuaternion<f64>) -> Self {
        let values = unit.into_inner().coords.into();
        if Self::is_unit(values) {
            Self::canonical(values)
        } else {
            // Bound accumulated drift after a long series of compositions.
            let [x, y, z, w] = values;
            Self::new(x, y, z, w)
        }
    }

    fn canonical([x, y, z, w]: [f64; 4]) -> Self {
        // Antipodal quaternions describe the same rotation. Store one sign.
        let negative = [w, x, y, z]
            .into_iter()
            .find(|value| *value != 0.0)
            .is_some_and(|value| value < 0.0);
        Self([x, y, z, w].map(|value| {
            if value == 0.0 {
                0.0
            } else if negative {
                -value
            } else {
                value
            }
        }))
    }
}

pub(crate) fn look_at_basis(
    from: Point3D,
    target: Point3D,
    up: Vector3D,
    right_hint: Option<Vector3<f64>>,
) -> Option<Rotation3<f64>> {
    let from = Vector3::new(from.x, from.y, from.z);
    let target = Vector3::new(target.x, target.y, target.z);
    let mut direction = target - from;
    if direction.iter().any(|value| !value.is_finite()) {
        let scale = normalization_scale([from.x, from.y, from.z, target.x, target.y, target.z])?;
        direction = target / scale - from / scale;
    }
    look_basis(direction, up, right_hint)
}

fn normalized(vector: Vector3<f64>) -> Option<Vector3<f64>> {
    let scale = normalization_scale([vector.x, vector.y, vector.z])?;
    Some((vector / scale).normalize())
}

fn look_basis(
    direction: Vector3<f64>,
    up: Vector3D,
    right_hint: Option<Vector3<f64>>,
) -> Option<Rotation3<f64>> {
    const MIN_TANGENT: f64 = 1e-7;
    let forward = normalized(direction)?;
    let up = normalized(Vector3::new(up.x, up.y, up.z)).unwrap_or_else(Vector3::y);
    let right = forward
        .cross(&up)
        .try_normalize(MIN_TANGENT)
        .or_else(|| {
            let hint = right_hint?;
            (hint - forward * forward.dot(&hint)).try_normalize(MIN_TANGENT)
        })
        .unwrap_or_else(|| {
            let axis = forward.abs();
            let tangent = if axis.x <= axis.y && axis.x <= axis.z {
                Vector3::x()
            } else if axis.y <= axis.z {
                Vector3::y()
            } else {
                Vector3::z()
            };
            // The least aligned axis has a nonzero cross product.
            forward.cross(&tangent).normalize()
        });
    let up = right.cross(&forward);
    Some(Rotation3::from_matrix_unchecked(Matrix3::from_columns(&[
        right, up, -forward,
    ])))
}

fn normalization_scale<const N: usize>(values: [f64; N]) -> Option<f64> {
    if !values.into_iter().all(f64::is_finite) {
        return None;
    }
    let scale = values.into_iter().map(f64::abs).fold(0.0, f64::max);
    (scale > 0.0).then_some(scale)
}
