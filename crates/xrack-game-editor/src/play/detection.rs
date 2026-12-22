//! Fixed-step gameplay ports. The script boundary uses stable scene IDs,
//! including exits for an object that has already been despawned.
use super::{EditError, Registry, World, invalid};
use xrack_ecs::{Component, Entity, Reflect};
use xrack_game::{
    navigation::{GroundTarget, SlideCollision, TopDownController},
    physics::{
        Area2D, Area3D, AreaEvent2D, AreaEvent3D, AreaPhase, Collider2D, CollisionLayers,
        CollisionObject, RayCast2D, RayCast3D, RayChanged2D, RayChanged3D, RayFilter, RayHit3D,
    },
};

pub(super) fn register(r: &mut Registry) -> Result<(), EditError> {
    r.register::<Area3D>("Area3D")?;
    r.register::<RayCast3D>("RayCast3D")?;
    r.register::<Area2D>("Area2D")?;
    r.register::<Collider2D>("Collider2D")?;
    r.register::<xrack_game::physics::RigidBody2D>("RigidBody2D")?;
    r.require("RigidBody2D", "Collider2D")?;
    r.register::<xrack_game::physics::Joint2D>("Joint2D")?;
    r.require("Joint2D", "RigidBody2D")?;
    r.register::<RayCast2D>("RayCast2D")?;
    r.register::<CollisionLayers>("CollisionLayers")
}

pub(super) fn validate(w: &World, actor: Entity) -> std::io::Result<()> {
    if w.get::<Area3D>(actor).is_some_and(|a| !a.valid())
        || w.get::<RayCast3D>(actor).is_some_and(|p| !p.valid())
    {
        return Err(invalid("Invalid 3D detection volume or ray"));
    }
    if w.get::<Area2D>(actor)
        .is_some_and(|area| !area.footprint.valid())
        || w.get::<Collider2D>(actor)
            .is_some_and(|solid| !solid.footprint.valid())
    {
        return Err(invalid("Invalid ground shape dimensions or angle"));
    }
    if w.get::<RayCast2D>(actor).is_some_and(|r| !r.filter.valid()) {
        return Err(invalid("Invalid ray exclusions"));
    }
    Ok(())
}

