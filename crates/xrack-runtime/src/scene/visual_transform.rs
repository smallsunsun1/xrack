use crate::Length;
use nalgebra::{Matrix2, Vector2};

/// A position in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point2D {
    pub x: Length,
    pub y: Length,
}

impl Point2D {
    pub const fn new(x: Length, y: Length) -> Self {
        Self { x, y }
    }
}

/// A displacement in logical pixels. Translation does not affect it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2D {
    pub x: Length,
    pub y: Length,
}

impl Vector2D {
    pub const fn new(x: Length, y: Length) -> Self {
        Self { x, y }
    }
}

/// A logical-pixel affine map. Layout resolves it into its typed spaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    linear: Matrix2<f64>,
    offset: Vector2<f64>,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    pub const IDENTITY: Self = Self::from_coefficients([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// Columns of the linear map, followed by translation in logical pixels.
    pub const fn from_coefficients([a, b, c, d, x, y]: [f64; 6]) -> Self {
        Self {
            linear: Matrix2::new(a, c, b, d),
            offset: Vector2::new(x, y),
        }
    }

    pub fn coefficients(self) -> [f64; 6] {
        [
            self.linear[(0, 0)],
            self.linear[(1, 0)],
            self.linear[(0, 1)],
            self.linear[(1, 1)],
            self.offset.x,
            self.offset.y,
        ]
    }

    pub const fn translation(x: Length, y: Length) -> Self {
        Self::from_coefficients([1.0, 0.0, 0.0, 1.0, x.0, y.0])
    }

    pub const fn scale(x: f64, y: f64) -> Self {
        Self::from_coefficients([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    pub fn rotation(degrees: f64) -> Self {
        let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
        let snap = |axis: f64| if axis.abs() < 1e-12 { 0.0 } else { axis };
        let (sin, cos) = (snap(sin), snap(cos));
        Self::from_coefficients([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Apply this transform, then apply `next`.
    pub fn then(self, next: Self) -> Self {
        if self == Self::IDENTITY {
            return next;
        }
        if next == Self::IDENTITY {
            return self;
        }
        Self {
            linear: next.linear * self.linear,
            offset: map_coordinates(next.linear, self.offset, next.offset),
        }
    }

    pub fn around(self, point: Point2D) -> Self {
        if self == Self::IDENTITY {
            return self;
        }
        Self::translation(Length(-point.x.0), Length(-point.y.0))
            .then(self)
            .then(Self::translation(point.x, point.y))
    }

    pub fn inverse(self) -> Option<Self> {
        let linear = if self.linear.determinant().is_normal() {
            self.linear.try_inverse()?
        } else {
            let magnitude = self.linear.amax();
            if magnitude == 0.0 || !magnitude.is_finite() {
                return None;
            }
            // Scale by a power of two so forming the determinant does not
            // underflow or overflow, without rounding normal coefficients.
            let exponent = magnitude.max(f64::MIN_POSITIVE).to_bits() & f64::INFINITY.to_bits();
            let unit = f64::from_bits(exponent);
            let scaled = self.linear / unit;
            let determinant = scaled.determinant();
            let divisor = determinant * unit;
            if divisor.is_normal() {
                Matrix2::new(
                    scaled[(1, 1)],
                    -scaled[(0, 1)],
                    -scaled[(1, 0)],
                    scaled[(0, 0)],
                ) / divisor
            } else {
                scaled.try_inverse()? / unit
            }
        };
        let inverse = Self {
            linear,
            offset: -map_coordinates(linear, self.offset, Vector2::zeros()),
        };
        inverse
            .coefficients()
            .iter()
            .all(|value| value.is_finite())
            .then_some(inverse)
    }

    pub fn is_nonsingular(self) -> bool {
        if !self.coefficients().into_iter().all(f64::is_finite) {
            return false;
        }
        let [a, b, c, d, _, _] = self.coefficients();
        let determinant = self.linear.determinant();
        determinant.is_normal() || scaled_determinant([a, b, c, d].map(binary_parts)).0 != 0.0
    }

    /// Recover the local unit direction of a displacement even when its
    /// local magnitude is outside the floating-point range.
    pub fn unmap_direction(self, vector: Vector2D) -> Vector2D {
        if let Some(inverse) = self.scaled_linear_inverse() {
            if vector == Vector2D::default() {
                return vector;
            }
            if let Some(direction) = inverse.direction(vector) {
                return direction;
            }
        }
        Vector2D::new(Length(f64::NAN), Length(f64::NAN))
    }

    pub(super) fn scaled_linear_inverse(self) -> Option<ScaledLinearInverse> {
        let [a, b, c, d, _, _] = self.coefficients();
        let coefficients = [a, b, c, d];
        if !coefficients.into_iter().all(f64::is_finite) {
            return None;
        }
        let linear = Self::from_coefficients([a, b, c, d, 0.0, 0.0]);
        if let Some(inverse) = linear.inverse()
            && inverse.linear.amax() <= power_of_two(900)
        {
            return Some(ScaledLinearInverse::Packed(inverse));
        }

        // Keep the inverse and distances in one power-of-two unit. Leaving
        // room for the displacement lets an ordinary on-screen path have a
        // finite metric even if its authored length is greater than f64::MAX.
        let [a, b, c, d] = coefficients.map(binary_parts);
        let determinant = scaled_determinant([a, b, c, d]);
        if determinant.0 == 0.0 {
            return None;
        }
        let adjugate = [d, (-b.0, b.1), (-c.0, c.1), a];
        let largest = adjugate
            .into_iter()
            .filter(|(significand, _)| *significand != 0.0)
            .map(|(_, exponent)| exponent)
            .max()?;
        let shift = (900 + determinant.1 - largest).clamp(-1074, 0);
        Some(ScaledLinearInverse::Split {
            adjugate,
            determinant,
            shift,
        })
    }

    pub fn map_point(self, point: Point2D) -> Point2D {
        if self == Self::IDENTITY {
            return point;
        }
        let mapped = map_coordinates(self.linear, Vector2::new(point.x.0, point.y.0), self.offset);
        Point2D::new(Length(mapped.x), Length(mapped.y))
    }

    pub fn map_vector(self, vector: Vector2D) -> Vector2D {
        if self.linear == Self::IDENTITY.linear {
            return vector;
        }
        let mapped = map_coordinates(
            self.linear,
            Vector2::new(vector.x.0, vector.y.0),
            Vector2::zeros(),
        );
        Vector2D::new(Length(mapped.x), Length(mapped.y))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ScaledLinearInverse {
    Packed(Transform2D),
    Split {
        adjugate: [(f64, i32); 4],
        determinant: (f64, i32),
        shift: i32,
    },
}

impl ScaledLinearInverse {
    pub(super) fn unit(self) -> f64 {
        match self {
            Self::Packed(_) => 1.0,
            Self::Split { shift, .. } => power_of_two(shift),
        }
    }

    pub(super) fn map_vector(self, vector: Vector2D) -> Vector2D {
        match self {
            Self::Packed(inverse) => inverse.map_vector(vector),
            Self::Split {
                adjugate,
                determinant: (divisor, exponent),
                shift,
            } => {
                if !vector.x.0.is_finite() || !vector.y.0.is_finite() {
                    return Vector2D::new(Length(f64::NAN), Length(f64::NAN));
                }
                let [x, y] = inverse_numerators(adjugate, vector).map(|(value, power)| {
                    value_with_exponent(value / divisor, power - exponent + shift)
                });
                Vector2D::new(Length(x), Length(y))
            }
        }
    }

    pub(super) fn direction(self, vector: Vector2D) -> Option<Vector2D> {
        if !vector.x.0.is_finite() || !vector.y.0.is_finite() {
            return None;
        }
        let (parts, sign) = match self {
            Self::Packed(inverse) => {
                let mapped = inverse.map_vector(vector);
                let length = mapped.x.0.hypot(mapped.y.0);
                if length.is_normal() {
                    return Some(Vector2D::new(
                        Length(mapped.x.0 / length),
                        Length(mapped.y.0 / length),
                    ));
                }
                let [a, b, c, d, _, _] = inverse.coefficients();
                (
                    inverse_numerators([a, b, c, d].map(binary_parts), vector),
                    1.0,
                )
            }
            Self::Split {
                adjugate,
                determinant,
                ..
            } => (inverse_numerators(adjugate, vector), determinant.0),
        };
        let exponent = parts
            .into_iter()
            .filter(|(value, _)| *value != 0.0)
            .map(|(_, power)| power)
            .max()?;
        let [x, y] = parts.map(|(value, power)| value_with_exponent(value, power - exponent));
        let length = x.hypot(y).copysign(sign);
        Some(Vector2D::new(Length(x / length), Length(y / length)))
    }
}

fn inverse_numerators(adjugate: [(f64, i32); 4], vector: Vector2D) -> [(f64, i32); 2] {
    let [a, b, c, d] = adjugate;
    let x = binary_parts(vector.x.0);
    let y = binary_parts(vector.y.0);
    [
        scaled_product_sum(a, x, c, y),
        scaled_product_sum(b, x, d, y),
    ]
}

fn value_with_exponent(value: f64, exponent: i32) -> f64 {
    if value == 0.0 {
        return value;
    }
    let unit_exponent = exponent.clamp(-1022, 1023);
    (value * power_of_two(exponent - unit_exponent)) * power_of_two(unit_exponent)
}

fn power_of_two(exponent: i32) -> f64 {
    match exponent {
        ..=-1075 => 0.0,
        -1074..=-1023 => f64::from_bits(1 << (exponent + 1074)),
        -1022..=1023 => f64::from_bits(((exponent + 1023) as u64) << 52),
        _ => f64::INFINITY,
    }
}

fn binary_parts(value: f64) -> (f64, i32) {
    if value == 0.0 {
        return (value, 0);
    }
    let (normal, shift) = if value.is_subnormal() {
        (value * power_of_two(52), 52)
    } else {
        (value, 0)
    };
    let exponent = ((normal.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    (normal / power_of_two(exponent), exponent - shift)
}

fn scaled_determinant([a, b, c, d]: [(f64, i32); 4]) -> (f64, i32) {
    scaled_product_sum(a, d, (-b.0, b.1), c)
}

fn scaled_product_sum(
    (a, a_exp): (f64, i32),
    (d, d_exp): (f64, i32),
    (b, b_exp): (f64, i32),
    (c, c_exp): (f64, i32),
) -> (f64, i32) {
    // Balance the two products, not the matrix coefficients. This preserves
    // the determinant when the entries are on very different scales.
    let left = (a != 0.0 && d != 0.0).then_some(a_exp + d_exp);
    let right = (b != 0.0 && c != 0.0).then_some(b_exp + c_exp);
    let Some(exponent) = left.max(right) else {
        return (0.0, 0);
    };
    let d = left.map_or(0.0, |power| d * power_of_two(power - exponent));
    let c = right.map_or(0.0, |power| c * power_of_two(power - exponent));
    let product = b * c;
    let sum = a.mul_add(d, product) + b.mul_add(c, -product);
    let (significand, shift) = binary_parts(sum);
    (significand, exponent + shift)
}

fn map_coordinates(
    linear: Matrix2<f64>,
    point: Vector2<f64>,
    offset: Vector2<f64>,
) -> Vector2<f64> {
    Vector2::new(
        affine_coordinate(linear[(0, 0)], point.x, linear[(0, 1)], point.y, offset.x),
        affine_coordinate(linear[(1, 0)], point.x, linear[(1, 1)], point.y, offset.y),
    )
}

fn affine_coordinate(a: f64, x: f64, b: f64, y: f64, offset: f64) -> f64 {
    if b == 0.0 && y.is_finite() {
        return a.mul_add(x, offset);
    }
    if a == 0.0 && x.is_finite() {
        return b.mul_add(y, offset);
    }

    // A small mapped coordinate can be the difference of large terms.
    // Keep the error of the second product and sum through that cancellation.
    let product = b * y;
    let sum = product + offset;
    if !sum.is_finite() {
        return (a * x + product) + offset;
    }
    let sum_error = if product.abs() >= offset.abs() {
        (product - sum) + offset
    } else {
        (offset - sum) + product
    };
    a.mul_add(x, sum) + (b.mul_add(y, -product) + sum_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_inverse_handles_extreme_finite_scales() {
        let position = Point2D::new(Length(2.0), Length(-3.0));
        for scale in [1e-300, 1e-200, 1e-160, 1.0, 1e160, 1e300] {
            let transform = Transform2D::from_coefficients([
                0.0,
                scale,
                scale * 0.5,
                0.0,
                6.0 * scale,
                -2.0 * scale,
            ]);
            let inverse = transform.inverse().expect("finite inverse");
            let actual = inverse.map_point(transform.map_point(position));
            assert!((actual.x.0 - position.x.0).abs() < 1e-12, "{scale}");
            assert!((actual.y.0 - position.y.0).abs() < 1e-12, "{scale}");
        }
    }

    #[test]
    fn affine_inverse_rejects_singular_and_unrepresentable_matrices() {
        for coefficients in [
            [1e200, 1e200, 1e200, 1e200, 0.0, 0.0],
            [1e-200, 1e-200, 1e-200, 1e-200, 0.0, 0.0],
            [0.0; 6],
            [1e-309, 0.0, 0.0, 1e-309, 0.0, 0.0],
            [1e-200, 0.0, 0.0, 1e-200, 1e200, 0.0],
        ] {
            assert!(
                Transform2D::from_coefficients(coefficients)
                    .inverse()
                    .is_none()
            );
        }
    }

    #[test]
    fn affine_unmaps_directions_without_a_representable_inverse_matrix() {
        let transforms = [
            Transform2D::from_coefficients([1e-309, 0.0, 0.0, 1e307, 1e308, 1e308]),
            Transform2D::from_coefficients([0.0, -1e-309, 1e307, 0.0, 1e308, 1e308]),
            Transform2D::from_coefficients([1e-309, 2e-309, -0.5, 1.0, 0.0, 0.0]),
        ];
        for transform in transforms {
            assert!(transform.is_nonsingular());
            assert!(transform.inverse().is_none());
            for (local, expected) in [
                (
                    Vector2D::new(Length(8e307), Length(3.0)),
                    Vector2D::new(Length(1.0), Length(0.0)),
                ),
                (
                    Vector2D::new(Length(0.0), Length(-3.0)),
                    Vector2D::new(Length(0.0), Length(-1.0)),
                ),
            ] {
                let actual = transform.unmap_direction(transform.map_vector(local));
                assert!((actual.x.0 - expected.x.0).abs() < 1e-12, "{actual:?}");
                assert!((actual.y.0 - expected.y.0).abs() < 1e-12, "{actual:?}");
            }
        }
        let large = Transform2D::scale(1e-309, 1.0)
            .unmap_direction(Vector2D::new(Length(16.0), Length(0.0)));
        assert_eq!(large, Vector2D::new(Length(1.0), Length(0.0)));
        let large = Transform2D::scale(1e-250, 1.0)
            .unmap_direction(Vector2D::new(Length(1e100), Length(0.0)));
        assert_eq!(large, Vector2D::new(Length(1.0), Length(0.0)));
        for coefficients in [
            [1e-309, 2e-309, 0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 1.0, f64::INFINITY, 0.0],
            [1e308, 1e308, 1e-309, 1e-309, 0.0, 0.0],
        ] {
            assert!(!Transform2D::from_coefficients(coefficients).is_nonsingular());
        }
    }
}
