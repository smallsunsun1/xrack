//! Vehicle-relative seats use authored placement identities. The vehicle
//! remains the sole rigid body while a character occupies a seat.
use super::*;
use crate::map::Placement;
use xrack_ecs::{EntityRef, Reflect};
use xrack_runtime::{PhysicsCollider3D, PhysicsQueryFilter3D, PhysicsShape3D};

#[derive(Clone, Copy, Debug, Reflect)]
pub struct Seat {
    pub center: [f64; 3],
    /// Capsule center, relative to the vehicle, after dismounting.
    pub exit: [f64; 3],
}
impl Default for Seat {
    fn default() -> Self {
        Self {
            center: [0., 0.6, 0.],
            exit: [1.8, 0.7, 0.],
        }
    }
}
#[derive(Clone, Default, Component, Reflect, Debug)]
pub struct Cabin {
    pub seats: Vec<Seat>,
}
impl Cabin {
    pub fn valid(&self) -> bool {
        self.seats.len() <= 16
            && self.seats.iter().all(|s| {
                s.center
                    .iter()
                    .chain(&s.exit)
                    .all(|v| v.is_finite() && v.abs() <= 100.)
            })
    }
}
#[derive(Clone, Copy, Default, Component, Reflect, Debug)]
pub struct Rider {
    pub vehicle: EntityRef,
    pub seat: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeatChanged {
    pub actor: Entity,
    pub vehicle: EntityRef,
    pub boarded: bool,
}

fn point([x, y, z]: [f64; 3]) -> Point3D {
    Point3D::new(x, y, z)
}
fn seat(world: &World, vehicle: Entity, index: u32) -> Result<Seat, GameError> {
    world
        .get::<Cabin>(vehicle)
        .filter(|c| c.valid() && world.has::<Vehicle>(vehicle))
        .and_then(|c| c.seats.get(index as usize))
        .copied()
        .ok_or_else(|| error("Unknown vehicle seat"))
}
fn seated_pose(vehicle: Transform3D, seat: Seat) -> Transform3D {
    Transform3D::from_basis(
        vehicle.map_point(point(seat.center)),
        vehicle.basis_x(),
        vehicle.basis_y(),
        vehicle.basis_z(),
    )
}
fn car(world: &World, rider: Rider) -> Option<Entity> {
    let id = rider.vehicle.id()?;
    world
        .query::<Placement>()
        .find(|(_, p)| p.id == id)
        .map(|(e, _)| e)
}

/// Validate seat ownership before stepping or accepting a restored checkpoint.
pub fn validate_seats(world: &World) -> Result<(), GameError> {
    if world.query::<Rider>().next().is_none() {
        return Ok(());
    }
    let mut occupied = BTreeSet::new();
    for (actor, rider) in world.query::<Rider>() {
        let car = car(world, *rider).ok_or_else(|| error("Missing occupied vehicle"))?;
        seat(world, car, rider.seat)?;
        if !world.has::<CharacterMotor>(actor)
            || world.parent(actor).is_some()
            || !occupied.insert((car, rider.seat))
        {
            return Err(error("Invalid or multiply occupied seat"));
        }
    }
    Ok(())
}

impl PhysicsBridge {
    pub fn board(
        &mut self,
        w: &mut World,
        actor: Entity,
        vehicle: Entity,
        index: u32,
        reach: f64,
    ) -> Result<(), GameError> {
        if super::spaces::owner(w, actor) != super::spaces::owner(w, vehicle) {
            return Err(error("Cannot board across physics spaces"));
        }
        if self.space.is_none()
            && let Some(id) = super::spaces::owner(w, actor)
            && let Some(space) = self.worlds.get_mut(&id)
        {
            return space.board(w, actor, vehicle, index, reach);
        }
        if actor == vehicle
            || w.parent(actor).is_some()
            || w.has::<Rider>(actor)
            || w.get::<crate::combat::Vitals>(actor)
                .is_some_and(|v| !v.alive())
            || w.has::<Body>(actor)
            || !w.has::<CharacterMotor>(actor)
            || !reach.is_finite()
            || reach < 0.
        {
            return Err(error("Invalid boarding request"));
        }
        let key = w
            .get::<Placement>(vehicle)
            .map(|p| p.id)
            .filter(|&id| id != 0)
            .ok_or_else(|| error("Missing vehicle identity"))?;
        let selected = seat(w, vehicle, index)?;
        if w.query::<Rider>()
            .any(|(_, s)| s.vehicle.id() == Some(key) && s.seat == index)
        {
            return Err(error("Seat already occupied"));
        }
        let vehicle_pose = w
            .get::<LocalTransform>(vehicle)
            .ok_or_else(|| error("Missing vehicle pose"))?
            .0;
        let pose = seated_pose(vehicle_pose, selected);
        let start = w
            .get::<LocalTransform>(actor)
            .ok_or_else(|| error("Missing character pose"))?
            .0
            .origin();
        let at = pose.origin();
        if (at.x - start.x).hypot(at.y - start.y).hypot(at.z - start.z) > reach {
            return Err(error("Vehicle out of reach"));
        }
        let rider = Rider {
            vehicle: EntityRef::new(key),
            seat: index,
        };
        w.insert(actor, rider)
            .map_err(|_| error("Missing character"))?;
        crate::brain::cancel_cast(w, actor);
        if let Some(binding) = self.characters.remove(&actor) {
            self.physics.remove(binding.handle);
        }
        w.remove::<Grounding>(actor);
        let _ = w.insert(actor, LocalTransform(pose));
        let _ = w.insert(actor, GlobalTransform::stationary(pose));
        if let Some(m) = w.get_mut::<CharacterMotor>(actor) {
            m.velocity = [0.; 3];
            m.jump = 0.;
            m.release = None;
            m.status = None;
            m.climbing = false;
        }
        w.send(SeatChanged {
            actor,
            vehicle: rider.vehicle,
            boarded: true,
        });
        Ok(())
    }

