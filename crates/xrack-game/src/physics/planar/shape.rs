//! Translational casts of circles, capsules and oriented rectangles in XZ.
//! A footprint is the sum of at most two line segments and a disc. Pair
//! tests reduce to a ray against a convex polygon with at most eight corners.
use crate::navigation::Point;
use xrack_ecs::Reflect;
use xrack_runtime::scene3d::Transform3D;

#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape2D {
    #[default]
    #[inspect(name = "circle", label = "Circle")]
    Circle,
    #[inspect(name = "rectangle", label = "Rectangle")]
    Rectangle,
    #[inspect(name = "capsule", label = "Capsule")]
    Capsule,
}

/// Full dimensions and local offsets are in centimetres. A circle uses its
/// width as diameter. The longer capsule dimension contains both end caps.
/// Like a rigid body, the shape owns its size independently of visual scale.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub shape: Shape2D,
    #[inspect(label = "Width cm", min = 1, max = 60000)]
    pub width: u16,
    #[inspect(label = "Depth cm", min = 1, max = 60000)]
    pub depth: u16,
    #[inspect(label = "Yaw °", min = -180, max = 180)]
    pub yaw: i16,
    #[inspect(label = "Local X cm")]
    pub x: i16,
    #[inspect(label = "Local Z cm")]
    pub z: i16,
}

impl Default for Footprint {
    fn default() -> Self {
        Self {
            shape: Shape2D::Circle,
            width: 100,
            depth: 100,
            yaw: 0,
            x: 0,
            z: 0,
        }
    }
}

impl Footprint {
    pub fn valid(self) -> bool {
        (1..=60000).contains(&self.width)
            && (1..=60000).contains(&self.depth)
            && (-180..=180).contains(&self.yaw)
    }

    pub fn at(self, transform: Transform3D) -> Option<Projection> {
        if !self.valid() {
            return None;
        }
        let [p, angle] = basis(transform);
        let offset = rotate([f64::from(self.x) * 0.01, f64::from(self.z) * 0.01], angle);
        let center = add(p, offset);
        let x = f64::from(self.width) * 0.005;
        let z = f64::from(self.depth) * 0.005;
        let (radius, half) = match self.shape {
            Shape2D::Circle => (x, [0.; 2]),
            Shape2D::Rectangle => (0., [x, z]),
            Shape2D::Capsule => (x.min(z), [x - x.min(z), z - x.min(z)]),
        };
        let (s, c) = (-f64::from(self.yaw)).to_radians().sin_cos();
        Projection::new(center, half, radius, rotate([c, s], angle))
    }
}

pub(super) fn basis(t: Transform3D) -> [Point; 2] {
    let p = t.origin();
    let x = t.basis_x();
    let norm = x.x.hypot(x.z);
    let axis = if norm > 1e-10 {
        [x.x / norm, x.z / norm]
    } else {
        [1., 0.]
    };
    [[p.x, p.z], axis]
}

