//! Dynamic body controls shared by the interpreter and AOT runtime.

use std::collections::BTreeSet;

use rapier3d::prelude::{LockedAxes, Pose, RigidBody, RigidBodyHandle, Rotation, Vector};

use super::{PhysicsWorld3D, Simulation, scene_pose, vector};
use crate::{Point3D, Quaternion3D, Vector3D};

const LINEAR_AXES: [LockedAxes; 3] = [
    LockedAxes::TRANSLATION_LOCKED_X,
    LockedAxes::TRANSLATION_LOCKED_Y,
    LockedAxes::TRANSLATION_LOCKED_Z,
];
const ANGULAR_AXES: [LockedAxes; 3] = [
    LockedAxes::ROTATION_LOCKED_X,
    LockedAxes::ROTATION_LOCKED_Y,
    LockedAxes::ROTATION_LOCKED_Z,
];

/// Motion of a dynamic body in a particular world.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhysicsBodyMotion3D {
    pub body: i64,
    pub position: Point3D,
    pub orientation: Quaternion3D,
    pub velocity: Vector3D,
    pub angular_velocity: Vector3D,
}

pub(super) struct PreparedBodyMotion {
    id: i64,
    handle: RigidBodyHandle,
    pose: Pose,
    linear: Vector,
    angular: Vector,
}

impl Simulation {
    pub(super) fn prepare_body_motion(
        &self,
        motion: PhysicsBodyMotion3D,
    ) -> Option<PreparedBodyMotion> {
        let handle = *self.bodies.get(&motion.body)?;
        let body = self.world.bodies.get(handle)?;
        if !body.is_dynamic() {
            return None;
        }
        let position = motion.position;
        let center = vector([position.x, position.y, position.z])?;
        let [x, y, z, w] = motion.orientation.components().map(|value| value as f32);
        let pose = Pose::from_parts(center, Rotation::from_xyzw(x, y, z, w).normalize());
        let locks = body.locked_axes();
        let linear = unlocked_velocity(to_vector(motion.velocity)?, locks, LINEAR_AXES);
        let angular = unlocked_velocity(to_vector(motion.angular_velocity)?, locks, ANGULAR_AXES);
        Some(PreparedBodyMotion {
            id: motion.body,
            handle,
            pose,
            linear,
            angular,
        })
    }