    /// Seat zero is the driver. Resolve the stable ID on every order, so a
    /// released or reassigned seat cannot keep driving a vehicle.
    pub fn drive(
        w: &mut World,
        actor: Entity,
        throttle: f64,
        steering: f64,
        brake: f64,
    ) -> Result<(), GameError> {
        let rider = w
            .get::<Rider>(actor)
            .copied()
            .filter(|s| s.seat == 0)
            .ok_or_else(|| error("Driver seat required"))?;
        if !(-1.0..=1.0).contains(&throttle)
            || !(-1.0..=1.0).contains(&steering)
            || !(0.0..=1.0).contains(&brake)
            || w.get::<crate::combat::Vitals>(actor)
                .is_some_and(|v| !v.alive())
        {
            return Err(error("Invalid vehicle input or disabled driver"));
        }
        let vehicle = car(w, rider).ok_or_else(|| error("Missing driver's vehicle"))?;
        seat(w, vehicle, 0)?;
        let controls = w
            .get_mut::<Vehicle>(vehicle)
            .ok_or_else(|| error("Missing vehicle controls"))?;
        controls.throttle = throttle;
        controls.steering = steering;
        controls.brake = brake;
        Ok(())
    }

    /// Check the actual capsule against the last committed physics state.
    /// A blocked exit leaves the actor seated, including the seat reservation.
    pub fn dismount(&self, w: &mut World, actor: Entity) -> Result<(), GameError> {
        if self.space.is_none()
            && let Some(id) = super::spaces::owner(w, actor)
        {
            return self
                .worlds
                .get(&id)
                .ok_or_else(|| error("Space not initialized"))?
                .dismount(w, actor);
        }
        let rider = w
            .get::<Rider>(actor)
            .copied()
            .ok_or_else(|| error("Character is not seated"))?;
        let vehicle = car(w, rider)
            .filter(|id| self.bodies.contains_key(id))
            .ok_or_else(|| error("Vehicle has not completed a physics step"))?;
        let chosen = seat(w, vehicle, rider.seat)?;
        let at = w
            .get::<LocalTransform>(vehicle)
            .ok_or_else(|| error("Missing vehicle pose"))?
            .0
            .map_point(point(chosen.exit));
        let m = w
            .get::<CharacterMotor>(actor)
            .copied()
            .ok_or_else(|| error("Missing character motor"))?;
        let d = m.radius * 2.;
        let shape = PhysicsShape3D::new(
            "capsule",
            Point3D::default(),
            Vector3D::new(d, d + m.segment, d),
            [0.; 3],
        )
        .ok_or_else(|| error("Invalid exit capsule"))?;
        if !self
            .physics
            .shape_overlap(
                at,
                Vector3D::default(),
                PhysicsCollider3D::from_shapes(vec![shape]),
                PhysicsQueryFilter3D::new(u32::MAX.into(), 0, false),
            )
            .is_empty()
        {
            return Err(error("Vehicle exit obstructed"));
        }
        let pose = LocalTransform::at(at.x, at.y, at.z);
        if rider.seat == 0
            && let Some(controls) = w.get_mut::<Vehicle>(vehicle)
        {
            controls.throttle = 0.;
            controls.steering = 0.;
            controls.brake = 1.;
        }
        w.remove::<Rider>(actor);
        let _ = w.insert(actor, pose);
        let _ = w.insert(actor, GlobalTransform::stationary(pose.0));
        if let Some(m) = w.get_mut::<CharacterMotor>(actor) {
            m.velocity = [0.; 3];
            m.jump = 0.;
            m.release = None;
            m.status = None;
            m.climbing = false;
        }
        w.send(SeatChanged {
            actor,
            vehicle: rider.vehicle,
            boarded: false,
        });
        Ok(())
    }

    pub(super) fn park_disabled_drivers(w: &mut World) {
        let idle = w
            .query::<Rider>()
            .filter_map(|(e, r)| {
                (r.seat == 0
                    && w.get::<crate::combat::Vitals>(e)
                        .is_some_and(|v| !v.alive()))
                .then(|| car(w, *r))
                .flatten()
            })
            .collect::<Vec<_>>();
        for id in idle {
            if let Some(v) = w.get_mut::<Vehicle>(id) {
                v.throttle = 0.;
                v.steering = 0.;
                v.brake = 1.;
            }
        }
    }
    pub(super) fn seats(&self, w: &mut World) -> Result<(), GameError> {
        let riders = w
            .query::<Rider>()
            .map(|(id, r)| (id, *r))
            .collect::<Vec<_>>();
        for (actor, r) in riders {
            if super::spaces::owner(w, actor) != self.space {
                continue;
            }
            let Some(id) = car(w, r).filter(|e| w.has::<Vehicle>(*e)) else {
                w.remove::<Rider>(actor);
                w.send(SeatChanged {
                    actor,
                    vehicle: r.vehicle,
                    boarded: false,
                });
                continue;
            };
            let transform = w
                .get::<LocalTransform>(id)
                .ok_or_else(|| error("Missing vehicle pose"))?
                .0;
            let pose = seated_pose(transform, seat(w, id, r.seat)?);
            if let Some(t) = w.get_mut::<LocalTransform>(actor) {
                t.0 = pose;
            }
        }
        Ok(())
    }
}
