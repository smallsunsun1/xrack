//! Bounded fluid loads shared by spatial and planar rigid bodies.

use nalgebra::Vector3;
use rapier3d::prelude::{RigidBody, Vector};

use super::{Load, PhysicsWorld3D, Simulation, vector};
use crate::{Point3D, Vector3D};

pub const MAX_BUOYANCY_SAMPLES: usize = 64;

#[derive(Clone, Copy)]
pub struct PhysicsBuoyancySample3D {
    pub position: Point3D,
    pub height: f64,
    pub volume: f64,
}

#[derive(Clone, Copy)]
pub struct PhysicsFluid3D {
    pub center: Point3D,
    pub size: Vector3D,
    pub density: f64,
    pub drag: f64,
    pub flow: Vector3D,
}

impl PhysicsWorld3D {
    /// Queue buoyancy and drag for the next step and return the submerged
    /// fraction. An invalid body, fluid or sample set returns -1.
    pub fn apply_buoyancy(
        &self,
        body: i64,
        fluid: PhysicsFluid3D,
        samples: impl IntoIterator<Item = PhysicsBuoyancySample3D>,
    ) -> f64 {
        self.queue_load_with(body, |simulation, body| {
            fluid.load(simulation, body, samples)
        })
        .unwrap_or(-1.0)
    }
}

fn wide(value: Vector) -> Vector3<f64> {
    Vector3::new(value.x.into(), value.y.into(), value.z.into())
}

impl PhysicsFluid3D {
    fn load(
        self,
        simulation: &Simulation,
        body: &RigidBody,
        samples: impl IntoIterator<Item = PhysicsBuoyancySample3D>,
    ) -> Option<(Load, f64)> {
        let center = Vector3::new(self.center.x, self.center.y, self.center.z);
        let half = Vector3::new(self.size.x, self.size.y, self.size.z) * 0.5;
        let flow = Vector3::new(self.flow.x, self.flow.y, self.flow.z);
        if !center
            .iter()
            .chain(flow.iter())
            .all(|value| value.is_finite())
            || !half.iter().all(|value| value.is_finite() && *value > 0.0)
            || !self.density.is_finite()
            || self.density <= 0.0
            || !self.drag.is_finite()
            || self.drag < 0.0
        {
            return None;
        }
        let gravity = wide(simulation.world.gravity);
        let mass_center = wide(body.center_of_mass());
        let linear = wide(body.linvel());
        let angular = wide(body.angvel());
        let mut total_volume = 0.0;
        let mut submerged = 0.0;
        let mut buoyancy_torque = Vector3::zeros();
        let mut drag_force = Vector3::zeros();
        let mut drag_torque = Vector3::zeros();
        for (index, sample) in samples.into_iter().enumerate() {
            if index >= MAX_BUOYANCY_SAMPLES
                || !sample.height.is_finite()
                || sample.height <= 0.0
                || !sample.volume.is_finite()
                || sample.volume <= 0.0
            {
                return None;
            }
            let local = vector([sample.position.x, sample.position.y, sample.position.z])?;
            let point = wide(body.position().transform_point(local));
            if !point.iter().all(|value| value.is_finite()) {
                return None;
            }
            total_volume += sample.volume;
            let relative = point - center;
            if relative.x.abs() <= half.x && relative.z.abs() <= half.z {
                let lower = (relative.y - sample.height * 0.5).max(-half.y);
                let upper = (relative.y + sample.height * 0.5).min(half.y);
                let wet = ((upper - lower) / sample.height).clamp(0.0, 1.0) * sample.volume;
                if wet > 0.0 {
                    submerged += wet;
                    let arm = point - mass_center;
                    buoyancy_torque += arm.cross(&(-gravity * (wet * self.density)));
                    let drag = (flow - (linear + angular.cross(&arm))) * wet;
                    drag_force += drag;
                    drag_torque += arm.cross(&drag);
                }
            }
        }
        if !total_volume.is_finite() || total_volume <= 0.0 {
            return None;
        }
        if submerged == 0.0 {
            return Some((Load::default(), 0.0));
        }
        // Integrate linear drag towards the current at the solver's timestep.
        // Spread the body's drag across its probes by their displaced volume.
        let dt = f64::from(simulation.world.integration_parameters.dt);
        let damping = -(-self.drag * dt).exp_m1() / dt;
        let scale = f64::from(body.mass()) / total_volume * damping;
        let force = -gravity * (submerged * self.density) + drag_force * scale;
        let torque = buoyancy_torque + drag_torque * scale;
        let load = Load {
            force: vector([force.x, force.y, force.z])?,
            torque: vector([torque.x, torque.y, torque.z])?,
        };
        Some((load, (submerged / total_volume).min(1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fluid() -> PhysicsFluid3D {
        PhysicsFluid3D {
            center: Point3D::new(0.0, -1.0, 0.0),
            size: Vector3D::new(4.0, 2.0, 4.0),
            density: 2.0,
            drag: 0.0,
            flow: Vector3D::default(),
        }
    }

    fn probe(position: Point3D) -> PhysicsBuoyancySample3D {
        PhysicsBuoyancySample3D {
            position,
            height: 0.5,
            volume: 1.0,
        }
    }

    #[test]
    fn partial_submersion_balances_weight_and_off_center_lift_creates_torque() {
        let world = PhysicsWorld3D::new(Vector3D::new(0.0, -10.0, 0.0), 0.02);
        let body = world.add_box(
            Point3D::default(),
            Vector3D::new(1.0, 1.0, 1.0),
            1.0,
            0.0,
            0.0,
        );
        assert_eq!(
            world.apply_buoyancy(body, fluid(), [probe(Point3D::new(0.4, 0.0, 0.0))]),
            0.5
        );
        assert!(world.step());
        assert!(world.velocity(body).y.abs() < 1e-5);
        assert!(world.angular_velocity(body).z > 0.1);
        assert!(world.step());
        assert!(
            world.velocity(body).y < -0.15,
            "the load is consumed after one step"
        );
    }

    #[test]
    fn invalid_sample_sets_apply_no_partial_load_and_current_drag_requires_immersion() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.02);
        let size = Vector3D::new(1.0, 1.0, 1.0);
        let wet = world.add_box(Point3D::new(0.0, -1.0, 0.0), size, 1.0, 0.0, 0.0);
        let dry = world.add_box(Point3D::new(3.0, -1.0, 0.0), size, 1.0, 0.0, 0.0);
        let fluid = PhysicsFluid3D {
            drag: 10.0,
            flow: Vector3D::new(2.0, 0.0, 0.0),
            ..fluid()
        };
        let sample = probe(Point3D::default());
        let invalid = PhysicsBuoyancySample3D {
            volume: -1.0,
            ..sample
        };
        assert_eq!(world.apply_buoyancy(wet, fluid, [sample, invalid]), -1.0);
        assert_eq!(
            world.apply_buoyancy(wet, fluid, [sample; MAX_BUOYANCY_SAMPLES + 1]),
            -1.0
        );
        assert_eq!(world.apply_buoyancy(dry, fluid, [sample]), 0.0);
        assert!(world.step());
        assert_eq!(world.velocity(wet), Vector3D::default());
        assert_eq!(world.velocity(dry), Vector3D::default());
        assert_eq!(world.apply_buoyancy(wet, fluid, [sample]), 1.0);
        assert!(world.step());
        let speed = world.velocity(wet).x;
        assert!((speed - 2.0 * (1.0 - (-0.2_f64).exp())).abs() < 1e-5);
    }
}
