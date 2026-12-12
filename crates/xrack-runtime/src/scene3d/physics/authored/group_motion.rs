use rapier3d::prelude::{ImpulseJointHandle, JointMotor, MotorModel};

use super::{AuthoredOwner, PhysicsWorld3D, Simulation, valid_group_name};
use crate::scene3d::physics::{
    dynamics::{PhysicsBodyMotion3D, PreparedBodyMotion},
    joints::{JointImpulse, JointKind, distance_coupling},
};
use crate::{Point3D, Quaternion3D, Vector3D};

const VERSION: &str = "xrack-group-motion-1";

impl PhysicsWorld3D {
    /// Capture the dynamic motion and joint settings of a named authored group.
    pub fn capture_group_motion(&self, group: &str) -> Vec<String> {
        let capture = || {
            let state = self.0.as_ref()?;
            state.changed.track();
            state.authored_changed.track();
            state.authored_joints_changed.track();
            state.state.try_borrow().ok()?.capture_group_motion(group)
        };
        capture().unwrap_or_default()
    }

    /// Apply a matching group snapshot after validating every body and constraint.
    pub fn restore_group_motion(&self, group: &str, tokens: &[String]) -> bool {
        self.update(|simulation| {
            let (bodies, joints) = simulation.prepare_group_motion(group, tokens)?;
            simulation.install_body_motion(bodies);
            for joint in joints {
                joint.install(simulation);
            }
            Some(())
        })
        .is_some()
    }
}

fn identity<'a>(scoped: &'a str, owner: &AuthoredOwner, group: &str) -> Option<&'a str> {
    if !matches!(owner, AuthoredOwner::Group(name) if name.as_ref() == group) {
        return None;
    }
    scoped
        .strip_prefix("group\0")?
        .strip_prefix(group)?
        .strip_prefix('\0')
}

impl Simulation {
    fn capture_group_motion(&self, group: &str) -> Option<Vec<String>> {
        if !valid_group_name(group) {
            return None;
        }
        let mut tokens = vec![VERSION.to_owned()];
        for (key, spec) in &self.authored_bodies {
            let Some(id) = identity(key, &spec.owner, group) else {
                continue;
            };
            let body = self.world.bodies.get(*self.bodies.get(&spec.handle)?)?;
            tokens.extend(["body".into(), id.into(), spec.spec.kind.clone()]);
            flag(&mut tokens, body.is_dynamic());
            if body.is_dynamic() {
                let p = body.translation();
                let q = body.rotation();
                let v = body.linvel();
                let w = body.angvel();
                tokens.extend(
                    [
                        p.x, p.y, p.z, q.x, q.y, q.z, q.w, v.x, v.y, v.z, w.x, w.y, w.z,
                    ]
                    .map(|value| value.to_string()),
                );
            }
        }
        if tokens.len() == 1 {
            return None;
        }
        for (key, link) in &self.authored_joints {
            let Some(id) = identity(key, &link.owner, group) else {
                continue;
            };
            tokens.extend([
                "joint".into(),
                id.into(),
                link.spec.kind.clone(),
                identity(&link.spec.first, &link.owner, group)?.into(),
                identity(&link.spec.second, &link.owner, group)?.into(),
            ]);
            flag(&mut tokens, link.handle.is_some());
            if let Some(handle) = link.handle {
                JointSettings::capture(self, handle)?.encode(&mut tokens);
            }
        }
        Some(tokens)
    }

    fn prepare_group_motion(
        &self,
        group: &str,
        tokens: &[String],
    ) -> Option<(Vec<PreparedBodyMotion>, Vec<JointRestore>)> {
        if !valid_group_name(group) {
            return None;
        }
        let mut fields = Fields(tokens.iter());
        fields.expect(VERSION)?;
        let mut bodies = Vec::new();
        for (key, spec) in &self.authored_bodies {
            let Some(id) = identity(key, &spec.owner, group) else {
                continue;
            };
            fields.expect("body")?;
            fields.expect(id)?;
            fields.expect(&spec.spec.kind)?;
            let body = self.world.bodies.get(*self.bodies.get(&spec.handle)?)?;
            let dynamic = fields.flag()?;
            if dynamic != body.is_dynamic() {
                return None;
            }
            if dynamic {
                bodies.push(self.prepare_body_motion(fields.motion(spec.handle)?)?);
            }
        }
        if fields.0.len() == tokens.len() - 1 {
            return None;
        }
        let mut joints = Vec::new();
        for (key, link) in &self.authored_joints {
            let Some(id) = identity(key, &link.owner, group) else {
                continue;
            };
            fields.expect("joint")?;
            fields.expect(id)?;
            fields.expect(&link.spec.kind)?;
            fields.expect(identity(&link.spec.first, &link.owner, group)?)?;
            fields.expect(identity(&link.spec.second, &link.owner, group)?)?;
            if fields.flag()? {
                let id = link.handle?;
                let entry = self.joints.get(&id)?;
                self.world.impulse_joints.get(entry.handle)?;
                let settings = JointSettings::decode(&mut fields, entry.kind)?;
                joints.push(JointRestore::Live(id, entry.handle, entry.kind, settings));
            } else if let Some(id) = link.handle {
                self.world
                    .impulse_joints
                    .get(self.joints.get(&id)?.handle)?;
                joints.push(JointRestore::Detached(id));
            }
        }
        (fields.0.len() == 0).then_some((bodies, joints))
    }
}

struct Fields<'a>(std::slice::Iter<'a, String>);