fn point([x, z]: [f64; 2]) -> [f64; 3] {
    [x, 0., z]
}

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    r.register_method::<xrack_game::physics::RigidBody2D, (f64, f64), ()>(
        "RigidBody2D",
        "apply-impulse-2d",
        &["x", "z"],
        |body, (x, z)| {
            body.queue_impulse([x, z])
                .then_some(())
                .ok_or(EditError::InvalidValue)
        },
    )?;
    r.register_method::<xrack_game::physics::Joint2D, (f64, f64), ()>(
        "Joint2D",
        "set-joint-motor-2d",
        &["speed", "force"],
        |joint, (speed, force)| {
            let cmd = xrack_game::physics::Joint2D {
                motor_speed: speed,
                motor_force: force,
                ..*joint
            };
            if !cmd.valid() {
                return Err(EditError::InvalidValue);
            }
            *joint = cmd;
            Ok(())
        },
    )?;
    area_ports::<Area2D, AreaEvent2D>(
        r,
        "Area2D",
        "",
        Area2D::members,
        |e| (e.observer, e.target, e.phase),
        |a, v| a.monitoring = v,
        |a, v| a.monitorable = v,
    )?;
    area_ports::<Area3D, AreaEvent3D>(
        r,
        "Area3D",
        "-3d",
        Area3D::members,
        |e| (e.observer, e.target, e.phase),
        |a, v| a.monitoring = v,
        |a, v| a.monitorable = v,
    )?;
    r.register_method::<Collider2D, (bool,), ()>(
        "Collider2D",
        "set-solid-enabled",
        &["enabled"],
        |c, (enabled,)| {
            c.enabled = enabled;
            Ok(())
        },
    )?;
    r.register_method::<CollisionLayers, (i64, i64), ()>(
        "CollisionLayers",
        "set-collision-layers",
        &["layer", "mask"],
        |layers, (layer, mask)| {
            *layers = CollisionLayers {
                layer: layer.try_into().map_err(|_| EditError::InvalidValue)?,
                mask: mask.try_into().map_err(|_| EditError::InvalidValue)?,
            };
            Ok(())
        },
    )?;
    r.register_query::<TopDownController, (), [f64; 3]>(
        "TopDownController",
        "ground-velocity",
        &[],
        |c, ()| Ok(point(c.motion.velocity)),
    )?;
    r.register_query::<TopDownController, (), i64>(
        "TopDownController",
        "slide-count",
        &[],
        |c, ()| Ok(c.motion.collisions as i64),
    )?;
    r.register_query::<TopDownController, (), [f64; 3]>(
        "TopDownController",
        "wall-normal",
        &[],
        |c, ()| {
            Ok(c.motion
                .first_hit
                .map_or([0.; 3], |hit| point(hit.contact.normal)))
        },
    )?;
    r.register_event::<TopDownController, SlideCollision, (i64, [f64; 3])>(
        "TopDownController",
        "slide-collision",
        &["id", "normal"],
        |e| {
            let id = match e.hit.target {
                GroundTarget::Object(o) => o.id,
                _ => 0,
            };
            Some((e.actor, (id.into(), point(e.hit.contact.normal))))
        },
    )?;
    r.register_method::<RayCast2D, (i64, i64), ()>(
        "RayCast2D",
        "aim-ray",
        &["x", "z"],
        |ray, (x, z)| {
            ray.x = x.try_into().map_err(|_| EditError::InvalidValue)?;
            ray.z = z.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<RayCast3D, ([f64; 3],), ()>(
        "RayCast3D",
        "aim-ray-3d",
        &["target"],
        |p, (target,)| {
            p.target = target;
            if !p.valid() {
                return Err(EditError::InvalidValue);
            }
            Ok(())
        },
    )?;
    ray_ports::<RayCast2D, RayChanged2D>(
        r,
        "RayCast2D",
        "",
        |ray| &ray.filter,
        |ray| &mut ray.filter,
        |ray| {
            ray.result.map(|h| RayHit3D {
                point: point(h.point),
                normal: point(h.hit.contact.normal),
                distance: h.distance,
                target: h.hit.target,
            })
        },
        |v| (v.observer, v.previous, v.current),
    )?;
    ray_ports::<RayCast3D, RayChanged3D>(
        r,
        "RayCast3D",
        "-3d",
        |ray| &ray.filter,
        |ray| &mut ray.filter,
        |ray| ray.result,
        |v| (v.observer, v.previous, v.current),
    )
}

fn area_ports<T: Component + Reflect + Default + Clone, E: 'static>(
    r: &mut Registry,
    owner: &str,
    suffix: &str,
    members: fn(&T) -> &[CollisionObject],
    observe: fn(&E) -> (Entity, CollisionObject, AreaPhase),
    monitoring: fn(&mut T, bool),
    monitorable: fn(&mut T, bool),
) -> Result<(), EditError> {
    for (name, role, phase) in [
        ("body-entered", false, AreaPhase::Entered),
        ("body-exited", false, AreaPhase::Exited),
        ("body-crossed", false, AreaPhase::Crossed),
        ("area-entered", true, AreaPhase::Entered),
        ("area-exited", true, AreaPhase::Exited),
        ("area-crossed", true, AreaPhase::Crossed),
    ] {
        r.register_event::<T, E, (i64,)>(
            owner,
            &format!("{name}{suffix}"),
            &["id"],
            move |value| {
                let (observer, target, emitted) = observe(value);
                (emitted == phase && target.area == role && target.id != 0)
                    .then_some((observer, (target.id.into(),)))
            },
        )?;
    }
    for (area, count, at, has) in [
        (false, "body-count", "body-at", "overlaps-body"),
        (true, "area-count", "area-at", "overlaps-area"),
    ] {
        r.register_query::<T, (), i64>(owner, &format!("{count}{suffix}"), &[], move |a, ()| {
            Ok(members(a)
                .iter()
                .filter(|m| m.area == area && m.id != 0)
                .count() as i64)
        })?;
        r.register_query::<T, (i64,), i64>(
            owner,
            &format!("{at}{suffix}"),
            &["index"],
            move |a, (index,)| {
                Ok(usize::try_from(index)
                    .ok()
                    .and_then(|i| {
                        members(a)
                            .iter()
                            .filter(|m| m.area == area && m.id != 0)
                            .nth(i)
                    })
                    .map_or(0, |m| m.id.into()))
            },
        )?;
        r.register_query::<T, (i64,), bool>(
            owner,
            &format!("{has}{suffix}"),
            &["id"],
            move |a, (id,)| {
                Ok(id > 0
                    && members(a)
                        .iter()
                        .any(|m| m.area == area && i64::from(m.id) == id))
            },
        )?;
    }
    r.register_method::<T, (bool,), ()>(
        owner,
        &format!("set-monitoring{suffix}"),
        &["enabled"],
        move |a, (enabled,)| {
            monitoring(a, enabled);
            Ok(())
        },
    )?;
    r.register_method::<T, (bool,), ()>(
        owner,
        &format!("set-monitorable{suffix}"),
        &["enabled"],
        move |a, (enabled,)| {
            monitorable(a, enabled);
            Ok(())
        },
    )?;
    Ok(())
}

