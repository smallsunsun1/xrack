//! A camera boom anchored to the post-physics pose. Retract immediately
//! on contact and smooth only the outward travel after an obstruction.
use super::*;
use xrack_ecs::Reflect;
use xrack_runtime::{PhysicsCollider3D, PhysicsQueryFilter3D, PhysicsShape3D};

#[derive(Component, Reflect, Clone, Copy, Debug)]
pub struct FollowCamera {
    pub focus_height: f64,
    pub offset: [f64; 3],
    #[inspect(min = 0.01, max = 10.0)]
    pub radius: f64,
    #[inspect(min = 0.01, max = 100.0)]
    pub recovery: f64,
}
impl Default for FollowCamera {
    fn default() -> Self {
        Self {
            focus_height: 1.2,
            offset: [0., 1., -4.],
            radius: 0.15,
            recovery: 8.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct CameraSample {
    pub eye: Point3D,
    pub focus: Point3D,
    pub distance: f64,
    pub blocked: bool,
}

impl PhysicsBridge {
    /// The caller retains the previous distance per camera, never per target.
    pub fn follow_camera(
        &self,
        world: &World,
        target: Entity,
        previous: Option<f64>,
        elapsed: std::time::Duration,
    ) -> Option<CameraSample> {
        if self.space.is_none()
            && let Some(id) = super::spaces::owner(world, target)
        {
            return self
                .worlds
                .get(&id)?
                .follow_camera(world, target, previous, elapsed);
        }
        let camera = world.get::<FollowCamera>(target)?;
        let pose = world.get::<GlobalTransform>(target)?.current;
        let origin = pose.origin();
        let focus = Point3D::new(origin.x, origin.y + camera.focus_height, origin.z);
        let [x, y, z] = camera.offset;
        let arm = pose.map_vector(Vector3D::new(x, y, z));
        let length = arm.x.hypot(arm.y).hypot(arm.z);
        if !length.is_finite()
            || length < 1e-6
            || !focus.y.is_finite()
            || !camera.recovery.is_finite()
            || camera.recovery <= 0.
            || !(0.01..=10.).contains(&camera.radius)
        {
            return None;
        }
        let direction = Vector3D::new(arm.x / length, arm.y / length, arm.z / length);
        let diameter = 2. * camera.radius;
        let shape = PhysicsShape3D::new(
            "sphere",
            Point3D::default(),
            Vector3D::new(diameter, diameter, diameter),
            [0.; 3],
        )?;
        let ignore = self
            .characters
            .get(&target)
            .map(|c| c.handle)
            .or_else(|| self.bodies.get(&target).map(|b| b.id))
            .unwrap_or(0);
        let hit = self.physics.shape_cast(
            focus,
            Vector3D::default(),
            PhysicsCollider3D::from_shapes(vec![shape]),
            direction,
            length,
            PhysicsQueryFilter3D::new(i64::from(u32::MAX), ignore, false),
        );
        let blocked = hit.body != 0;
        let allowed = if blocked {
            (hit.distance - 0.01).clamp(0., length)
        } else {
            length
        };
        let start = previous
            .filter(|v| v.is_finite())
            .unwrap_or(allowed)
            .clamp(0., allowed);
        let distance =
            allowed - (allowed - start) * (-camera.recovery * elapsed.as_secs_f64()).exp();
        Some(CameraSample {
            eye: Point3D::new(
                focus.x + direction.x * distance,
                focus.y + direction.y * distance,
                focus.z + direction.z * distance,
            ),
            focus,
            distance,
            blocked,
        })
    }
}
