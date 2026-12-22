//! The capsule solver is authoritative. Script commands are sampled on the
//! next physics tick. Queries report the last completed motion.
use super::{CharacterMotor, EditError, Registry};
use xrack_game::physics::{CharacterEvent, CharacterHit, JumpKind};

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    r.register_method::<CharacterMotor, ([f64; 3],), ()>(
        "CharacterMotor",
        "set-velocity",
        &["velocity"],
        |motor, (velocity,)| {
            if velocity.into_iter().any(|v| v.abs() > 10000.) {
                return Err(EditError::InvalidValue);
            }
            motor.velocity = velocity;
            Ok(())
        },
    )?;
    r.register_query::<CharacterMotor, (), [f64; 3]>(
        "CharacterMotor",
        "read-velocity",
        &[],
        |motor, ()| Ok(motor.velocity),
    )?;
    const MOTOR: &str = "CharacterMotor";
    r.register_method::<CharacterMotor, (f64,), ()>(
        MOTOR,
        "request-jump",
        &["speed"],
        |motor, (v,)| {
            if !(v as f32 > 0. && v <= 1000.) {
                return Err(EditError::InvalidValue);
            }
            motor.jump = v;
            motor.release = None;
            Ok(())
        },
    )?;
    r.register_method::<CharacterMotor, (f64,), ()>(
        MOTOR,
        "release-jump",
        &["factor"],
        |motor, (v,)| {
            if !(0. ..1.).contains(&v) {
                return Err(EditError::InvalidValue);
            }
            motor.release = Some(v);
            Ok(())
        },
    )?;
    r.register_method::<CharacterMotor, (bool,), ()>(
        MOTOR,
        "set-climbing",
        &["active"],
        |motor, (on,)| {
            motor.climbing = on;
            if on {
                motor.release = None;
                motor.jump = 0.;
            }
            Ok(())
        },
    )?;
    r.register_query::<CharacterMotor, (), bool>(MOTOR, "is-on-floor", &[], |m, ()| {
        Ok(m.status.is_some_and(|s| s.state.grounded))
    })?;
    r.register_query::<CharacterMotor, (), bool>(MOTOR, "is-on-wall", &[], |m, ()| {
        Ok(m.status.is_some_and(|s| s.state.hit_wall))
    })?;
    r.register_query::<CharacterMotor, (), bool>(MOTOR, "is-on-ceiling", &[], |m, ()| {
        Ok(m.status.is_some_and(|s| s.state.hit_ceiling))
    })?;
    r.register_query::<CharacterMotor, (), bool>(MOTOR, "is-wall-sliding", &[], |m, ()| {
        Ok(m.status.is_some_and(|s| s.state.wall_sliding))
    })?;
    r.register_query::<CharacterMotor, (), bool>(
        MOTOR,
        "is-climbing",
        &[],
        |m, ()| Ok(m.climbing),
    )?;
    r.register_query::<CharacterMotor, (), i64>(MOTOR, "floor-id", &[], |m, ()| {
        Ok(m.status.map_or(0, |s| s.support_id.into()))
    })?;
    r.register_query::<CharacterMotor, (), i64>(MOTOR, "jump-count", &[], |m, ()| {
        Ok(m.status.map_or(0, |s| s.state.jumps))
    })?;
    r.register_query::<CharacterMotor, (), i64>(MOTOR, "air-jumps-left", &[], |m, ()| {
        Ok(m.air_left())
    })?;
    r.register_query::<CharacterMotor, (), [f64; 3]>(MOTOR, "real-velocity", &[], |m, ()| {
        Ok(m.status.map_or([0.; 3], |s| s.velocity))
    })?;
    r.register_query::<CharacterMotor, (), [f64; 3]>(MOTOR, "carried-motion", &[], |m, ()| {
        Ok(m.status.map_or([0.; 3], |s| s.state.carried))
    })?;
    r.register_query::<CharacterMotor, (), [f64; 3]>(
        MOTOR,
        "character-wall-normal",
        &[],
        |m, ()| Ok(m.status.map_or([0.; 3], |s| s.wall_normal())),
    )?;
    r.register_event::<CharacterMotor, CharacterEvent, (String, i64)>(
        MOTOR,
        "jumped",
        &["kind", "count"],
        |e| {
            let CharacterEvent::Jumped { actor, kind, count } = *e else {
                return None;
            };
            let name = match kind {
                JumpKind::Ground => "ground",
                JumpKind::Wall => "wall",
                JumpKind::Air => "air",
            };
            Some((actor, (name.into(), count)))
        },
    )?;
    r.register_event::<CharacterMotor, CharacterEvent, (bool, i64)>(
        MOTOR,
        "floor-changed",
        &["grounded", "id"],
        |e| {
            let CharacterEvent::Floor {
                actor,
                grounded,
                support,
            } = *e
            else {
                return None;
            };
            Some((actor, (grounded, support.into())))
        },
    )?;
    r.register_event::<CharacterMotor, CharacterEvent, (f64, i64)>(
        MOTOR,
        "landed",
        &["speed", "id"],
        |e| {
            let CharacterEvent::Landed {
                actor,
                speed,
                support,
            } = *e
            else {
                return None;
            };
            Some((actor, (speed, support.into())))
        },
    )?;
    r.register_event::<CharacterMotor, CharacterEvent, (bool, [f64; 3])>(
        MOTOR,
        "wall-slide-changed",
        &["sliding", "normal"],
        |e| {
            let CharacterEvent::WallSlide {
                actor,
                sliding,
                normal,
            } = *e
            else {
                return None;
            };
            Some((actor, (sliding, normal)))
        },
    )?;
    r.register_event::<CharacterMotor, CharacterEvent, ()>(MOTOR, "ceiling-hit", &[], |e| {
        let CharacterEvent::Ceiling { actor } = *e else {
            return None;
        };
        Some((actor, ()))
    })?;
    r.register_event::<CharacterMotor, CharacterHit, (i64, [f64; 3])>(
        MOTOR,
        "character-hit",
        &["id", "normal"],
        |e| Some((e.actor, (e.id.into(), e.normal))),
    )
}
