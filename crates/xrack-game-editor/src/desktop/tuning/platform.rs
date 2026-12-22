//! Side-view movement shares the character inspector and control bindings.
use super::{Editor, PluginEvent, Studio, character::curves, invalid};
use crate::{play, studio_ui::CharacterForm};
use std::io;
use xrack_ecs::Inspection;
use xrack_game::{
    activity::InputActions,
    map::WorldMap,
    platform::{MovingPlatform2D, PlatformController2D},
};

const ACTOR: &str = "PlatformController2D";
const LIFT: &str = "MovingPlatform2D";
fn bad() -> io::Error {
    invalid("Invalid platform settings")
}

pub(super) fn assigned(map: &WorldMap, id: u32) -> bool {
    map.scene
        .components(id)
        .is_some_and(|c| c.contains_key(ACTOR) || c.contains_key(LIFT))
}

pub(super) fn publish(map: &WorldMap, id: u32, tab: i64, ui: &mut Studio) -> io::Result<()> {
    let object = map.objects.iter().find(|p| p.id == id).ok_or_else(bad)?;
    let motor = play::read::<PlatformController2D>(map, id, ACTOR);
    let platform = play::read::<MovingPlatform2D>(map, id, LIFT);
    let attached = motor.is_some();
    let m = motor.unwrap_or_default();
    let mut form = CharacterForm {
        actor: id.into(),
        label: map.label(id).unwrap_or(&object.kind).into(),
        multiple: map.objects.len() > 1,
        side: true,
        tab,
        attached,
        controlled: attached
            && m.local
            && map
                .scene
                .components(id)
                .is_some_and(|d| d.contains_key("InputActions")),
        speed: m.speed.into(),
        climb: m.climb_speed.into(),
        fall: m.fall_limit.into(),
        jump_action: m.jump_action.clone(),
        jump_speed: m.jump_speed.into(),
        release: m.release.into(),
        body_w: m.width.into(),
        body_h: m.height.into(),
        step_height: m.step.into(),
        gravity: m.gravity.into(),
        grace: m.grace_ms.into(),
        buffer: m.buffer_ms.into(),
        extra: m.extra.into(),
        air_speed: m.air_speed.into(),
        wall_slide: m.wall_slide.into(),
        wall_jump: m.wall_jump.into(),
        wall_lock: m.wall_lock_ms.into(),
        inherit: m.inherit_velocity,
        facing: m.face_movement,
        respawn: m.respawn,
        ..Default::default()
    };
    if let Some(lift) = platform {
        form.lift = true;
        form.lift_width = lift.width.into();
        form.lift_offset = lift.offset.into();
        form.lift_enabled = lift.enabled;
    }
    if let (Some(full), Some(tap)) = (
        m.jump_trace(0.02, false, 150),
        m.jump_trace(0.02, true, 150),
    ) {
        curves(&mut form, full, tap);
    }
    ui.set_motor_form(form);
    Ok(())
}

pub(super) fn edit(
    editor: &mut Editor,
    ui: &mut Studio,
    id: u32,
    verb: &str,
    n: i64,
) -> io::Result<()> {
    let registry = editor.inspector.profile();
    let value = || u16::try_from(n).map_err(|_| bad());
    let changed = editor.doc.transaction("Edit platform movement", |map| {
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        if verb.starts_with("lift") {
            if data.contains_key(ACTOR) {
                return Err(invalid(
                    "Remove the platform character before attaching a lift",
                ));
            }
            let mut lift = play::read::<MovingPlatform2D>(map, id, LIFT).unwrap_or_default();
            let remove = verb == "lift" && data.contains_key(LIFT);
            match verb {
                "lift" => {}
                "lift-width" if (1..=20000).contains(&n) => lift.width = value()?,
                "lift-offset" => lift.offset = n.try_into().map_err(|_| bad())?,
                "lift-power" => lift.enabled = !lift.enabled,
                _ => return Err(bad()),
            }
            if remove {
                data.remove(LIFT);
            } else {
                data.insert(LIFT.into(), Inspection::collect(&lift).stored);
            }
        } else if verb == "attach" && data.contains_key(ACTOR) {
            registry
                .detach_data(&mut data, ACTOR)
                .map_err(io::Error::other)?;
        } else {
            if data.contains_key(LIFT) {
                return Err(invalid("Detach the moving platform first"));
            }
            let prior = play::read::<PlatformController2D>(map, id, ACTOR);
            let controlled = prior
                .as_ref()
                .is_some_and(|s| s.local && data.contains_key("InputActions"));
            if prior.is_none() && !matches!(verb, "drive" | "attach") {
                return Err(bad());
            }
            let mut c = prior.unwrap_or_default();
            let input = play::read::<InputActions>(map, id, "InputActions").unwrap_or_default();
            match verb {
                "drive" => {
                    c.local = !controlled;
                    if c.local {
                        registry
                            .attach_data(&mut data, "InputActions")
                            .map_err(io::Error::other)?;
                        if !input.has_action(&c.jump_action) {
                            c.jump_action = if input.has_action("jump") {
                                "jump".into()
                            } else {
                                String::new()
                            };
                        }
                    }
                }
                "attach" => c.local = false,
                "body-w" => c.width = value()?,
                "body-h" => c.height = value()?,
                "speed" => c.speed = value()?,
                "climb" => c.climb_speed = value()?,
                "fall" => c.fall_limit = value()?,
                "gravity" => c.gravity = value()?,
                "jump" => c.jump_speed = value()?,
                "release" => c.release = n.try_into().map_err(|_| bad())?,
                "extra" => c.extra = n.try_into().map_err(|_| bad())?,
                "air" => c.air_speed = value()?,
                "step" => c.step = value()?,
                "buffer" => c.buffer_ms = value()?,
                "grace" => c.grace_ms = value()?,
                "slide" => c.wall_slide = value()?,
                "push" => c.wall_jump = value()?,
                "lock" => c.wall_lock_ms = value()?,
                "inherit" => c.inherit_velocity = !c.inherit_velocity,
                "face" => c.face_movement = !c.face_movement,
                "respawn" => c.respawn = !c.respawn,
                "binding" => {
                    let mut names = vec![""];
                    names.extend(input.bindings().iter().map(|b| b.name.as_str()));
                    let current = names
                        .iter()
                        .position(|&key| key == c.jump_action)
                        .unwrap_or_default();
                    c.jump_action = names[(current + 1) % names.len()].into();
                }
                "reset" => {
                    let d = PlatformController2D::default();
                    c.extra = d.extra;
                    c.air_speed = d.air_speed;
                    c.wall_jump = d.wall_jump;
                    c.wall_slide = d.wall_slide;
                    c.wall_lock_ms = d.wall_lock_ms;
                }
                _ => return Err(bad()),
            }
            c.validate(Some(&input))?;
            super::super::atlas::ensure_grid(map)?;
            data.insert(ACTOR.into(), Inspection::collect(&c).stored);
        }
        map.set_components(id, data)?;
        map.validate_components(registry)?;
        registry.start(map, Default::default())?;
        Ok::<_, io::Error>(())
    })?;
    if changed {
        editor.set_terrain(ui)?;
        editor.plugin_event(PluginEvent::SceneChanged);
        editor.draw(ui, false);
    }
    Ok(())
}