type CastEvent = (Entity, Option<CollisionObject>, Option<CollisionObject>);
fn ray_ports<T: Component + Reflect + Default + Clone, E: 'static>(
    r: &mut Registry,
    owner: &str,
    suffix: &str,
    filter: fn(&T) -> &RayFilter,
    edit: fn(&mut T) -> &mut RayFilter,
    result: fn(&T) -> Option<RayHit3D>,
    event: fn(&E) -> CastEvent,
) -> Result<(), EditError> {
    r.register_method::<T, (bool,), ()>(
        owner,
        &format!("exclude-ray-parent{suffix}"),
        &["excluded"],
        move |r, (excluded,)| {
            edit(r).exclude_parent = excluded;
            Ok(())
        },
    )?;
    r.register_method::<T, (i64, bool), ()>(
        owner,
        &format!("set-ray-exception{suffix}"),
        &["id", "excluded"],
        move |r, (id, excluded)| {
            let id = u32::try_from(id).map_err(|_| EditError::InvalidValue)?;
            edit(r)
                .set_exception(id, excluded)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<T, (), ()>(
        owner,
        &format!("clear-ray-exceptions{suffix}"),
        &[],
        move |r, ()| {
            edit(r).exceptions.clear();
            Ok(())
        },
    )?;
    r.register_query::<T, (i64,), bool>(
        owner,
        &format!("has-ray-exception{suffix}"),
        &["id"],
        move |r, (id,)| Ok(u32::try_from(id).is_ok_and(|n| filter(r).contains(n))),
    )?;
    r.register_query::<T, (), bool>(owner, &format!("ray-hit{suffix}"), &[], move |ray, ()| {
        Ok(result(ray).is_some())
    })?;
    r.register_query::<T, (), bool>(
        owner,
        &format!("ray-is-area{suffix}"),
        &[],
        move |ray, ()| Ok(result(ray).is_some_and(|r| r.target.area)),
    )?;
    r.register_query::<T, (), i64>(owner, &format!("ray-id{suffix}"), &[], move |ray, ()| {
        Ok(result(ray).map_or(0, |r| r.target.id.into()))
    })?;
    r.register_query::<T, (), f64>(
        owner,
        &format!("ray-distance{suffix}"),
        &[],
        move |ray, ()| Ok(result(ray).map_or(0., |r| r.distance)),
    )?;
    r.register_query::<T, (), [f64; 3]>(
        owner,
        &format!("ray-point{suffix}"),
        &[],
        move |ray, ()| Ok(result(ray).map_or([0.; 3], |r| r.point)),
    )?;
    r.register_query::<T, (), [f64; 3]>(
        owner,
        &format!("ray-normal{suffix}"),
        &[],
        move |ray, ()| Ok(result(ray).map_or([0.; 3], |r| r.normal)),
    )?;
    r.register_event::<T, E, (i64, i64)>(
        owner,
        &format!("ray-changed{suffix}"),
        &["previous", "current"],
        move |e| {
            let (actor, before, after) = event(e);
            Some((
                actor,
                (
                    before.map_or(0, |o| o.id.into()),
                    after.map_or(0, |o| o.id.into()),
                ),
            ))
        },
    )
}