    pub(super) fn install_body_motion(&mut self, prepared: Vec<PreparedBodyMotion>) {
        if prepared.is_empty() {
            return;
        }
        for PreparedBodyMotion {
            id,
            handle,
            pose,
            linear,
            angular,
        } in prepared
        {
            let body = &mut self.world.bodies[handle];
            body.set_position(pose, false);
            body.set_linvel(linear, false);
            body.set_angvel(angular, false);
            Load::default().install(body, true);
            self.queued_loads.remove(&id);
            self.snap_pose_history(id, pose);
        }
        self.invalidate_query_bvh();
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Load {
    pub(super) force: Vector,
    pub(super) torque: Vector,
}

impl Load {
    fn continuous(body: &RigidBody) -> Self {
        Self {
            force: body.user_force(),
            torque: body.user_torque(),
        }
    }

    fn combined(self, other: Self) -> Option<Self> {
        let force = self.force + other.force;
        let torque = self.torque + other.torque;
        (force.is_finite() && torque.is_finite()).then_some(Self { force, torque })
    }

    pub(super) fn install(self, body: &mut RigidBody, wake: bool) {
        body.reset_forces(false);
        body.reset_torques(false);
        body.add_force(self.force, false);
        body.add_torque(self.torque, false);
        if wake {
            body.wake_up(true);
        }
    }
}

impl PhysicsWorld3D {
    /// Apply a force at the center of mass for the next simulation step.
    pub fn apply_force(&self, body: i64, force: Vector3D) -> bool {
        let Some(force) = to_vector(force) else {
            return false;
        };
        self.queue_load(body, |_| Load {
            force,
            torque: Vector::ZERO,
        })
    }

    /// Apply a force at a world-space point for the next simulation step.
    pub fn apply_force_at(&self, body: i64, force: Vector3D, point: Point3D) -> bool {
        let (Some(force), Some(point)) = (to_vector(force), vector([point.x, point.y, point.z]))
        else {
            return false;
        };
        self.queue_load(body, |body| Load {
            force,
            torque: (point - body.center_of_mass()).cross(force),
        })
    }

    pub fn apply_torque(&self, body: i64, torque: Vector3D) -> bool {
        let Some(torque) = to_vector(torque) else {
            return false;
        };
        self.queue_load(body, |_| Load {
            force: Vector::ZERO,
            torque,
        })
    }

    /// Replace the world-space force and torque used at every subsequent step.
    pub fn set_continuous_load(&self, body: i64, force: Vector3D, torque: Vector3D) -> bool {
        let (Some(force), Some(torque)) = (to_vector(force), to_vector(torque)) else {
            return false;
        };
        self.update(|simulation| {
            let load = Load { force, torque };
            load.combined(
                simulation
                    .queued_loads
                    .get(&body)
                    .copied()
                    .unwrap_or_default(),
            )?;
            let body = simulation.dynamic_body_mut(body)?;
            if load != Load::continuous(body) {
                load.install(body, true);
            }
            Some(())
        })
        .is_some()
    }

    /// Clear both the queued and continuous forces and torques.
    pub fn clear_forces(&self, body: i64) -> bool {
        self.update(|simulation| {
            let rigid = simulation.dynamic_body_mut(body)?;
            if Load::continuous(rigid) != Load::default() {
                Load::default().install(rigid, true);
            }
            simulation.queued_loads.remove(&body);
            Some(())
        })
        .is_some()
    }

    pub fn apply_impulse(&self, body: i64, impulse: Vector3D) -> bool {
        let Some(impulse) = to_vector(impulse) else {
            return false;
        };
        self.update_dynamic(body, |body| body.apply_impulse(impulse, true))
    }

    /// Apply an impulse at a world-space point, changing linear and angular momentum.
    pub fn apply_impulse_at(&self, body: i64, impulse: Vector3D, point: Point3D) -> bool {
        let (Some(impulse), Some(point)) =
            (to_vector(impulse), vector([point.x, point.y, point.z]))
        else {
            return false;
        };
        self.update(|simulation| {
            let body = simulation.dynamic_body_mut(body)?;
            if !(point - body.center_of_mass()).cross(impulse).is_finite() {
                return None;
            }
            body.apply_impulse_at_point(impulse, point, true);
            Some(())
        })
        .is_some()
    }

    pub fn apply_torque_impulse(&self, body: i64, impulse: Vector3D) -> bool {
        let Some(impulse) = to_vector(impulse) else {
            return false;
        };
        self.update_dynamic(body, |body| body.apply_torque_impulse(impulse, true))
    }

    pub fn set_linear_velocity(&self, body: i64, velocity: Vector3D) -> bool {
        let Some(velocity) = to_vector(velocity) else {
            return false;
        };
        self.update_dynamic(body, |body| {
            body.set_linvel(
                unlocked_velocity(velocity, body.locked_axes(), LINEAR_AXES),
                true,
            );
        })
    }

    /// Set the world XYZ angular velocity in radians per second.
    pub fn set_angular_velocity(&self, body: i64, velocity: Vector3D) -> bool {
        let Some(velocity) = to_vector(velocity) else {
            return false;
        };
        self.update_dynamic(body, |body| {
            body.set_angvel(
                unlocked_velocity(velocity, body.locked_axes(), ANGULAR_AXES),
                true,
            );
        })
    }

    pub fn angular_velocity(&self, body: i64) -> Vector3D {
        self.body_velocity(body)
            .map(|velocity| super::contacts::as_vector(velocity.angvel))
            .unwrap_or_default()
    }

    pub fn is_dynamic(&self, body: i64) -> bool {
        self.read(body, RigidBody::is_dynamic).unwrap_or(false)
    }

    pub fn orientation(&self, body: i64) -> Quaternion3D {
        self.read(body, |body| {
            let q = body.rotation();
            Quaternion3D::new(q.x.into(), q.y.into(), q.z.into(), q.w.into())
        })
        .unwrap_or_default()
    }

    /// Restore selected dynamic bodies atomically. Clears their forces and interpolation history.
    pub fn restore_motion(&self, motions: &[PhysicsBodyMotion3D]) -> bool {
        self.update_selectively(|simulation| {
            let mut seen = BTreeSet::new();
            let prepared = motions
                .iter()
                .map(|motion| {
                    if !seen.insert(motion.body) {
                        return None;
                    }
                    simulation.prepare_body_motion(*motion)
                })
                .collect::<Option<Vec<_>>>()?;
            let changed = !prepared.is_empty();
            simulation.install_body_motion(prepared);
            Some(((), changed))
        })
        .is_some()
    }

    /// Move a dynamic body directly to a pose and reset its velocities and loads.
    pub fn reset_body(&self, body: i64, center: Point3D, rotation: Vector3D) -> bool {
        let Some(pose) = scene_pose(center, rotation) else {
            return false;
        };
        self.update(|simulation| {
            let rigid = simulation.dynamic_body_mut(body)?;
            rigid.set_position(pose, false);
            rigid.set_linvel(Vector::ZERO, false);
            rigid.set_angvel(Vector::ZERO, false);
            Load::default().install(rigid, true);
            simulation.queued_loads.remove(&body);
            simulation.snap_pose_history(body, pose);
            simulation.invalidate_query_bvh();
            Some(())
        })
        .is_some()
    }

    /// Move a free dynamic body, rotating its orientation and velocities by a world-space delta.
    /// Reject occupied destinations without changing pose, velocity or loads.
    pub fn warp_body(&self, body: i64, center: Point3D, delta: Quaternion3D) -> bool {
        self.warp_body_through(body, center, delta, center)
    }

    /// Also test the exit segment before committing the destination.
    pub fn warp_body_through(
        &self,
        body: i64,
        center: Point3D,
        delta: Quaternion3D,
        arrival: Point3D,
    ) -> bool {
        let (Some(center), Some(arrival)) = (
            vector([center.x, center.y, center.z]),
            vector([arrival.x, arrival.y, arrival.z]),
        ) else {
            return false;
        };
        let [x, y, z, w] = delta.components().map(|component| component as f32);
        let delta = Rotation::from_xyzw(x, y, z, w).normalize();
        self.update(|simulation| {
            let handle = *simulation.bodies.get(&body)?;
            let world = &simulation.world;
            let rigid = world.bodies.get(handle)?;
            if !rigid.is_dynamic()
                || !rigid.is_enabled()
                || world
                    .impulse_joints
                    .attached_joints(handle)
                    .next()
                    .is_some()
                || world
                    .multibody_joints
                    .attached_joints(handle)
                    .next()
                    .is_some()
            {
                return None;
            }
            let pose = Pose::from_parts(center, (delta * rigid.position().rotation).normalize());
            let locks = rigid.locked_axes();
            let linear = unlocked_velocity(delta * rigid.linvel(), locks, LINEAR_AXES);
            let angular = unlocked_velocity(delta * rigid.angvel(), locks, ANGULAR_AXES);
            if !linear.is_finite()
                || !angular.is_finite()
                || !simulation.body_can_arrive(handle, pose, arrival)
            {
                return None;
            }
            let rigid = simulation.world.bodies.get_mut(handle)?;
            rigid.set_position(pose, true);
            rigid.set_linvel(linear, true);
            rigid.set_angvel(angular, true);
            simulation.snap_pose_history(body, pose);
            simulation.invalidate_query_bvh();
            Some(())
        })
        .is_some()
    }

    pub fn set_gravity_scale(&self, body: i64, scale: f64) -> bool {
        let scale = scale as f32;
        scale.is_finite() && self.update_dynamic(body, |body| body.set_gravity_scale(scale, true))
    }

    pub fn set_damping(&self, body: i64, linear: f64, angular: f64) -> bool {
        let (linear, angular) = (linear as f32, angular as f32);
        if !(linear.is_finite() && angular.is_finite() && linear >= 0.0 && angular >= 0.0) {
            return false;
        }
        self.update_dynamic(body, |body| {
            body.set_linear_damping(linear);
            body.set_angular_damping(angular);
        })
    }

    /// Lock translation and rotation about world axes. Each mask uses X=1, Y=2, Z=4.
    pub fn set_axis_locks(&self, body: i64, linear: i64, angular: i64) -> bool {
        let Some(locks) = axis_locks(linear, angular) else {
            return false;
        };
        self.update_dynamic(body, |body| install_axis_locks(body, locks))
    }

    pub fn is_sleeping(&self, body: i64) -> bool {
        self.read(body, |body| body.is_dynamic() && body.is_sleeping())
            .unwrap_or_default()
    }

    fn update_dynamic(&self, body: i64, update: impl FnOnce(&mut RigidBody)) -> bool {
        self.update(|simulation| {
            update(simulation.dynamic_body_mut(body)?);
            Some(())
        })
        .is_some()
    }

    fn queue_load(&self, id: i64, make_load: impl FnOnce(&RigidBody) -> Load) -> bool {
        self.queue_load_with(id, |_, body| Some((make_load(body), ())))
            .is_some()
    }

    pub(super) fn queue_load_with<T>(
        &self,
        id: i64,
        make_load: impl FnOnce(&Simulation, &RigidBody) -> Option<(Load, T)>,
    ) -> Option<T> {
        let mut simulation = self.0.as_ref()?.state.try_borrow_mut().ok()?;
        let body = simulation.world.bodies.get(*simulation.bodies.get(&id)?)?;
        if !body.is_dynamic() {
            return None;
        }
        let (load, result) = make_load(&simulation, body)?;
        simulation.add_queued_load(id, load)?;
        Some(result)
    }
}

pub(super) fn axis_locks(linear: i64, angular: i64) -> Option<LockedAxes> {
    if !(0..=7).contains(&linear) || !(0..=7).contains(&angular) {
        return None;
    }
    let mut locks = LockedAxes::empty();
    for (index, axis) in LINEAR_AXES.into_iter().chain(ANGULAR_AXES).enumerate() {
        locks.set(axis, (linear | (angular << 3)) & (1 << index) != 0);
    }
    Some(locks)
}

fn unlocked_velocity(mut velocity: Vector, locks: LockedAxes, axes: [LockedAxes; 3]) -> Vector {
    for (index, axis) in axes.into_iter().enumerate() {
        if locks.contains(axis) {
            velocity[index] = 0.0;
        }
    }
    velocity
}

pub(super) fn install_axis_locks(body: &mut RigidBody, locks: LockedAxes) {
    let previously_locked_rotation = body.locked_axes().intersects(LockedAxes::ROTATION_LOCKED);
    body.set_locked_axes(locks, true);
    // Rapier's gyroscopic pass can restore velocity on locked rotation axes.
    if locks.intersects(LockedAxes::ROTATION_LOCKED) {
        body.enable_gyroscopic_forces(false);
    } else if previously_locked_rotation {
        body.enable_gyroscopic_forces(true);
    }
    if body.is_dynamic() {
        // Rapier applies the new effective mass to future forces. Remove motion
        // already present on the locked axes, keeping the free components.
        body.set_linvel(unlocked_velocity(body.linvel(), locks, LINEAR_AXES), true);
        body.set_angvel(unlocked_velocity(body.angvel(), locks, ANGULAR_AXES), true);
    }
}

impl Simulation {
    pub(super) fn add_queued_load(&mut self, id: i64, load: Load) -> Option<()> {
        let body = self.world.bodies.get(*self.bodies.get(&id)?)?;
        let queued = self
            .queued_loads
            .get(&id)
            .copied()
            .unwrap_or_default()
            .combined(load)?;
        queued.combined(Load::continuous(body))?;
        if queued == Load::default() {
            self.queued_loads.remove(&id);
        } else {
            self.queued_loads.insert(id, queued);
        }
        Some(())
    }

    fn dynamic_body_mut(&mut self, id: i64) -> Option<&mut RigidBody> {
        self.body_mut(id).filter(|body| body.is_dynamic())
    }

    pub(super) fn apply_queued_loads(&mut self) {
        for (id, queued) in &mut self.queued_loads {
            if let Some(body) = self
                .bodies
                .get(id)
                .and_then(|handle| self.world.bodies.get_mut(*handle))
            {
                let continuous = Load::continuous(body);
                body.add_force(queued.force, false);
                body.add_torque(queued.torque, false);
                body.wake_up(true);
                // Reuse the entry to store what must be restored after solving.
                *queued = continuous;
            }
        }
    }

    pub(super) fn restore_continuous_loads(&mut self) {
        for (id, continuous) in &self.queued_loads {
            if let Some(body) = self
                .bodies
                .get(id)
                .and_then(|handle| self.world.bodies.get_mut(*handle))
            {
                continuous.install(body, false);
            }
        }
        self.queued_loads.clear();
    }
}

fn to_vector(value: Vector3D) -> Option<Vector> {
    vector([value.x, value.y, value.z])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_motion_validates_the_whole_batch_then_snaps_pose_and_clears_loads() {
        let zero = Vector3D::default();
        let origin = Point3D::default();
        let world = PhysicsWorld3D::new(zero, 0.1);
        let first = world.add_sphere(origin, 0.25, 1.0, 0.0, 0.0);
        let second = world.add_sphere(Point3D::new(8.0, 0.0, 0.0), 0.25, 1.0, 0.0, 0.0);
        let fixed = world.add_sphere(Point3D::new(-8.0, 0.0, 0.0), 0.25, 0.0, 0.0, 0.0);
        let removed = world.add_sphere(Point3D::new(5.0, 0.0, 0.0), 0.25, 1.0, 0.0, 0.0);
        assert!(world.remove(removed));
        assert!(world.is_dynamic(first));
        assert!(!world.is_dynamic(fixed));
        assert!(!world.is_dynamic(removed));
        assert!(world.set_pose_interpolation(first, true));
        assert_eq!(world.advance(0.05, 1), 0);
        let force = Vector3D::new(100.0, 0.0, 0.0);
        assert!(world.set_continuous_load(first, force, force));
        assert!(world.apply_force(first, force));
        let motion = PhysicsBodyMotion3D {
            body: first,
            position: Point3D::new(3.0, 3.0, 0.0),
            orientation: Quaternion3D::from_euler(Vector3D::new(12.0, 35.0, 85.0)),
            velocity: Vector3D::new(2.0, 0.0, 0.0),
            angular_velocity: Vector3D::new(0.0, 0.0, 1.0),
        };
        for invalid in [
            motion,
            PhysicsBodyMotion3D {
                body: fixed,
                ..motion
            },
            PhysicsBodyMotion3D {
                body: removed,
                ..motion
            },
            PhysicsBodyMotion3D {
                body: second,
                velocity: Vector3D::new(f64::NAN, 0.0, 0.0),
                ..motion
            },
        ] {
            assert!(!world.restore_motion(&[motion, invalid]));
            assert_eq!(world.position(first), origin);
            assert_eq!(world.velocity(first), zero);
            assert_eq!(world.orientation(first), Quaternion3D::IDENTITY);
        }
        let ray = || {
            world
                .ray_cast(
                    Point3D::new(3.0, 3.0, -2.0),
                    Vector3D::new(0.0, 0.0, 1.0),
                    4.0,
                    0xffff_ffff,
                    0,
                    false,
                )
                .body
        };
        assert_eq!(ray(), 0);
        let second_motion = PhysicsBodyMotion3D {
            body: second,
            position: Point3D::new(8.0, 3.0, 0.0),
            ..motion
        };
        assert!(world.restore_motion(&[motion, second_motion]));
        assert_eq!(world.position(second), second_motion.position);
        assert_eq!(world.interpolated_position(first), motion.position);
        assert_eq!(world.velocity(first), motion.velocity);
        assert_eq!(world.angular_velocity(first), motion.angular_velocity);
        for (actual, expected) in world
            .orientation(first)
            .components()
            .into_iter()
            .zip(motion.orientation.components())
        {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert_eq!(ray(), first);
        assert_eq!(world.step_count(), 0);
        assert!(world.step());
        assert_eq!(world.velocity(first), motion.velocity);
        assert!((world.angular_velocity(first).z - 1.0).abs() < 1e-5);
        assert!((world.position(first).x - 3.2).abs() < 1e-5);
    }

    #[test]
    fn warp_checks_actual_placement_and_keeps_dynamics_and_history() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let origin = Point3D::default();
        let destination = Point3D::new(5.0, 0.0, 0.0);
        let zero = Vector3D::default();
        let mover = world.add_sphere(origin, 0.2, 1.0, 0.0, 0.0);
        let wall = world.add_box(destination, Vector3D::new(1.0, 1.0, 1.0), 0.0, 0.0, 0.0);
        let sensor = world.add_box_trigger(destination, Vector3D::new(1.0, 1.0, 1.0), zero);
        assert!(sensor > 0);
        assert!(world.set_pose_interpolation(mover, true));
        assert!(world.set_linear_velocity(mover, Vector3D::new(2.0, 0.0, 0.0)));
        assert_eq!(world.advance(0.05, 1), 0);
        let turn = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), 90.0);
        assert!(!world.warp_body(mover, destination, turn));
        assert_eq!(world.position(mover), origin);
        assert_eq!(world.velocity(mover), Vector3D::new(2.0, 0.0, 0.0));

        assert!(world.remove(wall));
        let barrier = world.add_box(
            Point3D::new(4.0, 0.0, 0.0),
            Vector3D::new(0.05, 1.0, 1.0),
            0.0,
            0.0,
            0.0,
        );
        assert!(!world.warp_body_through(mover, destination, turn, Point3D::new(3.0, 0.0, 0.0)));
        assert_eq!(world.position(mover), origin);
        assert!(world.remove(barrier));
        let support = world.add_box(
            Point3D::new(5.0, -0.7, 0.0),
            Vector3D::new(1.0, 1.0, 1.0),
            0.0,
            0.0,
            0.0,
        );
        assert!(support > 0);
        assert!(world.set_angular_velocity(mover, Vector3D::new(1.0, 0.0, 0.0)));
        assert!(world.set_continuous_load(mover, Vector3D::new(1.0, 0.0, 0.0), zero));
        assert!(world.apply_force(mover, Vector3D::new(2.0, 0.0, 0.0)));
        assert!(world.warp_body(mover, destination, turn));
        assert_eq!(world.position(mover), destination);
        assert_eq!(world.interpolated_position(mover), destination);
        assert!((world.velocity(mover).y - 2.0).abs() < 1e-5);
        assert!((world.angular_velocity(mover).y - 1.0).abs() < 1e-5);
        assert!((world.rotation(mover).z - 90.0).abs() < 1e-3);
        assert!(world.step());
        assert!((world.velocity(mover).x - 0.3).abs() < 1e-5);
        assert!(world.step());
        assert!((world.velocity(mover).x - 0.4).abs() < 1e-5);

        let joint = world.add_fixed_joint(mover, support, destination);
        assert!(joint > 0);
        assert!(!world.warp_body(mover, origin, Quaternion3D::IDENTITY));
    }

