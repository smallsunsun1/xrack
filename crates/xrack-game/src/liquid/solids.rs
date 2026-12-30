use super::*;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Shape {
    Ball { radius: f32 },
    Box { half: V3 },
    Capsule { radius: f32, half_length: f32 },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Object {
    pub id: i64,
    pub center: V3,
    pub velocity: V3,
    pub spin: V3,
    pub axes: [V3; 3],
    pub shape: Shape,
}
fn xyz(v: Vector3D) -> V3 {
    [v.x as f32, v.y as f32, v.z as f32]
}
fn vector([x, y, z]: V3) -> Vector3D {
    Vector3D::new(x.into(), y.into(), z.into())
}
impl Object {
    pub fn fixed(id: i64, center: V3, shape: Shape) -> Self {
        Self {
            id,
            center,
            shape,
            velocity: [0.; 3],
            spin: [0.; 3],
            axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        }
    }
    pub fn sample(world: &PhysicsWorld3D, id: i64, shape: Shape) -> Result<Self, String> {
        check(
            world.is_dynamic(id) || world.is_kinematic(id),
            "Choose a dynamic or kinematic liquid obstacle",
        )?;
        let p = world.position(id);
        let q = world.orientation(id);
        let mut body = Self::fixed(id, [p.x as f32, p.y as f32, p.z as f32], shape);
        body.velocity = xyz(world.velocity(id));
        body.spin = xyz(world.angular_velocity(id));
        body.axes = body.axes.map(|axis| xyz(q.rotate(vector(axis))));
        body.validate()?;
        Ok(body)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.center
                .into_iter()
                .chain(self.velocity)
                .chain(self.spin)
                .all(finite)
                && self.axes.iter().all(|a| (dot(*a, *a) - 1.).abs() < 0.0001)
                && (dot(cross(self.axes[0], self.axes[1]), self.axes[2]) - 1.).abs() < 0.0001
                && match self.shape {
                    Shape::Ball { radius } => (0.00001..=1e5).contains(&radius),
                    Shape::Box { half } => half.iter().all(|v| (0.00001..=1e5).contains(v)),
                    Shape::Capsule {
                        radius,
                        half_length,
                    } => (0.00001..=1e5).contains(&radius) && (0.0..=1e5).contains(&half_length),
                },
            "Invalid liquid obstacle",
        )
    }
    pub fn extent(self) -> f32 {
        match self.shape {
            Shape::Ball { radius } => radius,
            Shape::Box { half } => magnitude(half),
            Shape::Capsule {
                radius,
                half_length,
            } => radius + half_length,
        }
    }
    /// Predict a rigid pose at a fixed offset using world-space linear and
    /// angular velocity. Sample the original pose at every replay offset.
    pub fn pose_at(mut self, seconds: f32) -> Result<Self, String> {
        self.validate()?;
        check(finite(seconds), "Invalid obstacle time")?;
        self.center = add(self.center, scale(self.velocity, seconds));
        let speed = magnitude(self.spin);
        if speed > 1e-7 {
            let axis = scale(self.spin, 1. / speed);
            let (sin, cos) = (speed * seconds).sin_cos();
            self.axes = self.axes.map(|v| {
                add(
                    add(scale(v, cos), scale(cross(axis, v), sin)),
                    scale(axis, dot(axis, v) * (1. - cos)),
                )
            });
        }
        self.validate()?;
        Ok(self)
    }
    pub fn speed(self, point: V3) -> V3 {
        add(self.velocity, cross(self.spin, sub(point, self.center)))
    }
    pub fn distance(self, p: V3, n: usize) -> (f32, V3) {
        let mut delta = sub(p, self.center);
        if n == 2 {
            delta[2] = 0.;
        }
        let radial = |v, r| {
            let d = magnitude(v);
            (
                d - r,
                if d < 1e-8 {
                    [0., 1., 0.]
                } else {
                    scale(v, 1. / d)
                },
            )
        };
        match self.shape {
            Shape::Ball { radius } => radial(delta, radius),
            Shape::Capsule {
                radius,
                half_length,
            } => {
                let axis = self.axes[1];
                radial(
                    sub(
                        delta,
                        scale(axis, dot(axis, delta).clamp(-half_length, half_length)),
                    ),
                    radius,
                )
            }
            Shape::Box { half } => {
                let local = self.axes.map(|axis| dot(axis, delta));
                let mut normal = [0.; 3];
                let mut far = f32::NEG_INFINITY;
                let mut pick = 0;
                for k in 0..n {
                    let v = local[k].abs() - half[k];
                    if v > far {
                        far = v;
                        pick = k;
                    }
                    if v > 0. {
                        normal = add(normal, scale(self.axes[k], v.copysign(local[k])));
                    }
                }
                if far <= 0. {
                    (far, scale(self.axes[pick], 1f32.copysign(local[pick])))
                } else {
                    (magnitude(normal), unit(normal))
                }
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reaction {
    pub body: i64,
    pub impulse: V3,
    pub torque: V3,
    pub contacts: usize,
}
impl Reaction {
    pub(super) fn new(body: &Object) -> Self {
        Self {
            body: body.id,
            impulse: [0.; 3],
            torque: [0.; 3],
            contacts: 0,
        }
    }
    pub(super) fn push(&mut self, body: &Object, p: V3, impulse: V3) {
        self.impulse = add(self.impulse, impulse);
        self.torque = add(self.torque, cross(sub(p, body.center), impulse));
        self.contacts += 1;
    }
    pub fn apply(&self, world: &PhysicsWorld3D) -> Result<(), String> {
        if self.contacts == 0 {
            return Ok(());
        }
        check(
            self.impulse.into_iter().chain(self.torque).all(finite)
                && world.apply_impulse(self.body, vector(self.impulse))
                && world.apply_torque_impulse(self.body, vector(self.torque)),
            "Cannot transfer water momentum",
        )
    }
}
