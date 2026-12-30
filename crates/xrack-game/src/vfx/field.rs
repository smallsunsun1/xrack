//! Bounded scalar and vector grids. Coordinates address sample centres.
use super::*;
const MAX_CELLS: usize = 2_097_152;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub origin: V3,
    pub step: V3,
    pub size: [u32; 3],
}
impl Grid {
    pub fn count(&self) -> Result<usize, String> {
        check(
            self.origin.into_iter().all(finite)
                && self.step.iter().all(|&v| finite(v) && v >= 1e-6)
                && self.size.iter().all(|&n| (1..=4096).contains(&n)),
            "Invalid field extent or cell spacing",
        )?;
        self.size
            .into_iter()
            .try_fold(1usize, |v, n| {
                v.checked_mul(n as usize).filter(|&m| m <= MAX_CELLS)
            })
            .ok_or_else(|| "Field exceeds two million cells".into())
    }
    pub fn point(&self, id: usize) -> V3 {
        let [x, y, _] = self.size.map(|i| i.clamp(1, 4096) as usize);
        let c = [id % x, id / x % y, id / (x * y)];
        std::array::from_fn(|i| self.origin[i] + c[i] as f32 * self.step[i])
    }
    pub(super) fn corners(&self, p: V3) -> [(usize, f32); 8] {
        let at: V3 = std::array::from_fn(|i| {
            ((p[i] - self.origin[i]) / self.step[i]).clamp(0., (self.size[i] - 1) as f32)
        });
        let lo = at.map(|n| n as u32);
        std::array::from_fn(|k| {
            let mut weight = 1.;
            let mut index = 0usize;
            for i in (0..3).rev() {
                let t = at[i] - lo[i] as f32;
                let c = if k & (1 << i) == 0 {
                    weight *= 1. - t;
                    lo[i]
                } else {
                    weight *= t;
                    (lo[i] + 1).min(self.size[i] - 1)
                };
                index = index * self.size[i] as usize + c as usize;
            }
            (index, weight)
        })
    }
    fn extent(&self) -> V3 {
        std::array::from_fn(|i| self.step[i] * (self.size[i] - 1) as f32)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VectorField {
    pub grid: Grid,
    pub data: Vec<V3>,
}
impl VectorField {
    pub fn from_fn(grid: Grid, f: impl Fn(V3) -> V3) -> Result<Self, String> {
        let data = (0..grid.count()?).map(|i| f(grid.point(i))).collect();
        let result = Self { grid, data };
        result.validate()?;
        Ok(result)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.grid.count()? == self.data.len()
                && self.data.iter().flatten().copied().all(finite),
            "Invalid vector field",
        )
    }
    pub fn sample(&self, p: V3) -> V3 {
        self.grid
            .corners(p)
            .into_iter()
            .fold([0.; 3], |v, (idx, w)| add(v, scale(self.data[idx], w)))
    }
    /// Blend a brush stroke into a field without changing its resolution.
    pub fn paint(
        &mut self,
        center: V3,
        radius: f32,
        velocity: V3,
        opacity: f32,
    ) -> Result<usize, String> {
        self.validate()?;
        check(
            center.into_iter().chain(velocity).all(finite)
                && finite(radius)
                && radius > 0.
                && (0.0..=1.0).contains(&opacity),
            "Invalid field brush",
        )?;
        let mut count = 0;
        for (i, v) in self.data.iter_mut().enumerate() {
            let d = sub(self.grid.point(i), center);
            let w = (1. - dot(d, d) / (radius * radius)).max(0.).powi(2) * opacity;
            if w > 0. {
                *v = add(scale(*v, 1. - w), scale(velocity, w));
                count += 1;
            }
        }
        Ok(count)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub grid: Grid,
    pub distance: Vec<f32>,
}
impl Field {
    pub fn from_fn(grid: Grid, f: impl Fn(V3) -> f32) -> Result<Self, String> {
        let distance = (0..grid.count()?).map(|i| f(grid.point(i))).collect();
        let result = Self { grid, distance };
        result.validate()?;
        Ok(result)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.grid.count()? == self.distance.len() && self.distance.iter().copied().all(finite),
            "Invalid signed distance samples",
        )
    }
    pub fn sample(&self, p: V3) -> f32 {
        let hi = add(self.grid.origin, self.grid.extent());
        let d: V3 = std::array::from_fn(|i| {
            if self.grid.size[i] == 1 {
                0.
            } else {
                p[i] - p[i].clamp(self.grid.origin[i], hi[i])
            }
        });
        let value = self
            .grid
            .corners(p)
            .iter()
            .map(|&(i, w)| self.distance[i] * w)
            .sum::<f32>();
        value + dot(d, d).sqrt()
    }
    /// Bake a closed triangle surface with the generalized winding number.
    /// The absolute winding also handles a globally reversed mesh.
    pub fn bake_mesh(grid: Grid, triangles: &[[V3; 3]]) -> Result<Self, String> {
        let cells = grid.count()?;
        check(
            !triangles.is_empty() && triangles.len() <= 100_000_000 / cells,
            "Mesh bake exceeds the sample budget",
        )?;
        for &[a, b, c] in triangles {
            let n = cross(sub(b, a), sub(c, a));
            check(
                a.into_iter().chain(b).chain(c).all(finite) && dot(n, n) > 1e-16,
                "Invalid or degenerate SDF triangle",
            )?;
        }
        Self::from_fn(grid, |p| {
            let mut nearest = f32::MAX;
            let mut winding = 0.0f64;
            for &[a, b, c] in triangles {
                nearest = nearest.min(triangle_distance(p, a, b, c));
                let [x, y, z] = [a, b, c].map(|q| sub(q, p));
                let [u, v, w] = [x, y, z].map(|d| dot(d, d).sqrt());
                let den = u * v * w + dot(x, y) * w + dot(y, z) * u + dot(z, x) * v;
                winding += f64::from(dot(x, cross(y, z))).atan2(f64::from(den));
            }
            if winding.abs() > std::f64::consts::PI {
                -nearest
            } else {
                nearest
            }
        })
    }
}

fn segment(p: V3, a: V3, b: V3) -> V3 {
    let ab = sub(b, a);
    sub(
        sub(p, a),
        scale(
            ab,
            (dot(ab, sub(p, a)) / dot(ab, ab).max(1e-20)).clamp(0., 1.),
        ),
    )
}
fn triangle_distance(p: V3, a: V3, b: V3, c: V3) -> f32 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let n = unit(cross(ab, ac));
    let mut closest = f32::MAX;
    let mut inside = true;
    for (x, y) in [(a, b), (b, c), (c, a)] {
        inside &= dot(cross(sub(y, x), sub(p, x)), n) >= 0.;
        let d = segment(p, x, y);
        closest = closest.min(dot(d, d));
    }
    if inside {
        dot(sub(p, a), n).abs()
    } else {
        closest.sqrt()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Collider {
    Plane {
        normal: V3,
        offset: f32,
    },
    Sphere {
        center: V3,
        radius: f32,
    },
    Box {
        center: V3,
        extent: V3,
    },
    Capsule {
        from: V3,
        to: V3,
        radius: f32,
    },
    OrientedBox {
        center: V3,
        axes: [V3; 3],
        extent: V3,
    },
    Distance(Field),
}
impl Collider {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let ok = match self {
            Self::Plane { normal, offset } => {
                normal.iter().copied().all(finite)
                    && dot(*normal, *normal) > 1e-10
                    && finite(*offset)
            }
            Self::Sphere { center, radius } => {
                center.iter().copied().all(finite) && finite(*radius) && *radius > 0.
            }
            Self::Box { center, extent } => {
                center.iter().copied().all(finite) && extent.iter().all(|&v| finite(v) && v > 0.)
            }
            Self::Capsule { from, to, radius } => {
                from.iter().chain(to).copied().all(finite) && finite(*radius) && *radius > 0.
            }
            Self::OrientedBox {
                center,
                axes,
                extent,
            } => {
                center.iter().copied().all(finite)
                    && extent.iter().all(|&d| finite(d) && d > 0.)
                    && axes
                        .iter()
                        .all(|&axis| (dot(axis, axis) - 1.).abs() <= 1e-4)
                    && (0..3).all(|i| dot(axes[i], axes[(i + 1) % 3]).abs() <= 1e-4)
            }
            Self::Distance(field) => return field.validate(),
        };
        check(ok, "Invalid scene collider")
    }
    pub fn distance(&self, p: V3) -> f32 {
        match self {
            Self::Plane { normal, offset } => dot(unit(*normal), p) - offset,
            Self::Sphere { center, radius } => {
                let d = sub(p, *center);
                dot(d, d).sqrt() - radius
            }
            Self::Capsule { from, to, radius } => {
                let d = segment(p, *from, *to);
                dot(d, d).sqrt() - radius
            }
            Self::Box { center, extent } | Self::OrientedBox { center, extent, .. } => {
                let offset = sub(p, *center);
                let delta = if let Self::OrientedBox { axes, .. } = self {
                    axes.map(|axis| dot(offset, axis))
                } else {
                    offset
                };
                let q = sub(delta.map(f32::abs), *extent);
                let d = q.map(|v| v.max(0.));
                dot(d, d).sqrt() + q[0].max(q[1]).max(q[2]).min(0.)
            }
            Self::Distance(field) => field.sample(p),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Collision {
    pub radius: f32,
    pub restitution: f32,
    pub friction: f32,
    pub bounces: u32,
    pub kill: bool,
}
impl Default for Collision {
    fn default() -> Self {
        Self {
            radius: 0.02,
            restitution: 0.6,
            friction: 0.15,
            bounces: 3,
            kill: false,
        }
    }
}
impl Collision {
    pub(crate) fn validate(self) -> Result<(), String> {
        check(
            (0.0001..=10000.).contains(&self.radius)
                && (0.0..=1.).contains(&self.restitution)
                && (0.0..=1.).contains(&self.friction)
                && self.bounces <= 32,
            "Invalid collision response",
        )
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scene {
    pub shapes: Vec<Collider>,
}
impl Scene {
    pub fn new(shapes: Vec<Collider>) -> Result<Self, String> {
        check(shapes.len() <= 256, "Too many effect colliders")?;
        for shape in &shapes {
            shape.validate()?;
        }
        Ok(Self { shapes })
    }
    pub fn distance(&self, p: V3) -> f32 {
        self.shapes.iter().fold(1e20, |a, c| a.min(c.distance(p)))
    }
    pub fn normal(&self, p: V3, epsilon: f32) -> V3 {
        unit(std::array::from_fn(|i| {
            let mut d = [0.; 3];
            d[i] = epsilon;
            self.distance(add(p, d)) - self.distance(sub(p, d))
        }))
    }
    /// Conservative advancement along the actual segment, also when the end
    /// point is already on the far side of a thin obstacle.
    pub fn cast(&self, start: V3, delta: V3, radius: f32) -> Option<(f32, V3, f32)> {
        let len = dot(delta, delta).sqrt();
        let eps = (radius * 0.001).max(0.0001);
        let mut travel = 0.;
        for _ in 0..48 {
            let t = travel / len.max(1e-10);
            let p = add(start, scale(delta, t));
            let gap = self.distance(p) - radius;
            if gap <= eps {
                let mut n = self.normal(p, eps);
                if dot(n, n) < 0.5 {
                    n = unit(scale(delta, -1.))
                }
                if dot(n, n) < 0.5 {
                    n = [0., 1., 0.]
                }
                if gap < 0. || dot(delta, n) < 0. {
                    return Some((t, n, eps * 2. - gap));
                }
                if len <= eps {
                    return None;
                }
                travel += eps * 2.;
            } else {
                travel += gap * 0.9;
            }
            if travel > len {
                return None;
            }
        }
        None
    }
}
