//! Authored components and the additional runtime-only checkpoint schema.
use super::*;

fn expose(r: &mut Registry) -> Result<(), EditError> {
    use crate::navigation::traversal::{Arrived, TraversalAgent, TraversalMap};
    r.register_method::<TraversalMap, (i64, bool), ()>(
        "TraversalMap",
        "set-passage-open",
        &["link", "open"],
        |map, (i, v)| {
            map.set_open(i.try_into().map_err(|_| EditError::InvalidValue)?, v)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_query::<TraversalAgent, (), i64>(
        "TraversalAgent",
        "current-landing",
        &[],
        |a, ()| Ok(a.landing.into()),
    )?;
    r.register_event::<TraversalAgent, Arrived, (i64, i64)>(
        "TraversalAgent",
        "landing-reached",
        &["landing", "floor"],
        |e| Some((e.actor, (e.landing.into(), e.floor.into()))),
    )?;
    sound::expose(r)?;
    controls::expose(r)?;
    detection::expose(r)?;
    groups::register(r)?;
    platform::expose(r)?;
    sprite::expose(r)?;
    playback::register(r)?;
    r.register_method::<ActorTimer, (i64, bool), ()>(
        "ActorTimer",
        "start-timer",
        &["ticks", "repeat"],
        |timer, (ticks, repeat)| {
            timer
                .start(
                    ticks.try_into().map_err(|_| EditError::InvalidValue)?,
                    repeat,
                )
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<ActorTimer, (), ()>("ActorTimer", "stop-timer", &[], |timer, ()| {
        timer.stop();
        Ok(())
    })?;
    r.register_method::<ActorTimer, (bool,), ()>(
        "ActorTimer",
        "pause-timer",
        &["paused"],
        |timer, (paused,)| {
            timer.paused = paused;
            Ok(())
        },
    )?;
    r.register_query::<ActorTimer, (), i64>("ActorTimer", "timer-left", &[], |timer, ()| {
        Ok(i64::from(timer.remaining))
    })?;
    r.register_event::<ActorTimer, TimerElapsed, (i64, i64)>(
        "ActorTimer",
        "timer-elapsed",
        &["count", "total"],
        |e| Some((e.actor, (e.count.into(), e.total.into()))),
    )?;
    r.register_event::<crate::effects::Feedback, crate::effects::FeedbackEvent, (i64, i64)>(
        "Feedback",
        "play-cue",
        &["sound", "particles"],
        |e| Some((e.entity, (e.cue.sound.into(), e.cue.particles.into()))),
    )?;
    r.register_event::<crate::objectives::QuestLog, crate::objectives::QuestAdvanced, (i64, bool)>(
        "QuestLog",
        "quest-advanced",
        &["completed", "finished"],
        |e| Some((e.actor, (e.completed.into(), e.finished))),
    )?;
    r.register_method::<crate::brain::Blackboard, (i64, bool), ()>(
        "Blackboard",
        "remember-flag",
        &["index", "value"],
        |board, (index, value)| {
            if board.set(
                index.try_into().map_err(|_| EditError::InvalidValue)?,
                value,
            ) {
                Ok(())
            } else {
                Err(EditError::InvalidValue)
            }
        },
    )?;
    r.register_method::<Inventory, (i64, bool), ()>(
        "Inventory",
        "equip-item",
        &["item", "equipped"],
        |bag, (item, enabled)| {
            bag.equip(
                item.try_into().map_err(|_| EditError::InvalidValue)?,
                enabled,
            )
            .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_query::<Inventory, (i64,), i64>(
        "Inventory",
        "item-count",
        &["item"],
        |bag, (item,)| {
            Ok(bag
                .count(item.try_into().map_err(|_| EditError::InvalidValue)?)
                .into())
        },
    )?;
    r.register_event::<Inventory, LootEvent, (i64, i64)>(
        "Inventory",
        "loot-received",
        &["item", "count"],
        |event| {
            event
                .result
                .is_ok()
                .then_some((event.recipient, (event.item.id.into(), event.count.into())))
        },
    )?;
    character::expose(r)?;
    r.register_method::<Appearance, (i64,), i64>(
        "Appearance",
        "turn-by",
        &["degrees"],
        |a, (degrees,)| {
            a.yaw = (a.yaw + (degrees % 360) as i32).rem_euclid(360);
            Ok(a.yaw.into())
        },
    )?;
    r.register_method::<Appearance, (i64, i64), ()>(
        "Appearance",
        "set-pose",
        &["yaw", "scale"],
        |a, (yaw, scale)| {
            a.yaw = yaw.rem_euclid(360) as i32;
            a.scale = scale.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (i64,), ()>(
        "Appearance",
        "resize",
        &["percent"],
        |a, (percent,)| {
            a.scale = percent.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (i64, i64), ()>(
        "Appearance",
        "orient",
        &["pitch", "roll"],
        |a, (pitch, roll)| {
            a.pitch = pitch.try_into().map_err(|_| EditError::InvalidValue)?;
            a.roll = roll.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (), ()>("Appearance", "reset-pose", &[], |a, ()| {
        *a = Appearance::default();
        Ok(())
    })?;
    r.register_event::<Appearance, SceneCue, (i64,)>("Appearance", "scene-cue", &["code"], |e| {
        Some((e.0, (i64::from(e.1),)))
    })?;
    r.register_event::<Appearance, Ready, (i64,)>("Appearance", "ready", &["id"], |e| {
        Some((e.0, (e.1.into(),)))
    })?;
    r.register_event::<Appearance, Second, (i64,)>("Appearance", "second", &["seconds"], |e| {
        Some((e.0, (e.1,)))
    })?;
    use crate::combat::{CombatEvent, SkillActivation, SkillKind};
    r.register_event::<Attributes, CombatEvent, (i64, i64)>(
        "Attributes",
        "damaged",
        &["amount", "absorbed"],
        |e| match *e {
            CombatEvent::Cast {
                target,
                kind: SkillKind::Damage,
                amount,
                absorbed,
                ..
            } => Some((target, (amount.into(), absorbed.into()))),
            _ => None,
        },
    )?;
    r.register_event::<Attributes, CombatEvent, ()>("Attributes", "defeated", &[], |e| match *e {
        CombatEvent::Defeated { target, .. } => Some((target, ())),
        _ => None,
    })?;
    r.register_event::<Skill, crate::brain::CastStarted, ()>("Skill", "cast-started", &[], |e| {
        Some((e.0, ()))
    })?;
    r.register_event::<Skill, crate::brain::CastInterrupted, ()>(
        "Skill",
        "cast-interrupted",
        &[],
        |e| Some((e.0, ())),
    )?;
    r.register_event::<Skill, SkillActivation, ()>("Skill", "cast", &[], |e| Some((e.source, ())))?;
    r.register_event::<AttackSet, SocketSample, ([f64; 3], [f64; 3])>(
        "AttackSet",
        "weapon-pose",
        &["grip", "tip"],
        |e| Some((e.actor, (e.grip, e.tip))),
    )?;
    r.register_event::<AttackSet, WeaponContact, (i64, i64)>(
        "AttackSet",
        "weapon-hit",
        &["slot", "frame"],
        |e| Some((e.source, (e.slot.into(), e.frame.into()))),
    )?;
    r.register_event::<AttackSet, Miss, (i64,)>("AttackSet", "weapon-missed", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<AttackSet, ComboQueued, (i64,)>(
        "AttackSet",
        "combo-queued",
        &["slot"],
        |e| Some((e.actor, (e.slot.into(),))),
    )?;
    r.register_event::<Attributes, Staggered, (i64,)>(
        "Attributes",
        "staggered",
        &["ticks"],
        |e| Some((e.actor, (e.ticks.into(),))),
    )?;
    r.register_event::<Skill, Impact, (i64,)>("Skill", "ability-hit", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<Skill, Expired, (i64,)>("Skill", "projectile-expired", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<AbilityControl, SlotActivated, (i64,)>(
        "AbilityControl",
        "ability-cast",
        &["slot"],
        |e| Some((e.actor, (i64::from(e.slot),))),
    )?;
    r.register_event::<Perception, TargetChanged, (i64, i64)>(
        "Perception",
        "target-changed",
        &["previous", "target"],
        |e| Some((e.actor, (i64::from(e.previous), i64::from(e.target)))),
    )?;
    r.register_method::<AbilityControl, (i64, EntityRef), ()>(
        "AbilityControl",
        "cast-slot",
        &["slot", "target"],
        |control, (slot, target)| {
            control
                .request(
                    u32::try_from(slot).map_err(|_| EditError::InvalidValue)?,
                    target,
                )
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_event::<Brain, crate::brain::RuleChanged, (i64, i64)>(
        "Brain",
        "rule-changed",
        &["previous", "current"],
        |e| {
            Some((
                e.entity,
                (
                    e.from.map_or(-1, |i| i as i64),
                    e.to.map_or(-1, |i| i as i64),
                ),
            ))
        },
    )?;
    Ok(())
}

/// The default gameplay schema and callable ports, independent of any script engine.
pub fn modules() -> io::Result<crate::GameModules<PhysicsBridge>> {
    let mut modules = crate::GameModules::new(Registry::default());
    modules.declare(declarations::builtins())?;
    roster::expose(modules.registry_mut()).map_err(io::Error::other)?;
    expose(modules.registry_mut()).map_err(io::Error::other)?;
    Ok(modules)
}
