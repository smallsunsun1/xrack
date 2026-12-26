//! Instantiate actor components and body constraints for Play, spawns and validation.
use super::*;
pub fn configure_actor(
    world: &mut World,
    map: &WorldMap,
    e: xrack_ecs::Entity,
    key: u32,
    local: LocalTransform,
    restoring: bool,
    scripted: bool,
) -> io::Result<()> {
    let origin = local.0.origin();
    let (x, z) = (origin.x, origin.z);
    let parent = map.scene.parent_id(key);
    if !restoring {
        world
            .insert(e, local)
            .map_err(|_| invalid("Invalid transform"))?;
    } else if !world.has::<LocalTransform>(e) {
        return Err(invalid("Save lacks transform"));
    }
    // The scene can render at tick zero, before the first PostUpdate step.
    if world.has::<Animator>(e) && !world.has::<Player>(e) {
        if let Some(settings) = world.get::<Animator>(e)
            && world.get::<Flipbook>(e).is_some_and(|s| {
                s.follow_pose && s.active.is_empty() && s.named(&settings.idle).is_some()
            })
        {
            let idle = settings.idle.clone();
            if let Some(sprite) = world.get_mut::<Flipbook>(e) {
                sprite.play_clip(&idle, false)?;
            }
        }
    }
    if world.get::<CharacterMotor>(e).is_some_and(|m| !m.valid()) {
        return Err(invalid(
            "Invalid character capsule, jump, slope or movement settings",
        ));
    }
    if world
        .get::<crate::physics::Cabin>(e)
        .is_some_and(|c| !c.valid())
    {
        return Err(invalid("Invalid seat offsets"));
    }
    if let Some(sprite) = world.get::<Flipbook>(e) {
        sprite.validate()?;
    }
    if let Some(input) = world.get::<crate::activity::InputActions>(e) {
        input.validate().map_err(invalid)?;
        if let Some(drive) = world.get::<crate::activity::CharacterController3D>(e) {
            drive.validate(input).map_err(invalid)?;
            if world.has::<Brain>(e) || world.has::<crate::motion::RootMotion>(e) {
                return Err(invalid(
                    "A local character controller needs exclusive control of its motor",
                ));
            }
        }
    }
    detection::validate(world, e)?;
    platform::validate(world, e, map)?;
    if let Some(mix) = world.get::<crate::audio::AudioMix>(e) {
        mix.validate().map_err(invalid)?;
    }
    if world.get::<Sequence>(e).is_some_and(|s| !s.valid()) {
        return Err(invalid("Timeline branches must point forward"));
    }
    if let Some(layers) = world.get::<crate::animation::AnimationLayers>(e) {
        layers.validate().map_err(invalid)?;
    }
    if let Some(drive) = world.get::<crate::motion::RootMotion>(e) {
        drive.validate().map_err(invalid)?;
    }
    if let Some(matching) = world.get::<crate::motion::MotionMatching>(e) {
        matching.database().map_err(invalid)?;
    }
    let special = [
        world.has::<Traveler>(e),
        world.has::<Junction>(e),
        world.has::<CharacterMotor>(e),
        world.has::<Vehicle>(e),
    ];
    if world.has::<TopDownController>(e) {
        if parent.is_some()
            || special.contains(&true)
            || world.has::<Brain>(e)
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0)
        {
            return Err(invalid(
                "Top-down controls require an independent root without another motor",
            ));
        }
        let p = world
            .get::<LocalTransform>(e)
            .ok_or_else(|| invalid("Missing ground pose"))?
            .0
            .origin();
        if map
            .ground_slide([p.x, p.z], [0.; 2], controls::clearance(world, e))
            .is_none()
        {
            return Err(invalid(
                "Place the controller on clear terrain inside the map",
            ));
        }
    }
    if scripted
        && !world.has::<crate::navigation::traversal::TraversalAgent>(e)
        && !world.has::<TopDownController>(e)
        && !world.has::<crate::platform::PlatformController2D>(e)
        && parent.is_none()
        && !special.contains(&true)
        && !world.has::<Brain>(e)
        && !world.has::<Behavior>(e)
        && !world.has::<Patrol>(e)
        && !world.has::<Collider>(e)
        && !world
            .get::<Motion>(e)
            .is_some_and(|m| m.gravity || m.speed != 0)
    {
        world
            .insert(e, Drive::default())
            .map_err(|_| invalid("Cannot initialize XRack Speed"))?;
    }
    if special.iter().any(|&b| b) {
        if special.iter().filter(|&&b| b).count() > 1
            || parent.is_some()
            || (world.has::<Brain>(e)
                && (!world.has::<CharacterMotor>(e) || world.has::<crate::motion::RootMotion>(e)))
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0)
        {
            return Err(invalid(
                "Junctions, traffic, characters and vehicles each require an independent root and a single motor.",
            ));
        }
        if world.has::<CharacterMotor>(e) || world.has::<Vehicle>(e) {
            if world.has::<Collider>(e) {
                return Err(invalid(
                    "Actors and vehicles include colliders, cannot attach a separate collider",
                ));
            }
            if world.has::<Vehicle>(e) {
                world
                    .insert(
                        e,
                        Body::new(
                            BodyMode::Dynamic { mass: 1200. },
                            Shape::Box(Vector3D::new(2., 0.48, 4.)),
                        ),
                    )
                    .map_err(|_| invalid("Invalid chassis"))?;
            }
            return Ok(());
        }
    }
    if world.has::<Brain>(e)
        && (parent.is_some()
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0))
    {
        return Err(invalid(
            "Behavior trees need an independent root without patrol or other movement controllers.",
        ));
    }
    if world.has::<Behavior>(e)
        && (parent.is_some()
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0))
    {
        return Err(invalid(
            "Behavior requires a root with gravity and patrol disabled and horizontal speed set to zero.",
        ));
    }
    let m = world.get::<Motion>(e).copied().unwrap_or_default();
    if world
        .get::<crate::physics::RigidBody2D>(e)
        .is_some_and(|b| b.kind == crate::physics::BodyKind2D::Dynamic)
    {
        if m.gravity
            || world.has::<Patrol>(e)
            || world.has::<Behavior>(e)
            || world.has::<crate::navigation::TopDownController>(e)
            || world.has::<crate::platform::PlatformController2D>(e)
        {
            return Err(invalid(
                "Dynamic RigidBody2D must own its transform. Use a kinematic body with a controller.",
            ));
        }
        if !world.has::<Velocity>(e) {
            world
                .insert(e, Velocity::default())
                .map_err(|_| invalid("Cannot initialize planar velocity"))?;
        }
    }
    if !restoring && world.get::<Patrol>(e).is_some_and(|r| !r.points.is_empty()) {
        if m.gravity {
            return Err(invalid("Patrol and gravity cannot control the same object"));
        }
        if let Some(motion) = world.get_mut::<Motion>(e) {
            motion.speed = 0;
        }
        world
            .insert(
                e,
                Cursor {
                    origin: [x, z],
                    target: 1,
                    returning: false,
                    wait: 0,
                    done: false,
                },
            )
            .map_err(|_| invalid("Cannot set patrol route"))?;
    }
    if let Some(collider) = collider(map, key) {
        if m.gravity && parent.is_some() {
            return Err(invalid("Move objects with gravity to the root"));
        }
        let mode = if m.gravity {
            BodyMode::Dynamic { mass: 1. }
        } else {
            BodyMode::Kinematic
        };
        let mut body = Body::new(mode, collider.shape());
        body.restitution = f64::from(collider.bounce) * 0.01;
        world
            .insert(e, body)
            .map_err(|_| invalid("Rigid body error"))?;
        if !m.gravity || restoring {
            return Ok(());
        }
        world
            .insert(
                e,
                Velocity {
                    linear: Vector3D::new(m.speed.into(), 0., 0.),
                    ..Default::default()
                },
            )
            .map_err(|_| invalid("Invalid speed"))?;
    }
    Ok(())
}
// Runtime joint handles belong to this world. Keep only the reflected stable
// target in the scene and rebuild after every body has been configured.
fn joint_target(
    world: &World,
    layer: &ObjectLayer,
    entity: xrack_ecs::Entity,
) -> io::Result<Option<(xrack_ecs::Entity, bool)>> {
    let Some(link) = world.get::<JointLink>(entity) else {
        return Ok(None);
    };
    let Some(key) = link.target.id() else {
        return Ok(None);
    };
    let target = layer
        .entity(key)
        .ok_or_else(|| invalid("Joint target not found"))?;
    if !crate::physics::same_space(world, entity, target) {
        return Err(invalid("Joint cannot cross physics spaces"));
    }
    if entity == target {
        return Err(invalid("Cannot join a body to itself"));
    }
    let (Some(a), Some(b)) = (world.get::<Body>(entity), world.get::<Body>(target)) else {
        return Err(invalid("Both joint bodies require colliders"));
    };
    if !matches!(a.mode, BodyMode::Dynamic { .. }) && !matches!(b.mode, BodyMode::Dynamic { .. }) {
        return Err(invalid("Enable gravity on at least one joint body"));
    }
    let spherical = link.spherical;
    Ok(Some((target, spherical)))
}
pub fn validate_bodies(map: &WorldMap, reg: &Registry) -> io::Result<()> {
    let (mut world, layer) = map.instantiate_world(reg)?;
    let poses = map.scene_matrices(|id| pivot(map, id))?;
    for obj in &map.objects {
        let e = layer
            .entity(obj.id)
            .ok_or_else(|| invalid("Collider not found"))?;
        configure_actor(
            &mut world,
            map,
            e,
            obj.id,
            poses.local(obj.id)?,
            false,
            false,
        )?;
    }
    crate::physics::assign_spaces(&mut world).map_err(io::Error::other)?;
    for (e, _) in world.query::<JointLink>() {
        joint_target(&world, &layer, e)?;
    }
    crate::physics::validate_planar_bodies(&world).map_err(io::Error::other)?;
    Ok(())
}
pub fn configure_joint(
    world: &mut World,
    layer: &ObjectLayer,
    entity: xrack_ecs::Entity,
) -> io::Result<()> {
    let Some((target, spherical)) = joint_target(world, layer, entity)? else {
        return Ok(());
    };
    let anchor = world
        .get::<GlobalTransform>(target)
        .ok_or_else(|| invalid("Joint target has no world transform"))?
        .current
        .origin();
    let [x, y, z] = world
        .get::<JointLink>(entity)
        .ok_or_else(|| invalid("Joint removed"))?
        .anchor([anchor.x, anchor.y, anchor.z]);
    let anchor = xrack_runtime::scene3d::Point3D::new(x, y, z);
    world
        .insert(
            entity,
            crate::physics::Joint {
                first: entity,
                second: target,
                anchor,
                spherical,
            },
        )
        .map_err(|_| invalid("Joint creation failed"))?;
    Ok(())
}
