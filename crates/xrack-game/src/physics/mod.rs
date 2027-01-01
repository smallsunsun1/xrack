//! Host-local Rapier bindings. Authoritative bodies live independently of
//! visibility filters. Components contain descriptors and entity references.
use crate::{
    FixedTime, GameError, GameHost,
    transform::{GlobalTransform, LocalTransform, decompose},
};
use std::collections::{BTreeMap, BTreeSet};
use xrack_ecs::{Component, Entity, World};
use xrack_runtime::{
    PhysicsBodyDrive3D, PhysicsBodyMotion3D, PhysicsWorld3D,
    scene3d::{Point3D, Transform3D, Vector3D},
};

mod camera;
mod character;
pub(crate) mod checkpoint;
mod probes;
pub use camera::{CameraSample, FollowCamera};
pub use character::{
    CharacterEvent, CharacterHit, CharacterStatus, JumpKind, JumpTrace, MotorOptions,
};
pub use probes::{Area3D, AreaEvent3D, RayCast3D, RayChanged3D, RayHit3D, VolumeShape};
mod fracture;
mod layers;
pub use layers::{AreaPhase, CollisionLayers, CollisionObject, RayFilter};
mod motors;
pub(crate) mod planar;
pub use planar::*;
mod seats;
mod spaces;
pub use fracture::*;
pub use motors::{CharacterMotor, Grounding, Tires, Vehicle, Wheel, WheelState};
pub use seats::{Cabin, Rider, Seat, SeatChanged, validate_seats};
pub use spaces::PhysicsSpace;
pub(crate) use spaces::assign as assign_spaces;
pub(crate) fn same_space(w: &World, a: Entity, b: Entity) -> bool {
    spaces::owner(w, a) == spaces::owner(w, b)
}

/// Immutable prepared compound or mesh colliders override Body's proxy shape.
/// Replacing this shared slice rebuilds the corresponding Rapier body.
#[derive(Component, Clone)]
pub struct Colliders(pub std::sync::Arc<[xrack_runtime::PhysicsShape3D]>);
impl PartialEq for Colliders {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Box(Vector3D),
    Sphere(f64),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyMode {
    Fixed,
    Kinematic,
    Dynamic { mass: f64 },
}
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub mode: BodyMode,
    pub shape: Shape,
    pub friction: f64,
    pub restitution: f64,
    pub ccd: bool,
}
impl Body {
    pub fn new(mode: BodyMode, shape: Shape) -> Self {
        Self {
            mode,
            shape,
            friction: 0.5,
            restitution: 0.,
            ccd: false,
        }
    }
}
#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Velocity {
    pub linear: Vector3D,
    pub angular: Vector3D,
}
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub first: Entity,
    pub second: Entity,
    pub anchor: Point3D,
    pub spherical: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contact {
    pub a: Entity,
    pub b: Entity,
    pub touching: bool,
}

struct Bound {
    layers: CollisionLayers,
    custom: Option<Colliders>,
    id: i64,
    spec: Body,
    pose: Transform3D,
    velocity: Velocity,
}
/// One bridge per simulation. Dynamic bodies must be roots. Collider sizes
/// are in world units. Put arbitrary visual scale on child entities.
pub struct PhysicsBridge {
    gravity: Vector3D,
    space: Option<Entity>,
    worlds: BTreeMap<Entity, PhysicsBridge>,
    plane: planar::Plane,
    physics: PhysicsWorld3D,
    simultaneous: bool,
    character_worker_limit: Option<std::num::NonZeroUsize>,
    step: std::time::Duration,
    characters: BTreeMap<Entity, motors::CharacterBinding>,
    bodies: BTreeMap<Entity, Bound>,
    joints: BTreeMap<Entity, (Joint, i64, i64, i64)>,
    touching: BTreeSet<(Entity, Entity)>,
    sensors: BTreeMap<Entity, probes::Sensor>,
}

fn error(message: &str) -> GameError {
    GameError::Host(message.to_string())
}
impl PhysicsBridge {
    pub fn new(gravity: Vector3D, delta: std::time::Duration) -> Result<Self, GameError> {
        if delta.is_zero() {
            return Err(GameError::InvalidStep);
        }
        let physics = PhysicsWorld3D::new(gravity, delta.as_secs_f64());
        Ok(Self {
            gravity,
            space: None,
            worlds: BTreeMap::new(),
            physics,
            plane: Default::default(),
            simultaneous: false,
            character_worker_limit: None,
            step: delta,
            characters: BTreeMap::new(),
            bodies: BTreeMap::new(),
            joints: BTreeMap::new(),
            touching: BTreeSet::new(),
            sensors: BTreeMap::new(),
        })
    }
    /// Resolve large groups of character motors against a common pose
    /// snapshot. Keep this off if characters ride on one another.
    pub fn set_simultaneous_characters(&mut self, enabled: bool) {
        self.simultaneous = enabled;
    }

