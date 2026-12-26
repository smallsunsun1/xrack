//! Fixed-step rigid bodies on the gameplay plane. PhysicsWorld2D and the ECS
//! both use the XY Rapier solver with Z translation and X/Y rotations locked.
//! Scene coordinates are XZ in metres. Positive yaw maps to negative roll.
use super::{Collider2D, Footprint, Shape2D};
use crate::{
    GameError,
    map::Placement,
    physics::{Body, CollisionLayers, Contact, Velocity, error},
    transform::{GlobalTransform, LocalTransform, decompose},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};
use xrack_runtime::{
    PhysicsBodyDrive3D, PhysicsBodyMotion3D, PhysicsCollider3D, PhysicsShape3D, PhysicsWorld3D,
    Point3D, Quaternion3D, Transform3D, Vector3D,
};

#[derive(Reflect, Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum BodyKind2D {
    #[inspect(name = "fixed", label = "Static")]
    Fixed,
    #[inspect(name = "kinematic", label = "Kinematic")]
    Kinematic,
    #[default]
    #[inspect(name = "dynamic", label = "Dynamic")]
    Dynamic,
}

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct RigidBody2D {
    pub kind: BodyKind2D,
    #[inspect(label = "Mass (kg)", min = 0.001, max = 100000.0)]
    pub mass: f64,
    #[inspect(min = 0.0, max = 10.0)]
    pub friction: f64,
    #[inspect(min = 0.0, max = 1.0)]
    pub restitution: f64,
    #[inspect(min = 0.0, max = 1000.0)]
    pub damping: f64,
    #[inspect(label="Gravity along +Z (m/s²)",min=-1000.0,max=1000.0)]
    pub gravity: f64,
    pub lock_rotation: bool,
    #[inspect(label = "Continuous collision detection")]
    pub ccd: bool,
    /// Accumulated impulse for the next enabled step. Save it when the
    /// owner suspends between receiving an action and simulating the action.
    pub impulse_x: f64,
    pub impulse_z: f64,
}
impl Default for RigidBody2D {
    fn default() -> Self {
        Self {
            kind: BodyKind2D::Dynamic,
            mass: 1.,
            friction: 0.5,
            restitution: 0.,
            damping: 0.,
            gravity: 0.,
            lock_rotation: false,
            ccd: false,
            impulse_x: 0.,
            impulse_z: 0.,
        }
    }
}
impl RigidBody2D {
    pub fn valid(self) -> bool {
        (0.001..=100000.).contains(&self.mass)
            && (0.0..=10.).contains(&self.friction)
            && (0.0..=1.).contains(&self.restitution)
            && (0.0..=1000.).contains(&self.damping)
            && (-1000.0..=1000.).contains(&self.gravity)
            && [self.impulse_x, self.impulse_z]
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e8)
            && (self.kind == BodyKind2D::Dynamic || self.impulse_x == 0. && self.impulse_z == 0.)
    }
    pub fn queue_impulse(&mut self, [x, z]: [f64; 2]) -> bool {
        let next = Self {
            impulse_x: self.impulse_x + x,
            impulse_z: self.impulse_z + z,
            ..*self
        };
        if self.kind != BodyKind2D::Dynamic || !next.valid() {
            return false;
        }
        *self = next;
        true
    }
}

