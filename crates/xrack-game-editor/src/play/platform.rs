//! Actor ports for side-view movement. Amounts on the script boundary use
//! metres. The per-actor input axes use the same XZ convention as Studio.
use super::{EditError, Registry, World, invalid};
use std::io;
use xrack_ecs::Entity;
use xrack_game::{
    physics::JumpKind,
    platform::{MovingPlatform2D, PlatformController2D, PlatformEvent, PlatformStage},
};

pub(super) fn register(r: &mut Registry) -> Result<(), EditError> {
    r.register::<PlatformController2D>("PlatformController2D")?;
    r.register::<MovingPlatform2D>("MovingPlatform2D")?;
    Ok(())
}
pub(super) fn validate(w: &World, e: Entity, map: &super::WorldMap) -> io::Result<()> {
    let Some(controller) = w.get::<PlatformController2D>(e) else {
        return Ok(());
    };
    if w.has::<super::TopDownController>(e)
        || w.has::<super::Collider>(e)
        || w.has::<MovingPlatform2D>(e)
        || w.has::<super::Brain>(e)
        || w.has::<super::Behavior>(e)
        || w.has::<super::Patrol>(e)
        || w.has::<super::CharacterMotor>(e)
        || w.has::<super::Vehicle>(e)
        || w.has::<super::Traveler>(e)
        || w.has::<super::Junction>(e)
        || w.get::<super::Motion>(e)
            .is_some_and(|m| m.gravity || m.speed != 0)
        || w.parent(e).is_some()
        || map.scene.terrain.is_none()
    {
        return Err(invalid(
            "A platform character needs a tile grid and an independent root without another motor",
        ));
    }
    controller.validate(w.get::<xrack_game::activity::InputActions>(e))
}

pub(super) fn install(
    app: &mut super::GameApp<super::PhysicsBridge>,
    map: &super::WorldMap,
) -> io::Result<()> {
    if app.world.query::<PlatformController2D>().next().is_some() {
        let mut stage = PlatformStage::new(map)?;
        stage.initialize(&mut app.world)?;
        app.add_plugin(stage).map_err(io::Error::other)?;
    }
    Ok(())
}

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    const NAME: &str = "PlatformController2D";
    r.register_method::<PlatformController2D, (f64, f64), ()>(
        NAME,
        "platform-axis",
        &["horizontal", "vertical"],
        |c, (x, z)| {
            if ![x, z].into_iter().all(|v| (-1. ..=1.).contains(&v)) {
                return Err(EditError::InvalidValue);
            }
            c.axis = [x, z];
            Ok(())
        },
    )?;
    r.register_method::<PlatformController2D, (), ()>(NAME, "platform-jump", &[], |c, ()| {
        c.jump = true;
        c.cut = false;
        Ok(())
    })?;
    r.register_method::<PlatformController2D, (), ()>(NAME, "platform-release", &[], |c, ()| {
        c.cut = true;
        Ok(())
    })?;
    r.register_method::<PlatformController2D, (), ()>(NAME, "platform-drop", &[], |c, ()| {
        c.drop = true;
        Ok(())
    })?;
    r.register_query::<PlatformController2D, (), [f64; 3]>(
        NAME,
        "platform-velocity",
        &[],
        |c, ()| Ok(c.velocity()),
    )?;
    r.register_query::<PlatformController2D, (), bool>(NAME, "platform-grounded", &[], |c, ()| {
        Ok(c.state.as_ref().is_some_and(|s| s.grounded))
    })?;
    r.register_query::<PlatformController2D, (), bool>(NAME, "platform-climbing", &[], |c, ()| {
        Ok(c.state
            .as_ref()
            .is_some_and(|s| !s.motion.climbing_ladder.is_empty()))
    })?;
    r.register_query::<PlatformController2D, (), bool>(
        NAME,
        "platform-wall-sliding",
        &[],
        |c, ()| Ok(c.state.as_ref().is_some_and(|s| s.motion.wall_sliding)),
    )?;
    r.register_query::<PlatformController2D, (), i64>(NAME, "platform-wall-side", &[], |c, ()| {
        Ok(c.state.as_ref().map_or(0, |s| s.motion.wall_side))
    })?;
    r.register_query::<PlatformController2D, (), i64>(NAME, "platform-floor", &[], |c, ()| {
        Ok(c.state.as_ref().map_or(-1, |s| s.floor))
    })?;
    r.register_query::<PlatformController2D, (), i64>(NAME, "platform-air-left", &[], |c, ()| {
        Ok(c.air_left())
    })?;
    r.register_event::<PlatformController2D, PlatformEvent, (String, i64)>(
        NAME,
        "platform-jumped",
        &["kind", "remaining"],
        |e| {
            let PlatformEvent::Jumped {
                actor,
                kind,
                remaining,
                ..
            } = *e
            else {
                return None;
            };
            let kind = match kind {
                JumpKind::Air => "air",
                JumpKind::Ground => "ground",
                JumpKind::Wall => "wall",
            };
            Some((actor, (kind.to_owned(), remaining)))
        },
    )?;
    r.register_event::<PlatformController2D, PlatformEvent, (i64, i64)>(
        NAME,
        "platform-landed",
        &["cell", "platform"],
        |e| {
            let PlatformEvent::Landed {
                actor,
                cell,
                platform,
            } = *e
            else {
                return None;
            };
            Some((actor, (cell, platform.into())))
        },
    )?;
    r.register_event::<PlatformController2D, PlatformEvent, (bool,)>(
        NAME,
        "climbing-changed",
        &["active"],
        |e| {
            let PlatformEvent::Climbing { actor, active } = *e else {
                return None;
            };
            Some((actor, (active,)))
        },
    )?;
    for (name, phase) in [
        ("platform-dropped", 0),
        ("platform-respawned", 1),
        ("platform-arrived", 2),
        ("platform-blocked", 3),
    ] {
        r.register_event::<PlatformController2D, PlatformEvent, ()>(NAME, name, &[], move |e| {
            let actor = match (*e, phase) {
                (PlatformEvent::Dropped(id), 0)
                | (PlatformEvent::Respawned(id), 1)
                | (PlatformEvent::Arrived(id), 2)
                | (PlatformEvent::Blocked(id), 3) => id,
                _ => return None,
            };
            Some((actor, ()))
        })?;
    }
    Ok(())
}