    /// Bound concurrent character sweeps, including the caller. Applies
    /// only when simultaneous characters are enabled. None uses the normal
    /// ECS scheduler. Each simulation can choose its own budget.
    pub fn set_character_worker_limit(&mut self, limit: Option<std::num::NonZeroUsize>) {
        self.character_worker_limit = limit;
    }

    pub fn body_count(&self) -> usize {
        self.bodies.len()
            + self.characters.len()
            + self.plane.counts().0
            + self.worlds.values().map(Self::body_count).sum::<usize>()
    }
    pub fn joint_count(&self) -> usize {
        self.joints.len()
            + self.plane.counts().1
            + self.worlds.values().map(Self::joint_count).sum::<usize>()
    }
    pub fn planar_counts(&self) -> (usize, usize) {
        self.worlds.values().fold(self.plane.counts(), |(a, b), s| {
            let (x, y) = s.plane.counts();
            (a + x, b + y)
        })
    }
    pub fn joint_2d(&self, entity: Entity) -> Option<ConstraintSample2D> {
        self.plane
            .sample(entity)
            .or_else(|| self.worlds.values().find_map(|s| s.plane.sample(entity)))
    }
    fn create(
        &self,
        spec: Body,
        pose: Transform3D,
        custom: Option<&Colliders>,
    ) -> Result<i64, GameError> {
        let mass = match spec.mode {
            BodyMode::Fixed => 0.,
            BodyMode::Kinematic => 1.,
            BodyMode::Dynamic { mass } if mass.is_finite() && mass > 0. => mass,
            _ => return Err(error("invalid dynamic mass")),
        };
        let p = pose.origin();
        let id = if let Some(parts) = custom {
            self.physics.add_body(
                p,
                Vector3D::default(),
                xrack_runtime::PhysicsCollider3D::from_shapes(parts.0.to_vec()),
                mass,
                spec.friction,
                spec.restitution,
            )
        } else {
            match spec.shape {
                Shape::Box(size) => {
                    self.physics
                        .add_box(p, size, mass, spec.friction, spec.restitution)
                }
                Shape::Sphere(r) => {
                    self.physics
                        .add_sphere(p, r, mass, spec.friction, spec.restitution)
                }
            }
        };
        if id == 0 {
            return Err(error("invalid rigid body"));
        }
        if !self.physics.set_contact_events(id, true)
            || (spec.ccd && !self.physics.set_body_ccd(id, true))
        {
            self.physics.remove(id);
            return Err(error("invalid collision settings"));
        }
        Ok(id)
    }

    fn reconcile(&mut self, w: &World) -> Result<(), GameError> {
        self.bodies.retain(|&id, b| {
            if spaces::owner(w, id) == self.space
                && w.get::<Body>(id) == Some(&b.spec)
                && w.get::<Colliders>(id) == b.custom.as_ref()
                && w.has::<GlobalTransform>(id)
            {
                return true;
            }
            self.physics.remove(b.id);
            false
        });
        let mut targets = Vec::new();
        for (id, &spec) in w.ordered::<Body>() {
            if spaces::owner(w, id) != self.space {
                continue;
            }
            let pose = w
                .get::<GlobalTransform>(id)
                .ok_or_else(|| error("body needs a local transform"))?
                .current;
            let (orientation, s) =
                decompose(pose).ok_or_else(|| error("singular or sheared body"))?;
            if [s.x, s.y, s.z].iter().any(|v| (v - 1.).abs() > 1e-6) {
                return Err(error("a rigid body needs unit scale"));
            }
            if matches!(spec.mode, BodyMode::Dynamic { .. }) && w.parent(id).is_some() {
                return Err(error("dynamic body must be a root"));
            }
            if spec.mode == BodyMode::Fixed
                && (matches!(spec.shape, Shape::Box(_)) || w.has::<Colliders>(id))
                && orientation.w().abs() < 1. - 1e-9
            {
                return Err(error("fixed boxes must be axis aligned"));
            }
            let velocity = w.get::<Velocity>(id).copied().unwrap_or_default();
            let old = self.bodies.get(&id);
            let replace = old.is_none_or(|b| spec.mode == BodyMode::Fixed && b.pose != pose);
            let handle = if replace {
                self.create(spec, pose, w.get::<Colliders>(id))?
            } else {
                self.bodies[&id].id
            };
            let layers = CollisionLayers::of(w, id);
            if (replace || old.is_none_or(|b| b.layers != layers))
                && !self
                    .physics
                    .set_collision_layers(handle, layers.layer, layers.mask)
            {
                if replace {
                    self.physics.remove(handle);
                }
                return Err(error("invalid body collision layers"));
            }
            match spec.mode {
                BodyMode::Dynamic { .. }
                    if replace || old.is_some_and(|v| v.pose != pose || v.velocity != velocity) =>
                {
                    if !self.physics.restore_motion(&[PhysicsBodyMotion3D {
                        body: handle,
                        position: pose.origin(),
                        orientation,
                        velocity: velocity.linear,
                        angular_velocity: velocity.angular,
                    }]) {
                        if replace {
                            self.physics.remove(handle);
                        }
                        return Err(error("invalid dynamic motion"));
                    }
                }
                BodyMode::Kinematic => targets.push(PhysicsBodyDrive3D {
                    body: handle,
                    kinematic: true,
                    position: pose.origin(),
                    orientation,
                }),
                _ => {}
            }
            if let Some(old) = self.bodies.insert(
                id,
                Bound {
                    layers,
                    id: handle,
                    custom: w.get::<Colliders>(id).cloned(),
                    spec,
                    pose,
                    velocity,
                },
            ) && old.id != handle
            {
                self.physics.remove(old.id);
            }
        }
        if !targets.is_empty() && !self.physics.drive_bodies(&targets) {
            return Err(error("invalid kinematic target"));
        }
        self.joints.retain(|&id, (j, a, b, handle)| {
            if w.get::<Joint>(id) == Some(j)
                && self.bodies.get(&j.first).is_some_and(|v| v.id == *a)
                && self.bodies.get(&j.second).is_some_and(|v| v.id == *b)
            {
                return true;
            }
            self.physics.remove_joint(*handle);
            false
        });
        for (id, &j) in w.ordered::<Joint>() {
            if self.joints.contains_key(&id) {
                continue;
            }
            let (Some(a), Some(b)) = (self.bodies.get(&j.first), self.bodies.get(&j.second)) else {
                continue;
            };
            let index = if j.spherical {
                self.physics.add_spherical_joint(a.id, b.id, j.anchor)
            } else {
                self.physics.add_fixed_joint(a.id, b.id, j.anchor)
            };
            if index == 0 {
                return Err(error("invalid body joint"));
            }
            self.joints.insert(id, (j, a.id, b.id, index));
        }
        Ok(())
    }
}
impl GameHost for PhysicsBridge {
    fn validate_tick(&self, w: &World, next: FixedTime) -> Result<(), GameError> {
        if next.delta != self.step {
            return Err(GameError::InvalidStep);
        }
        // The solver checks again after systems can have changed the links.
        spaces::membership(w)?;
        Ok(())
    }
    fn shutdown(&mut self) {
        self.worlds.clear();
        self.plane = Default::default();
        self.physics.clear();
        self.characters.clear();
        self.bodies.clear();
        self.joints.clear();
        self.touching.clear();
        self.sensors.clear();
    }
    fn physics(&mut self, w: &mut World, time: FixedTime) -> Result<(), GameError> {
        if time.delta != self.step {
            return Err(GameError::InvalidStep);
        }
        self.advance_spaces(w, time)
    }
}