    #[test]
    fn temporary_loads_add_to_continuous_loads_and_expire_after_one_step() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.05);
        let zero = Vector3D::default();
        let body = world.add_sphere(Point3D::default(), 0.4, 2.0, 0.0, 0.0);
        assert!(world.set_continuous_load(body, Vector3D::new(4.0, 0.0, 0.0), zero));
        assert!(world.apply_force(body, Vector3D::new(6.0, 0.0, 0.0)));
        assert!(world.apply_force(body, Vector3D::new(2.0, 0.0, 0.0)));
        assert!(world.apply_torque(body, Vector3D::new(0.0, 0.0, 1.0)));
        assert_eq!(world.velocity(body), zero);
        assert_eq!(world.angular_velocity(body), zero);
        assert!(world.step());
        assert!((world.velocity(body).x - 0.3).abs() < 1e-5);
        let angular = world.angular_velocity(body).z;
        assert!(angular > 0.2);
        assert!(world.step());
        assert!((world.velocity(body).x - 0.4).abs() < 1e-5);
        assert!((world.angular_velocity(body).z - angular).abs() < 1e-5);
        assert!(world.apply_force(body, Vector3D::new(6.0, 0.0, 0.0)));
        assert!(world.clear_forces(body));
        assert!(world.step());
        assert!((world.velocity(body).x - 0.4).abs() < 1e-5);
    }

    #[test]
    fn off_center_loads_spin_the_body_and_reset_clears_all_motion() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.05);
        let zero = Vector3D::default();
        let center = Point3D::default();
        let body = world.add_box(center, Vector3D::new(1.0, 1.0, 1.0), 2.0, 0.0, 0.0);
        let fixed = world.add_sphere(Point3D::new(4.0, 0.0, 0.0), 1.0, 0.0, 0.0, 0.0);
        let push = Vector3D::new(4.0, 0.0, 0.0);
        assert!(!world.apply_force(fixed, push));
        assert!(!world.reset_body(fixed, center, zero));
        assert!(!world.apply_torque(body, Vector3D::new(f64::NAN, 0.0, 0.0)));
        assert!(world.apply_impulse_at(body, push, Point3D::new(0.0, 0.5, 0.0)));
        assert!((world.velocity(body).x - 2.0).abs() < 1e-6);
        assert!(world.angular_velocity(body).z < -1.0);
        assert!(world.apply_torque_impulse(body, Vector3D::new(0.0, 0.0, 1.0)));
        let reset_to = Point3D::new(1.0, 2.0, 3.0);
        assert!(world.set_continuous_load(body, push, push));
        assert!(world.apply_force_at(body, push, Point3D::new(0.0, 0.5, 0.0)));
        assert!(world.reset_body(body, reset_to, Vector3D::new(0.0, 0.0, 30.0)));
        assert_eq!(world.position(body), reset_to);
        assert_eq!(world.velocity(body), zero);
        assert_eq!(world.angular_velocity(body), zero);
        assert!(world.step());
        assert_eq!(world.position(body), reset_to);
        assert!((world.rotation(body).z - 30.0).abs() < 1e-4);
        assert!(world.apply_force_at(body, push, Point3D::new(1.0, 2.5, 3.0)));
        assert!(world.step());
        assert!(world.angular_velocity(body).z < -0.1);
    }

    #[test]
    fn gravity_damping_and_axis_locks_are_per_body() {
        let world = PhysicsWorld3D::new(Vector3D::new(0.0, -10.0, 0.0), 0.05);
        let origin = Point3D::default();
        let zero = Vector3D::default();
        let body = world.add_sphere(origin, 0.5, 1.0, 0.0, 0.0);
        assert!(!world.set_axis_locks(body, 8, 0));
        assert!(!world.set_damping(body, -1.0, 0.0));
        assert!(world.set_gravity_scale(body, -0.5));
        assert!(world.step());
        assert!((world.velocity(body).y - 0.25).abs() < 1e-5);
        assert!(world.reset_body(body, origin, zero));
        assert!(world.set_gravity_scale(body, 0.0));
        assert!(world.set_damping(body, 10.0, 10.0));
        assert!(world.set_axis_locks(body, 2, 5));
        assert!(world.apply_impulse(body, Vector3D::new(5.0, 5.0, 0.0)));
        assert!(world.apply_torque_impulse(body, Vector3D::new(1.0, 1.0, 1.0)));
        assert!(world.step());
        let velocity = world.velocity(body);
        let angular = world.angular_velocity(body);
        assert!(
            velocity.x > 0.0 && velocity.x < 5.0 && velocity.y.abs() < 1e-6,
            "{velocity:?}"
        );
        assert!(
            angular.y > 0.0 && angular.y < 10.0 && angular.x.abs() < 1e-6 && angular.z.abs() < 1e-6,
            "{angular:?}"
        );
        assert!(world.set_axis_locks(body, 0, 0));
        assert!(world.reset_body(body, origin, zero));
        assert!(world.set_damping(body, 0.0, 0.0));
        assert!(world.set_linear_velocity(body, Vector3D::new(2.0, 0.0, 0.0)));
        assert!(world.set_angular_velocity(body, Vector3D::new(0.0, 0.0, std::f64::consts::PI)));
        assert!(world.step());
        assert!((world.position(body).x - 0.1).abs() < 1e-6);
        assert!((world.rotation(body).z - 9.0).abs() < 0.1);
    }

    #[test]
    fn queued_force_wakes_a_sleeping_body_when_stepped() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let body = world.add_sphere(Point3D::default(), 0.5, 1.0, 0.0, 0.0);
        for _ in 0..240 {
            assert!(world.step());
        }
        assert!(world.is_sleeping(body));
        assert!(world.apply_force(body, Vector3D::new(8.0, 0.0, 0.0)));
        assert!(world.is_sleeping(body));
        assert!(world.step());
        assert!(!world.is_sleeping(body));
        assert!(world.velocity(body).x > 0.1);
    }
}
