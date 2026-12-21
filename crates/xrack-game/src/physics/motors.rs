//! Fixed-step inputs on the host physics world. Wheels query a common
//! pre-step state. Transform writeback happens only after Rapier advances.
use super::*;
use xrack_ecs::Reflect;
use xrack_runtime::Quaternion3D;

#[derive(Component, Clone, Copy, Debug, Reflect)]
pub struct CharacterMotor {
    pub radius: f64,
    pub segment: f64,
    pub velocity: [f64; 3],
    /// None follows the capsule. Zero keeps collisions but skips stair sweeps.
    pub step_height: Option<f64>,
    /// Only start a stair sweep from a supporting rigid body, never from
    /// another character, mid-jump or immediately after a teleport. In a
    /// world of fixed boxes, test only where a higher box is within reach.
    pub step_requires_support: bool,
    /// Positive speed queues one jump, consumed on the next step.
    pub jump: f64,
}
impl CharacterMotor {
    fn can_step(
        &self,
        at: Point3D,
        support: &Bound,
        surfaces: Option<&[(Point3D, Vector3D)]>,
        dt: f64,
    ) -> bool {
        let (Some(boxes), Shape::Box(size)) = (surfaces, support.spec.shape) else {
            return true;
        };
        let top = support.pose.origin().y + size.y * 0.5;
        // Pad the swept footprint for skin, forward probe and redirected motion.
        let reach = self.radius * 2.25 + dt * self.velocity[0].hypot(self.velocity[2]);
        boxes.iter().any(|(p, extent)| {
            p.y + extent.y * 0.5 > top
                && (p.z - at.z).abs() <= extent.z * 0.5 + reach
                && (p.x - at.x).abs() <= extent.x * 0.5 + reach
        })
    }
}

