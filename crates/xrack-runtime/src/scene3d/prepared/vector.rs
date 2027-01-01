use nalgebra::Vector3;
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

    pub(in crate::scene3d) fn ray_direction(self) -> Option<[f32; 3]> {
        let direction = [self.x, self.y, self.z];
        if !direction.into_iter().all(f64::is_finite) {
            return None;
        }
        let scale = direction.into_iter().map(f64::abs).fold(0.0, f64::max);
        (scale > 0.0).then(|| direction.map(|value| (value / scale) as f32))
    }
}