impl Fields<'_> {
    fn expect(&mut self, text: &str) -> Option<()> {
        (self.0.next()? == text).then_some(())
    }

    fn flag(&mut self) -> Option<bool> {
        match self.0.next()?.as_str() {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        }
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut values = [0.0_f64; N];
        for value in &mut values {
            *value = self.0.next()?.parse().ok()?;
            if !value.is_finite() {
                return None;
            }
        }
        Some(values)
    }

    fn motion(&mut self, body: i64) -> Option<PhysicsBodyMotion3D> {
        let [x, y, z, qx, qy, qz, qw, vx, vy, vz, wx, wy, wz] = self.numbers()?;
        let length = qx * qx + qy * qy + qz * qz + qw * qw;
        if (length - 1.0).abs() > 0.001 {
            return None;
        }
        Some(PhysicsBodyMotion3D {
            body,
            position: Point3D::new(x, y, z),
            orientation: Quaternion3D::new(qx, qy, qz, qw),
            velocity: Vector3D::new(vx, vy, vz),
            angular_velocity: Vector3D::new(wx, wy, wz),
        })
    }
}

fn flag(tokens: &mut Vec<String>, value: bool) {
    tokens.push(if value { "1" } else { "0" }.into());
}

struct JointSettings {
    limits: Option<[f32; 2]>,
    motor: Option<JointMotor>,
    threshold: JointImpulse,
}

impl JointSettings {
    fn capture(simulation: &Simulation, id: i64) -> Option<Self> {
        let entry = simulation.joints.get(&id)?;
        let data = &simulation.world.impulse_joints.get(entry.handle)?.data;
        Some(Self {
            limits: entry
                .kind
                .limit_axis()
                .and_then(|axis| data.limits(axis))
                .map(|limits| [limits.min, limits.max]),
            motor: entry
                .kind
                .motor_axis()
                .and_then(|axis| data.motor(axis))
                .copied(),
            threshold: simulation
                .breakable_joints
                .get(&id)
                .copied()
                .unwrap_or_default(),
        })
    }

    fn encode(self, tokens: &mut Vec<String>) {
        flag(tokens, self.limits.is_some());
        if let Some(limits) = self.limits {
            tokens.extend(limits.map(|value| value.to_string()));
        }
        flag(tokens, self.motor.is_some());
        if let Some(motor) = self.motor {
            flag(tokens, motor.model == MotorModel::ForceBased);
            tokens.extend(
                [
                    motor.target_pos,
                    motor.target_vel,
                    motor.stiffness,
                    motor.damping,
                    motor.max_force,
                ]
                .map(|value| value.to_string()),
            );
        }
        tokens
            .extend([self.threshold.linear, self.threshold.angular].map(|value| value.to_string()));
    }

    fn decode(fields: &mut Fields<'_>, kind: JointKind) -> Option<Self> {
        let limits = if fields.flag()? {
            let [min, max] = fields.numbers()?.map(|value| value as f32);
            if kind.limit_axis().is_none()
                || !min.is_finite()
                || !max.is_finite()
                || min > max
                || kind == JointKind::Distance && (min < 0.0 || max <= 0.0)
                || kind == JointKind::Revolute
                    && (min < -std::f32::consts::PI || max > std::f32::consts::PI)
            {
                return None;
            }
            Some([min, max])
        } else {
            if kind == JointKind::Distance {
                return None;
            }
            None
        };
        let motor = if fields.flag()? {
            kind.motor_axis()?;
            let model = if fields.flag()? {
                MotorModel::ForceBased
            } else {
                MotorModel::AccelerationBased
            };
            let values = fields.numbers()?.map(|value| value as f32);
            let [target_pos, target_vel, stiffness, damping, max_force] = values;
            if !values.into_iter().all(f32::is_finite)
                || stiffness < 0.0
                || damping < 0.0
                || max_force <= 0.0
            {
                return None;
            }
            Some(JointMotor {
                model,
                target_pos,
                target_vel,
                stiffness,
                damping,
                max_force,
                impulse: 0.0,
            })
        } else {
            None
        };
        let [linear, angular] = fields.numbers()?;
        (linear >= 0.0 && angular >= 0.0).then_some(Self {
            limits,
            motor,
            threshold: JointImpulse { linear, angular },
        })
    }
}

enum JointRestore {
    Live(i64, ImpulseJointHandle, JointKind, JointSettings),
    Detached(i64),
}

impl JointRestore {
    fn install(self, simulation: &mut Simulation) {
        let (id, handle, kind, settings) = match self {
            Self::Live(id, handle, kind, settings) => (id, handle, kind, settings),
            Self::Detached(id) => {
                let _ = simulation.detach_joint(id);
                return;
            }
        };
        let Some(joint) = simulation.world.impulse_joints.get_mut(handle, true) else {
            return;
        };
        joint.impulses = Default::default();
        if let Some(axis) = kind.limit_axis() {
            if let Some(limits) = settings.limits {
                joint.data.set_limits(axis, limits);
                joint.data.limits[axis as usize].impulse = 0.0;
                if kind == JointKind::Distance {
                    joint.data.coupled_axes = distance_coupling(limits[0]);
                    if joint.data.coupled_axes.is_empty() {
                        simulation.bounded_distance_joints.insert(id, handle);
                    } else {
                        simulation.bounded_distance_joints.remove(&id);
                    }
                }
            } else {
                joint.data.limit_axes.remove(axis.into());
            }
        }
        if let Some(axis) = kind.motor_axis() {
            if let Some(motor) = settings.motor {
                joint.data.motor_axes.insert(axis.into());
                joint.data.motors[axis as usize] = motor;
            } else {
                joint.data.motor_axes.remove(axis.into());
            }
        }
        let threshold = settings.threshold;
        if threshold.linear > 0.0 || threshold.angular > 0.0 {
            simulation.breakable_joints.insert(id, threshold);
        } else {
            simulation.breakable_joints.remove(&id);
        }
    }
}