#[derive(Reflect, Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum JointKind2D {
    #[default]
    #[inspect(name = "fixed", label = "Fixed")]
    Fixed,
    #[inspect(name = "hinge", label = "Hinge")]
    Hinge,
    #[inspect(name = "slider", label = "Slider")]
    Slider,
    #[inspect(name = "distance", label = "Distance")]
    Distance,
}
/// The anchor is a world-axis offset from the target at attachment. Distance
/// constraints join both body origins. Hinge limits use degrees, linear
/// constraints use metres. Set force to zero to disable the motor.
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct Joint2D {
    pub target: EntityRef,
    pub kind: JointKind2D,
    pub anchor_x: f64,
    pub anchor_z: f64,
    #[inspect(label="Slider angle (degrees)",min=-180.0,max=180.0)]
    pub angle: f64,
    pub min: f64,
    pub max: f64,
    pub motor_speed: f64,
    #[inspect(min = 0.0, max = 1000000.0)]
    pub motor_force: f64,
}
impl Default for Joint2D {
    fn default() -> Self {
        Self {
            target: EntityRef::default(),
            kind: JointKind2D::Fixed,
            anchor_x: 0.,
            anchor_z: 0.,
            angle: 0.,
            min: 0.,
            max: 1.,
            motor_speed: 0.,
            motor_force: 0.,
        }
    }
}
impl Joint2D {
    pub fn valid(self) -> bool {
        [
            self.anchor_x,
            self.anchor_z,
            self.angle,
            self.min,
            self.max,
            self.motor_speed,
            self.motor_force,
        ]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1e6)
            && self.min <= self.max
            && (-180.0..=180.).contains(&self.angle)
            && self.motor_force >= 0.
            && (self.motor_force == 0.
                || matches!(self.kind, JointKind2D::Hinge | JointKind2D::Slider))
            && (self.kind != JointKind2D::Distance || self.min >= 0.)
            && (self.kind != JointKind2D::Hinge || self.min >= -180. && self.max <= 180.)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Descriptor {
    rigid: RigidBody2D,
    shape: Footprint,
    layers: CollisionLayers,
}
struct ActiveBody {
    handle: i64,
    spec: Descriptor,
    pose: Transform3D,
    velocity: Velocity,
}

#[derive(Default)]
pub(in crate::physics) struct Plane {
    solver: Option<PhysicsWorld3D>,
    bodies: BTreeMap<Entity, ActiveBody>,
    joints: BTreeMap<Entity, (Joint2D, i64, i64, i64)>,
    touching: BTreeSet<(Entity, Entity)>,
}

#[derive(Clone, Copy, Debug)]
pub struct ConstraintSample2D {
    pub position: f64,
    pub anchors: [[f64; 2]; 2],
    pub linear_impulse: f64,
    pub angular_impulse: f64,
}

fn point(p: Point3D) -> Point3D {
    Point3D::new(p.x, p.z, 0.)
}
fn angle(t: Transform3D) -> f64 {
    let x = t.basis_x();
    x.z.atan2(x.x).to_degrees()
}
fn collider(footprint: Footprint) -> Result<PhysicsCollider3D, GameError> {
    let w = f64::from(footprint.width) * 0.01;
    let h = f64::from(footprint.depth) * 0.01;
    let (name, scale, roll) = match footprint.shape {
        Shape2D::Rectangle => ("box", Vector3D::new(w, h, 0.1), 0.),
        Shape2D::Circle => ("sphere", Vector3D::new(w, w, w), 0.),
        Shape2D::Capsule => (
            "capsule",
            Vector3D::new(w.min(h), w.max(h), w.min(h)),
            if w > h { 90. } else { 0. },
        ),
    };
    let offset = Point3D::new(
        f64::from(footprint.x) * 0.01,
        f64::from(footprint.z) * 0.01,
        0.,
    );
    let shape = PhysicsShape3D::new(
        name,
        offset,
        scale,
        [0., 0., roll - f64::from(footprint.yaw)],
    )
    .ok_or_else(|| error("invalid planar shape"))?;
    Ok(PhysicsCollider3D::from_shapes(vec![shape]))
}
impl Descriptor {
    fn create(self, world: &PhysicsWorld3D, pose: Transform3D) -> Result<i64, GameError> {
        let r = self.rigid;
        let fixed = r.kind == BodyKind2D::Fixed;
        let id = world.add_body(
            point(pose.origin()),
            Vector3D::new(0., 0., angle(pose)),
            collider(self.shape)?,
            if fixed { 0. } else { r.mass },
            r.friction,
            r.restitution,
        );
        if id == 0 {
            return Err(error("failed to create planar rigid body"));
        }
        let configured = world.set_collision_layers(id, self.layers.layer, self.layers.mask)
            && world.set_contact_events(id, true)
            && (fixed
                || (world.set_axis_locks(id, 4, if r.lock_rotation { 7 } else { 3 })
                    && world.set_gravity_scale(id, r.gravity)
                    && world.set_damping(id, r.damping, r.damping)
                    && (!r.ccd || world.set_body_ccd(id, true))));
        if !configured {
            world.remove(id);
            return Err(error("invalid planar body settings"));
        }
        Ok(id)
    }
}
fn plans(w: &World, strict: bool) -> Result<BTreeMap<Entity, (Entity, Joint2D)>, GameError> {
    let mut ids = BTreeMap::new();
    for (e, r) in w.query::<RigidBody2D>() {
        let c = w
            .get::<Collider2D>(e)
            .ok_or_else(|| error("RigidBody2D requires Collider2D"))?;
        if !r.valid() || !c.footprint.valid() || w.has::<Body>(e) {
            return Err(error("invalid or conflicting rigid body"));
        }
        if r.kind == BodyKind2D::Dynamic && w.parent(e).is_some() {
            return Err(error("dynamic planar bodies must be roots"));
        }
        if let Some(p) = w.get::<Placement>(e) {
            ids.insert(p.id, e);
        }
    }
    let mut plans = BTreeMap::new();
    for (e, &joint) in w.query::<Joint2D>() {
        if !joint.valid() {
            return Err(error("invalid planar joint limits or motor"));
        }
        let Some(target) = joint.target.id() else {
            continue;
        };
        let Some(&other) = ids.get(&target) else {
            if strict {
                return Err(error("Joint2D target requires RigidBody2D"));
            }
            continue;
        };
        if crate::physics::spaces::owner(w, e) != crate::physics::spaces::owner(w, other) {
            return Err(error("Joint2D cannot cross physics spaces"));
        }
        if e == other
            || !w.has::<RigidBody2D>(e)
            || ![e, other].iter().any(|&k| {
                w.get::<RigidBody2D>(k)
                    .is_some_and(|r| r.kind == BodyKind2D::Dynamic)
            })
        {
            return Err(error(
                "Joint2D requires two distinct rigid bodies, at least one dynamic",
            ));
        }
        plans.insert(e, (other, joint));
    }
    Ok(plans)
}
pub fn validate_planar_bodies(w: &World) -> Result<(), GameError> {
    plans(w, true).map(drop)
}

mod solve;
#[cfg(test)]
mod tests;