impl PhysicsBridge {
    fn simulate_space(
        &mut self,
        w: &mut World,
        time: FixedTime,
        steps: u8,
    ) -> Result<(), GameError> {
        self.reconcile(w)?;
        self.plane.step(w, time.delta, self.space, steps)?;
        if steps == 0 {
            return Ok(());
        }
        for _ in 0..steps {
            self.step_solver(w, time)?;
        }
        Ok(())
    }
    fn step_solver(&mut self, w: &mut World, time: FixedTime) -> Result<(), GameError> {
        self.motors(w)?;
        let stepped = match (self.simultaneous, self.character_worker_limit) {
            (false, _) => self.physics.step(),
            (true, None) => self.physics.step_with(Some(xrack_ecs::run_batch)),
            (true, Some(workers)) => self.physics.step_with_character_jobs(|jobs, run| {
                xrack_ecs::run_batch_with_limit(jobs, workers, run)
            }),
        };
        if !stepped {
            return Err(error("physics step failed"));
        }
        let handles: BTreeMap<_, _> = self.bodies.iter().map(|(&id, b)| (b.id, id)).collect();
        self.sync_characters(w, &handles)?;
        let mut contacts = BTreeSet::new();
        for (&id, b) in &mut self.bodies {
            for handle in self.physics.contact_bodies(b.id) {
                if let Some(&other) = handles.get(&handle) {
                    contacts.insert((id.min(other), id.max(other)));
                }
            }
            if matches!(b.spec.mode, BodyMode::Dynamic { .. }) {
                let pose = Transform3D::from_trs(
                    self.physics.position(b.id),
                    self.physics.orientation(b.id),
                    Vector3D::new(1., 1., 1.),
                );
                let velocity = Velocity {
                    linear: self.physics.velocity(b.id),
                    angular: self.physics.angular_velocity(b.id),
                };
                if pose != b.pose {
                    let _ = w.insert(id, LocalTransform(pose));
                    b.pose = pose;
                }
                if w.get::<Velocity>(id) != Some(&velocity) {
                    let _ = w.insert(id, velocity);
                }
                b.velocity = velocity;
            }
        }
        self.seats(w)?;
        self.observe(w, time)?;
        for &(a, b) in self.touching.difference(&contacts) {
            w.send(Contact {
                a,
                b,
                touching: false,
            });
        }
        for &(a, b) in contacts.difference(&self.touching) {
            w.send(Contact {
                a,
                b,
                touching: true,
            });
        }
        self.touching = contacts;
        Ok(())
    }
}