pub(super) fn rotate([x, z]: Point, [c, s]: Point) -> Point {
    [x * c - z * s, x * s + z * c]
}
pub(crate) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub(crate) fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
pub(crate) fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
pub(crate) fn mul(a: Point, f: f64) -> Point {
    [a[0] * f, a[1] * f]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn unit(v: Point) -> Point {
    let length = v[0].hypot(v[1]);
    if length > 1e-12 {
        mul(v, length.recip())
    } else {
        [1., 0.]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep2D {
    /// Fraction of the requested movement before contact, in [0, 1].
    pub fraction: f64,
    /// Unit normal pointing out of the target.
    pub normal: Point,
    /// Distance to push the source out of a pre-existing overlap.
    pub penetration: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    center: Point,
    half: Point,
    radius: f64,
    axis: Point,
}

impl Projection {
    pub(super) fn new(center: Point, half: Point, radius: f64, axis: Point) -> Option<Self> {
        (radius >= 0.
            && radius.is_finite()
            && half.iter().all(|v| v.is_finite() && *v >= 0.)
            && center.into_iter().chain(axis).all(f64::is_finite))
        .then_some(Self {
            center,
            half,
            radius,
            axis,
        })
    }
    pub fn circle(center: Point, radius: f64) -> Option<Self> {
        Self::new(center, [0.; 2], radius, [1., 0.])
    }
    pub fn rectangle(center: Point, half: Point) -> Option<Self> {
        Self::new(center, half, 0., [1., 0.])
    }
    pub fn capsule(a: Point, b: Point, radius: f64) -> Option<Self> {
        let d = sub(b, a);
        Self::new(
            mul(add(a, b), 0.5),
            [0.5 * d[0].hypot(d[1]), 0.],
            radius,
            unit(d),
        )
    }

    /// Ordered world points for debug lines and editor overlays. Curves are
    /// sampled only for display. Collision tests always use analytic caps.
    pub fn outline(self, quarter_segments: u8, mut visit: impl FnMut(Point)) {
        let n = if self.radius == 0. {
            0
        } else {
            quarter_segments.clamp(1, 64)
        };
        for side in 0..4 {
            let x = if side == 0 || side == 3 {
                self.half[0]
            } else {
                -self.half[0]
            };
            let z = if side < 2 {
                self.half[1]
            } else {
                -self.half[1]
            };
            for i in 0..=n {
                let angle = (f64::from(side) + f64::from(i) / f64::from(n.max(1)))
                    * std::f64::consts::FRAC_PI_2;
                let (s, c) = angle.sin_cos();
                visit(add(
                    self.center,
                    rotate([x + self.radius * c, z + self.radius * s], self.axis),
                ));
            }
        }
    }
    pub fn center(self) -> Point {
        self.center
    }
    pub fn radius(self) -> f64 {
        self.radius
    }
    pub fn half_extents(self) -> Point {
        self.half
    }
    pub fn axis(self) -> Point {
        self.axis
    }
    pub fn reach(self) -> f64 {
        self.half[0].hypot(self.half[1]) + self.radius
    }
    pub fn translated(self, delta: Point) -> Self {
        Self {
            center: add(self.center, delta),
            ..self
        }
    }
    fn spans(self) -> [Point; 2] {
        [
            mul(self.axis, self.half[0]),
            rotate([0., self.half[1]], self.axis),
        ]
    }

    /// Continuous time of impact for the source moving by delta against a
    /// stationary target. Subtract target motion for two translating shapes.
    pub fn cast(self, delta: Point, target: Self) -> Option<Sweep2D> {
        if !delta.iter().all(|v| v.is_finite()) {
            return None;
        }
        let p = sub(self.center, target.center);
        let r = self.radius + target.radius;
        let [a, b] = self.spans();
        let [c, d] = target.spans();
        let mut sides = [[0.; 2]; 4];
        let mut n = 0;
        let mut start = [0.; 2];
        // Walking the generators in angle order traces the Minkowski sum.
        for mut v in [a, b, c, d] {
            if v == [0.; 2] {
                continue;
            }
            if v[1] < 0. || (v[1] == 0. && v[0] < 0.) {
                v = mul(v, -1.);
            }
            start = sub(start, v);
            let mut k = n;
            while k > 0 && cross(sides[k - 1], v) < 0. {
                sides[k] = sides[k - 1];
                k -= 1;
            }
            sides[k] = mul(v, 2.);
            n += 1;
        }
        if n == 0 {
            return circle_hit(p, delta, r);
        }
        // The core of circle/capsule and parallel capsule/capsule pairs is
        // a segment. Its two face normals bound a strip, but cannot reject
        // points on the same line beyond the ends. Only a polygon encloses
        // an interior. A segment always needs the finite edge distance.
        let segment = n == 1
            || (n == 2 && {
                let a = sides[0];
                let b = sides[1];
                cross(a, b).abs() <= 8. * f64::EPSILON * a[0].hypot(a[1]) * b[0].hypot(b[1])
            });
        let mut corner = start;
        let mut closest = [0.; 2];
        let mut distance = f64::INFINITY;
        let mut separation = f64::NEG_INFINITY;
        let mut outward = [0.; 2];
        let mut best = None;
        for i in 0..(2 * n) {
            let edge = if i < n {
                sides[i]
            } else {
                mul(sides[i - n], -1.)
            };
            let normal = unit([edge[1], -edge[0]]);
            let rel = sub(p, corner);
            let gap = dot(rel, normal);
            if gap > separation {
                separation = gap;
                outward = normal;
            }
            let len2 = dot(edge, edge);
            let u = dot(rel, edge) / len2;
            let near = sub(rel, mul(edge, u.clamp(0., 1.)));
            let d2 = dot(near, near);
            if d2 < distance {
                distance = d2;
                closest = near;
            }
            if delta != [0.; 2] {
                let velocity = dot(normal, delta);
                if gap > r && velocity < 0. {
                    let t = (r - gap) / velocity;
                    let k = u + dot(delta, edge) * t / len2;
                    if t <= 1. && (0. ..=1.).contains(&k) {
                        earlier(
                            &mut best,
                            Sweep2D {
                                fraction: t,
                                normal,
                                penetration: 0.,
                            },
                        );
                    }
                }
                if (r > 0. || segment)
                    && let Some(hit) = circle_hit(rel, delta, r)
                {
                    earlier(&mut best, hit);
                }
            }
            corner = add(corner, edge);
        }
        if !segment && separation <= 0. {
            Some(Sweep2D {
                fraction: 0.,
                normal: outward,
                penetration: r - separation,
            })
        } else if distance <= r * r {
            Some(Sweep2D {
                fraction: 0.,
                normal: if distance <= 1e-24 {
                    outward
                } else {
                    unit(closest)
                },
                penetration: r - distance.sqrt(),
            })
        } else {
            best
        }
    }

    /// Sweep both footprints over the same fixed step. The returned fraction
    /// is shared by both paths. Shape orientation stays fixed during the cast.
    pub fn cast_moving(self, delta: Point, target: Self, target_delta: Point) -> Option<Sweep2D> {
        let relative = sub(delta, target_delta);
        if !relative.iter().all(|v| v.is_finite()) {
            return None;
        }
        self.cast(relative, target)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.cast([0.; 2], other).is_some()
    }
}

fn earlier(best: &mut Option<Sweep2D>, hit: Sweep2D) {
    if best.is_none_or(|v| hit.fraction < v.fraction) {
        *best = Some(hit);
    }
}
fn circle_hit(p: Point, delta: Point, r: f64) -> Option<Sweep2D> {
    let c = dot(p, p) - r * r;
    if c <= 0. {
        return Some(Sweep2D {
            fraction: 0.,
            normal: unit(p),
            penetration: r - dot(p, p).sqrt(),
        });
    }
    let approach = -dot(p, delta);
    if approach <= 0. {
        return None;
    }
    let a = dot(delta, delta);
    let perpendicular = cross(p, delta);
    let disc = a * r * r - perpendicular * perpendicular;
    if disc < 0. {
        return None;
    }
    // The smaller quadratic root expressed without subtracting nearly
    // equal numbers when starting very close to the surface.
    let t = c / (approach + disc.sqrt());
    (t <= 1.).then(|| Sweep2D {
        fraction: t,
        normal: if r == 0. {
            mul(unit(delta), -1.)
        } else {
            unit(add(p, mul(delta, t)))
        },
        penetration: 0.,
    })
}
