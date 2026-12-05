//! Affine transforms in three-dimensional scene units.

use nalgebra::{Matrix3, Vector3};

use super::{Point3D, Quaternion3D, Vector3D};

/// A 3D affine map. The linear columns preserve signed scale and shear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    linear: Matrix3<f64>,
    offset: Vector3<f64>,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform3D {
    pub const IDENTITY: Self =
        Self::from_coefficients([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

    /// Linear columns X, Y, and Z, followed by the origin.
    pub const fn from_coefficients([a, b, c, d, e, f, g, h, i, x, y, z]: [f64; 12]) -> Self {
        Self {
            linear: Matrix3::new(a, d, g, b, e, h, c, f, i),
            offset: Vector3::new(x, y, z),
        }
    }

    pub fn coefficients(self) -> [f64; 12] {
        let c = self.linear.as_slice();
        [
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            c[5],
            c[6],
            c[7],
            c[8],
            self.offset.x,
            self.offset.y,
            self.offset.z,
        ]
    }

    pub fn from_basis(origin: Point3D, x: Vector3D, y: Vector3D, z: Vector3D) -> Self {
        Self {
            linear: Matrix3::from_columns(&[vector(x), vector(y), vector(z)]),
            offset: Vector3::new(origin.x, origin.y, origin.z),
        }
    }

    /// Apply scale, then orientation, then translation.
    pub fn from_trs(origin: Point3D, orientation: Quaternion3D, scale: Vector3D) -> Self {
        Self::from_basis(
            origin,
            orientation.rotate(Vector3D::new(scale.x, 0.0, 0.0)),
            orientation.rotate(Vector3D::new(0.0, scale.y, 0.0)),
            orientation.rotate(Vector3D::new(0.0, 0.0, scale.z)),
        )
    }

    pub fn origin(self) -> Point3D {
        point(self.offset)
    }

    pub fn basis_x(self) -> Vector3D {
        displacement(self.linear.column(0).into_owned())
    }

    pub fn basis_y(self) -> Vector3D {
        displacement(self.linear.column(1).into_owned())
    }

    pub fn basis_z(self) -> Vector3D {
        displacement(self.linear.column(2).into_owned())
    }

    /// Apply this map, then apply `next`.
    pub fn then(self, next: Self) -> Self {
        if self == Self::IDENTITY {
            return next;
        }
        if next == Self::IDENTITY {
            return self;
        }
        Self {
            linear: next.linear * self.linear,
            offset: next.linear * self.offset + next.offset,
        }
    }

    pub fn determinant(self) -> f64 {
        self.linear.determinant()
    }

    fn inverse_linear(self) -> Option<Matrix3<f64>> {
        // Equilibrate rows by powers of two before computing cofactors.
        // This avoids overflow in anisotropic maps without rounding normal coefficients.
        let mut linear = self.linear;
        let mut factors = [1.0; 3];
        for (axis, factor) in factors.iter_mut().enumerate() {
            let magnitude = linear.row(axis).amax();
            if magnitude == 0.0 || !magnitude.is_finite() {
                return None;
            }
            let exponent = magnitude.max(f64::MIN_POSITIVE).to_bits() & f64::INFINITY.to_bits();
            *factor = f64::from_bits(exponent);
            linear.row_mut(axis).unscale_mut(*factor);
        }
        let mut inverse = linear.try_inverse()?;
        for (axis, factor) in factors.into_iter().enumerate() {
            inverse.column_mut(axis).unscale_mut(factor);
        }
        inverse
            .iter()
            .all(|value| value.is_finite())
            .then_some(inverse)
    }

    pub fn inverse(self) -> Option<Self> {
        let linear = self.inverse_linear()?;
        let offset = -linear * self.offset;
        offset
            .iter()
            .all(|value| value.is_finite())
            .then_some(Self { linear, offset })
    }

    pub fn is_invertible(self) -> bool {
        self.inverse().is_some()
    }

    pub fn map_point(self, input: Point3D) -> Point3D {
        point(self.linear * Vector3::new(input.x, input.y, input.z) + self.offset)
    }

    pub fn map_vector(self, input: Vector3D) -> Vector3D {
        displacement(self.linear * vector(input))
    }

    /// Transform a nonzero normal by the inverse transpose and normalize it.
    pub fn map_normal(self, input: Vector3D) -> Option<Vector3D> {
        let normal = displacement(self.inverse_linear()?.transpose() * vector(input)).normalized();
        (normal != Vector3D::default()).then_some(normal)
    }

    pub(super) fn unmap_point(self, input: Point3D) -> Option<Point3D> {
        // Subtract the origin before the multiply to avoid cancelling large translations.
        let result =
            self.inverse_linear()? * (Vector3::new(input.x, input.y, input.z) - self.offset);
        result
            .iter()
            .all(|value| value.is_finite())
            .then(|| point(result))
    }

    pub(super) fn unmap_vector(self, input: Vector3D) -> Option<Vector3D> {
        let result = self.inverse_linear()? * vector(input);
        result
            .iter()
            .all(|value| value.is_finite())
            .then(|| displacement(result))
    }
}

fn vector(value: Vector3D) -> Vector3<f64> {
    Vector3::new(value.x, value.y, value.z)
}

fn point(value: Vector3<f64>) -> Point3D {
    Point3D::new(value.x, value.y, value.z)
}

fn displacement(value: Vector3<f64>) -> Vector3D {
    Vector3D::new(value.x, value.y, value.z)
}