impl Default for CharacterMotor {
    fn default() -> Self {
        Self {
            radius: 0.32,
            segment: 1.12,
            velocity: [0.; 3],
            step_height: None,
            step_requires_support: false,
            jump: 0.,
        }
    }
}
#[derive(Component, Default, Clone, Copy, Debug, PartialEq)]
pub struct Grounding {
    pub grounded: bool,
    pub hit_wall: bool,
    pub support: Option<Entity>,
}
pub(super) struct CharacterBinding {
    pub(super) handle: i64,
    position: Point3D,
    shape: [f64; 2],
    step_height: Option<f64>,
}
#[derive(Clone, Debug, Reflect, Default)]
pub struct Wheel {
    pub mount: [f64; 3],
    pub steers: bool,
    pub driven: bool,
}
#[derive(Component, Clone, Debug, Reflect)]
pub struct Vehicle {
    pub wheels: Vec<Wheel>,
    pub radius: f64,
    pub travel: f64,
    pub spring: f64,
    pub damper: f64,
    pub grip: f64,
    pub torque: f64,
    pub ratios: Vec<f64>,
    pub gear: u32,
    pub throttle: f64,
    pub steering: f64,
    pub brake: f64,
}
impl Default for Vehicle {
    fn default() -> Self {
        let mut wheels = Vec::new();
        for z in [-1.3, 1.3] {
            for x in [-0.85, 0.85] {
                wheels.push(Wheel {
                    mount: [x, 0., z],
                    steers: z > 0.,
                    driven: true,
                });
            }
        }
        Self {
            wheels,
            radius: 0.32,
            travel: 0.45,
            spring: 32000.,
            damper: 3600.,
            grip: 1.1,
            torque: 310.,
            ratios: vec![12., 7., 4.5, 3.2],
            gear: 0,
            throttle: 0.,
            steering: 0.,
            brake: 0.,
        }
    }
}
#[derive(Component, Default, Clone, Debug)]
pub struct WheelState {
    pub compression: Vec<f64>,
    pub rpm: f64,
    pub grounded: usize,
}
fn scale(v: Vector3D, k: f64) -> Vector3D {
    Vector3D::new(v.x * k, v.y * k, v.z * k)
}
fn add(a: Vector3D, b: Vector3D) -> Vector3D {
    Vector3D::new(a.x + b.x, a.y + b.y, a.z + b.z)
}
fn point_velocity(p: &PhysicsWorld3D, id: i64, at: Point3D) -> Vector3D {
    let o = p.position(id);
    add(
        p.velocity(id),
        p.angular_velocity(id)
            .cross(Vector3D::new(at.x - o.x, at.y - o.y, at.z - o.z)),
    )
}
/// Optional tuning. Derive the axle geometry from wheel positions so the
/// left and right wheels follow concentric circles on a turn.
#[derive(Clone, Copy, Debug, Component, Reflect)]
pub struct Tires {
    pub steer_degrees: f64,
    pub speed_falloff: f64,
    pub rolling_resistance: f64,
    pub cornering_stiffness: f64,
    pub brake_bias: f64,
}
impl Default for Tires {
    fn default() -> Self {
        Self {
            steer_degrees: 32.,
            speed_falloff: 0.003,
            rolling_resistance: 22.,
            cornering_stiffness: 3500.,
            brake_bias: 0.6,
        }
    }
}
impl Tires {
    fn valid(self) -> bool {
        (0.0..=80.).contains(&self.steer_degrees)
            && (0.0..=1.).contains(&self.brake_bias)
            && [
                self.speed_falloff,
                self.rolling_resistance,
                self.cornering_stiffness,
            ]
            .into_iter()
            .all(|x| (0.0..=1e6).contains(&x))
    }
    pub fn steer(self, mount_x: f64, wheelbase: f64, steering: f64, speed: f64) -> f64 {
        let angle = steering.clamp(-1., 1.) * self.steer_degrees
            / (1. + self.speed_falloff * speed.powi(2));
        if wheelbase <= 1e-6 || angle.abs() <= 1e-6 {
            return angle;
        }
        let radius = wheelbase / angle.abs().to_radians().tan();
        angle.signum()
            * wheelbase
                .atan2((radius - mount_x * angle.signum()).max(1e-6))
                .to_degrees()
    }
}
impl Vehicle {
    fn prepare(
        &mut self,
        p: &PhysicsWorld3D,
        id: i64,
        tires: Option<Tires>,
    ) -> Result<WheelState, GameError> {
        if tires.is_some_and(|v| !v.valid()) {
            return Err(error("invalid tire settings"));
        }
        let (front, rear) = self
            .wheels
            .iter()
            .fold((f64::NEG_INFINITY, f64::INFINITY), |(f, r), w| {
                (f.max(w.mount[2]), r.min(w.mount[2]))
            });
        if self.wheels.is_empty()
            || self.wheels.len() > 32
            || self.gear as usize >= self.ratios.len()
            || !self
                .ratios
                .iter()
                .chain([&self.radius, &self.travel, &self.spring])
                .all(|&v| v.is_finite() && v > 0.)
            || ![self.grip, self.damper, self.torque]
                .iter()
                .all(|&v| v.is_finite() && v >= 0.)
            || ![self.throttle, self.steering, self.brake]
                .iter()
                .all(|v| v.is_finite())
            || !self
                .wheels
                .iter()
                .all(|x| x.mount.iter().all(|v| v.is_finite()))
        {
            return Err(error("invalid vehicle tuning"));
        }
        let pose =
            Transform3D::from_trs(p.position(id), p.orientation(id), Vector3D::new(1., 1., 1.));
        let down = pose.map_vector(Vector3D::new(0., -1., 0.));
        let speed = p.velocity(id).dot(pose.basis_z());
        let wheel_rpm = speed.abs() * 60. / (std::f64::consts::TAU * self.radius);
        let rpm = wheel_rpm * self.ratios[self.gear as usize];
        if rpm > 5800. && (self.gear as usize + 1) < self.ratios.len() {
            self.gear += 1;
        } else if rpm < 1900. && self.gear > 0 {
            self.gear -= 1;
        }
        let ratio = self.ratios[self.gear as usize];
        let driven = self
            .wheels
            .iter()
            .filter(|wheel| wheel.driven)
            .count()
            .max(1) as f64;
        let mut state = WheelState {
            rpm: (wheel_rpm * ratio).max(850.),
            ..Default::default()
        };
        let drive = self.throttle.clamp(-1., 1.) * self.torque * ratio / self.radius / driven
            * (1. - (state.rpm - 6000.).max(0.) / 900.).max(0.);
        let mut loads = Vec::new();
        for wheel in &self.wheels {
            let [x, y, z] = wheel.mount;
            let mount = pose.map_point(Point3D::new(x, y, z));
            let hit = p.ray_cast(
                mount,
                down,
                self.travel + self.radius,
                u32::MAX.into(),
                id,
                false,
            );
            if hit.body <= 0 || hit.normal.dot(down) > -0.25 {
                state.compression.push(0.);
                continue;
            }
            let compression = self.travel - (hit.distance - self.radius).max(0.);
            state.compression.push(compression);
            state.grounded += 1;
            let turn = if wheel.steers {
                tires.map_or(self.steering.clamp(-1., 1.) * 32., |t| {
                    t.steer(x, front - rear, self.steering, speed)
                })
            } else {
                0.
            };
            let heading =
                Quaternion3D::from_axis_angle(pose.basis_y(), turn).rotate(pose.basis_z());
            let side = hit.normal.cross(heading).normalized();
            let forward = side.cross(hit.normal);
            let v = add(
                point_velocity(p, id, hit.position),
                scale(point_velocity(p, hit.body, hit.position), -1.),
            );
            let load = (compression * self.spring - self.damper * v.dot(hit.normal)).max(0.);
            let thrust = if wheel.driven { drive } else { 0. };
            let (rolling, stiffness, bias) = tires.map_or((22., 3500., 1.), |t| {
                let fraction = if z > (front + rear) * 0.5 {
                    t.brake_bias
                } else {
                    1. - t.brake_bias
                };
                (t.rolling_resistance, t.cornering_stiffness, 2. * fraction)
            });
            let f = thrust - v.dot(forward) * (rolling + self.brake.clamp(0., 1.) * 4200. * bias);
            let lateral = -v.dot(side) * stiffness;
            let friction = (self.grip * load / f.hypot(lateral).max(1e-9)).min(1.);
            let force = add(
                scale(hit.normal, load),
                add(
                    scale(forward, f * friction),
                    scale(side, lateral * friction),
                ),
            );
            loads.push((hit, force));
        }
        for (hit, force) in loads {
            if !p.apply_force_at(id, force, hit.position)
                || (p.is_dynamic(hit.body)
                    && !p.apply_force_at(hit.body, scale(force, -1.), hit.position))
            {
                return Err(error("wheel force refused"));
            }
        }
        Ok(state)
    }
}
impl PhysicsBridge {
    pub(super) fn motors(&mut self, w: &mut World) -> Result<(), GameError> {
        let p = &self.physics;
        self.characters.retain(|&e, c| {
            if w.has::<CharacterMotor>(e) && w.has::<LocalTransform>(e) && !w.has::<Rider>(e) {
                true
            } else {
                p.remove(c.handle);
                false
            }
        });
        let stale = w
            .without::<Grounding, CharacterMotor>()
            .map(|(e, _)| e)
            .collect::<Vec<_>>();
        for e in stale {
            w.remove::<Grounding>(e);
        }
        let stale = w
            .without::<WheelState, Vehicle>()
            .map(|(e, _)| e)
            .collect::<Vec<_>>();
        for e in stale {
            w.remove::<WheelState>(e);
        }
        Self::park_disabled_drivers(w);
        let mut outputs = Vec::new();
        let tuning = w
            .ordered::<Tires>()
            .map(|(e, t)| (e, *t))
            .collect::<BTreeMap<_, _>>();
        for (e, v) in w.query_mut::<Vehicle>() {
            let b = self
                .bodies
                .get(&e)
                .filter(|b| matches!(b.spec.mode, BodyMode::Dynamic { .. }))
                .ok_or_else(|| error("vehicle requires dynamic body"))?;
            outputs.push((e, v.prepare(p, b.id, tuning.get(&e).copied())?));
        }
        for (e, v) in outputs {
            let _ = w.insert(e, v);
        }
        // In compact box-only levels a crowd on a flat floor can produce
        // thousands of character contacts that cannot lead to a higher step.
        // Keep the general controller for moving, sloped or complex geometry.
        let surfaces = if self.bodies.len() > 64
            || !w
                .query::<CharacterMotor>()
                .any(|(_, m)| m.step_requires_support)
        {
            None
        } else {
            self.bodies
                .values()
                .map(|body| match body.spec.shape {
                    Shape::Box(size)
                        if body.spec.mode == BodyMode::Fixed && body.custom.is_none() =>
                    {
                        Some((body.pose.origin(), size))
                    }
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        };
        let mut clear = Vec::new();
        for (e, m) in w.ordered::<CharacterMotor>() {
            if w.has::<Rider>(e) {
                continue;
            }
            if self.bodies.contains_key(&e) || w.parent(e).is_some() {
                return Err(error("motor needs a root without Body"));
            }
            let at = w
                .get::<LocalTransform>(e)
                .ok_or_else(|| error("motor needs pose"))?
                .0
                .origin();
            if m.step_height
                .is_some_and(|h| h < 0. || !(h as f32).is_finite())
            {
                return Err(error("Invalid character step height"));
            }
            let shape = [m.radius, m.segment];
            if let std::collections::btree_map::Entry::Vacant(entry) = self.characters.entry(e) {
                let handle = p.add_character(at, m.radius, m.segment);
                if handle == 0 {
                    return Err(error("invalid capsule"));
                }
                entry.insert(CharacterBinding {
                    handle,
                    position: at,
                    shape,
                    step_height: None,
                });
            }
            let Some(c) = self.characters.get_mut(&e) else {
                return Err(error("character binding lost"));
            };
            let resized = c.shape != shape;
            if resized {
                if !p.set_character_shape(c.handle, m.radius, m.segment) {
                    return Err(error("invalid character resize"));
                }
                c.shape = shape;
            }
            let support = || {
                w.get::<Grounding>(e)
                    .filter(|g| g.grounded)
                    .and_then(|g| g.support)
                    .and_then(|id| self.bodies.get(&id))
            };
            let step_height = if m.step_requires_support
                && (m.jump > 0.
                    || m.velocity[1] > 0.
                    || c.position != at
                    || !support().is_some_and(|body| {
                        m.can_step(at, body, surfaces.as_deref(), self.step.as_secs_f64())
                    })) {
                Some(0.)
            } else {
                m.step_height
            };
            if resized || c.step_height != step_height {
                if !p.set_character_step_height(c.handle, step_height) {
                    return Err(error("Invalid character step height"));
                }
                c.step_height = step_height;
            }
            let [x, y, z] = m.velocity;
            if (c.position != at && !p.teleport_character(c.handle, at))
                || !p.set_character_movement(c.handle, Vector3D::new(x, y, z))
            {
                return Err(error("invalid character target"));
            }
            if m.jump > 0. {
                if !p.request_character_jump(c.handle, m.jump, 0.12, 0.08) {
                    return Err(error("invalid jump"));
                }
                clear.push(e);
            }
        }
        for e in clear {
            if let Some(m) = w.get_mut::<CharacterMotor>(e) {
                m.jump = 0.;
            }
        }
        Ok(())
    }
    pub(super) fn sync_characters(&mut self, w: &mut World, handles: &BTreeMap<i64, Entity>) {
        let p = &self.physics;
        for (&e, c) in &mut self.characters {
            let at = p.position(c.handle);
            if let Some(pose) = w.get::<LocalTransform>(e).copied()
                && pose.0.origin() != at
            {
                let t = pose.0;
                let _ = w.insert(
                    e,
                    LocalTransform(Transform3D::from_basis(
                        at,
                        t.basis_x(),
                        t.basis_y(),
                        t.basis_z(),
                    )),
                );
            }
            c.position = at;
            let state = Grounding {
                grounded: p.character_grounded(c.handle),
                hit_wall: p.character_hit_wall(c.handle),
                support: handles.get(&p.character_support(c.handle)).copied(),
            };
            if w.get::<Grounding>(e) != Some(&state) {
                let _ = w.insert(e, state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameApp;
    use std::time::Duration;
    #[test]
    fn supported_steps_reactivate_on_landing_and_clear_on_jump() -> Result<(), GameError> {
        let dt = Duration::from_millis(10);
        let mut app =
            GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), dt)?)?;
        app.world.spawn((
            LocalTransform::at(0., -0.5, 0.),
            Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(10., 1., 10.))),
        ));
        let stair = app.world.spawn((
            LocalTransform::at(2., 0.125, 0.),
            Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(2., 0.25, 3.))),
        ));
        let runner = app.world.spawn((
            LocalTransform::at(0., 1., 0.),
            CharacterMotor {
                velocity: [2., 0., 0.],
                step_requires_support: true,
                step_height: Some(0.35),
                ..Default::default()
            },
        ));
        app.step()?;
        assert_eq!(app.host.characters[&runner].step_height, Some(0.));
        let mut active = 0;
        for _ in 0..95 {
            app.step()?;
            active += usize::from(app.host.characters[&runner].step_height == Some(0.35));
        }
        assert!((1..95).contains(&active));
        let pose = app.world.get::<LocalTransform>(runner).unwrap().0.origin();
        assert!(pose.x > 1.3 && pose.y > 1.1, "{pose:?}");
        assert_eq!(
            app.world.get::<Grounding>(runner).unwrap().support,
            Some(stair)
        );
        assert_eq!(app.host.characters[&runner].step_height, Some(0.));
        app.world.get_mut::<CharacterMotor>(runner).unwrap().jump = 4.;
        app.step()?;
        assert_eq!(app.host.characters[&runner].step_height, Some(0.));
        app.world
            .get_mut::<CharacterMotor>(runner)
            .unwrap()
            .step_height = Some(-0.1);
        assert!(app.step().is_err());
        Ok(())
    }

    #[test]
    fn suspension_character_and_compound_share_one_world() -> Result<(), GameError> {
        let dt = Duration::from_millis(10);
        let mut app =
            GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), dt)?)?;
        let part = xrack_runtime::PhysicsShape3D::new(
            "box",
            Point3D::new(0., 0., 0.),
            Vector3D::new(100., 1., 100.),
            [0.; 3],
        )
        .unwrap();
        app.world.spawn((
            LocalTransform::at(0., -0.5, 0.),
            Body::new(BodyMode::Fixed, Shape::Sphere(1.)),
            Colliders(vec![part].into()),
        ));
        let car = app.world.spawn((
            LocalTransform::at(0., 0.7, 0.),
            Body::new(
                BodyMode::Dynamic { mass: 1200. },
                Shape::Box(Vector3D::new(2., 0.48, 4.)),
            ),
            Vehicle {
                throttle: 0.5,
                ..Default::default()
            },
        ));
        let runner = app.world.spawn((
            LocalTransform::at(5., 1., 0.),
            CharacterMotor {
                velocity: [0., 0., 2.],
                ..Default::default()
            },
        ));
        for _ in 0..100 {
            app.step()?;
        }
        let ground = app.world.get::<Grounding>(runner).unwrap();
        assert!(ground.grounded && ground.support.is_some(), "{ground:?}");
        assert!(
            app.world
                .get::<LocalTransform>(runner)
                .unwrap()
                .0
                .origin()
                .z
                > 1.
        );
        let sample = app.world.get::<WheelState>(car).unwrap();
        assert_eq!(sample.grounded, 4, "{sample:?}");
        assert!(app.world.get::<LocalTransform>(car).unwrap().0.origin().z > 0.1);
        app.world.get_mut::<CharacterMotor>(runner).unwrap().jump = 4.;
        app.step()?;
        assert_eq!(app.world.get::<CharacterMotor>(runner).unwrap().jump, 0.);
        for _ in 0..10 {
            app.step()?;
        }
        assert!(!app.world.get::<Grounding>(runner).unwrap().grounded);
        app.world.despawn(runner);
        app.step()?;
        assert_eq!(app.host.body_count(), 2);
        Ok(())
    }
}
