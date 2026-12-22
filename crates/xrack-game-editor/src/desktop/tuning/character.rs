//! A character sheet edits reflected scene data. The two trajectory curves
//! use private flat physics worlds, with no scene events or script callbacks.
use super::{Editor, PluginEvent, Studio, history, invalid};
use crate::{play, studio_ui::CharacterForm};
use std::{fmt::Write, io, time::Duration};
use xrack_ecs::Inspection;
use xrack_game::{
    activity::{CharacterController3D, InputActions},
    map::WorldMap,
    physics::{CharacterMotor, JumpTrace, MotorOptions},
};
use xrack_runtime::Vector3D;

const DRIVER: &str = "CharacterController3D";
const MOTOR: &str = "CharacterMotor";
const STEP_MS: u64 = 20;

fn bad() -> io::Error {
    invalid("Invalid character setting")
}
fn cm(v: f64) -> i64 {
    (v * 100.).round() as i64
}
fn trajectory(m: &CharacterMotor, d: &CharacterController3D, f: &mut CharacterForm) {
    let sample = |cut| {
        m.jump_trace(
            Vector3D::new(0., -9.81, 0.),
            Duration::from_millis(STEP_MS),
            f64::from(d.jump_speed) * 0.01,
            cut,
            150,
        )
    };
    let Some(full) = sample(None) else {
        return;
    };
    let Some(tap) = sample((d.release < 100).then(|| f64::from(d.release) * 0.01)) else {
        return;
    };
    curves(f, full, tap);
}
pub(super) fn curves(f: &mut CharacterForm, full: JumpTrace, tap: JumpTrace) {
    let peak = |s: &JumpTrace| s.heights.iter().copied().fold(0., f64::max);
    let time = |s: &JumpTrace| (s.heights.len().saturating_sub(1) as i64) * STEP_MS as i64;
    f.held_height = cm(peak(&full));
    f.tap_height = cm(peak(&tap));
    if full.landed {
        f.held_ms = time(&full);
    }
    if tap.landed {
        f.tap_ms = time(&tap);
    }
    f.time = ((time(&full).max(time(&tap)) + 99) / 100 * 100).max(200);
    let scale = 182. / (peak(&full).max(peak(&tap))).max(0.05);
    let curve = |s: &JumpTrace| {
        let mut line = String::new();
        for (i, &height) in s.heights.iter().enumerate() {
            let verb = if i == 0 { 'M' } else { 'L' };
            let x = 5. + i as f64 * STEP_MS as f64 / f.time as f64 * 418.;
            let y = 202. - height * scale;
            let _ = write!(line, "{verb}{x:.2} {y:.2}");
        }
        line
    };
    f.full = curve(&full);
    f.tap = curve(&tap);
}

pub(super) struct Sheet {
    actor: u32,
    tab: i64,
    side: bool,
}

impl Sheet {
    pub(super) fn open(editor: &Editor, actor: u32, ui: &mut Studio) -> io::Result<Self> {
        let map = editor.doc.current();
        let tab = if map
            .scene
            .components(actor)
            .is_some_and(|c| c.contains_key(MOTOR) && !c.contains_key(DRIVER))
        {
            1
        } else {
            0
        };
        let side = super::platform::assigned(map, actor);
        let sheet = Self { actor, tab, side };
        sheet.publish(map, ui)?;
        ui.set_motor_open(true);
        Ok(sheet)
    }

    fn publish(&self, map: &WorldMap, ui: &mut Studio) -> io::Result<()> {
        let id = self.actor;
        let p = map.objects.iter().find(|p| p.id == id).ok_or_else(bad)?;
        if self.side {
            return super::platform::publish(map, id, self.tab, ui);
        }
        let motor = play::read::<CharacterMotor>(map, id, MOTOR);
        let driver = play::read::<CharacterController3D>(map, id, DRIVER);
        let attached = motor.is_some();
        let controlled = driver.is_some();
        let m = motor.unwrap_or_default();
        let d = driver.unwrap_or_default();
        let o = m.options;
        let mut f = CharacterForm {
            actor: id.into(),
            label: map.label(id).unwrap_or(&p.kind).into(),
            multiple: map.objects.len() > 1,
            tab: self.tab,
            attached,
            controlled,
            speed: d.speed.into(),
            accel: d.acceleration.into(),
            heading: d.heading.into(),
            jump_action: d.jump_action.clone(),
            jump_speed: d.jump_speed.into(),
            release: d.release.into(),
            radius: cm(m.radius),
            segment: cm(m.segment),
            step_height: m.step_height.map_or(-1, cm),
            snap: o.snap_distance.map_or(-1, cm),
            slope: o.max_slope.map_or(-1, |n| n.round() as i64),
            mass: o.push_mass.round() as i64,
            gravity: o.gravity.map_or(-981, |v| cm(v[1])),
            grace: o.grace_ms.into(),
            buffer: o.buffer_ms.into(),
            extra: o.air_jumps.into(),
            air_speed: cm(o.air_jump_speed),
            wall_slide: cm(o.wall_slide),
            wall_jump: cm(o.wall_jump),
            wall_lock: o.wall_lock_ms.into(),
            inherit: o.inherit_platform_velocity,
            control: o.mid_air_control,
            supports: m.step_requires_support,
            reports: o.report_hits,
            ..Default::default()
        };
        trajectory(&m, &d, &mut f);
        ui.set_motor_form(f);
        Ok(())
    }

    pub(super) fn action(
        &mut self,
        editor: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        n: i64,
    ) -> io::Result<()> {
        match verb {
            "actor" => {
                let list = &editor.doc.current().objects;
                let row = list
                    .iter()
                    .position(|p| p.id == self.actor)
                    .ok_or_else(bad)?;
                self.actor =
                    list[(row as i64 + n.signum()).rem_euclid(list.len() as i64) as usize].id;
            }
            "tab" if (0..3).contains(&n) => self.tab = n,
            "dimension" => {
                self.side = !self.side;
                self.tab = 0;
            }
            "undo" | "redo" => history(editor, ui, verb)?,
            _ if self.side => super::platform::edit(editor, ui, self.actor, verb, n)?,
            _ => {
                let actor = self.actor;
                let profile = editor.inspector.profile();
                let changed = editor.doc.transaction("Edit character movement", |map| {
                    let mut data = map.scene.components(actor).cloned().unwrap_or_default();
                    let input =
                        play::read::<InputActions>(map, actor, "InputActions").unwrap_or_default();
                    match verb {
                        "attach" if data.contains_key(MOTOR) => {
                            profile
                                .detach_data(&mut data, DRIVER)
                                .map_err(io::Error::other)?;
                            profile
                                .detach_data(&mut data, MOTOR)
                                .map_err(io::Error::other)?;
                        }
                        "attach" => profile
                            .attach_data(&mut data, MOTOR)
                            .map_err(io::Error::other)?,
                        "drive" if data.contains_key(DRIVER) => {
                            profile
                                .detach_data(&mut data, DRIVER)
                                .map_err(io::Error::other)?;
                        }
                        "drive" => {
                            profile
                                .attach_data(&mut data, DRIVER)
                                .map_err(io::Error::other)?;
                            let mut driver = CharacterController3D::default();
                            if !input.has_action(&driver.jump_action) {
                                driver.jump_action = if input.has_action("jump") {
                                    "jump".into()
                                } else {
                                    String::new()
                                };
                            }
                            data.insert(DRIVER.into(), Inspection::collect(&driver).stored);
                        }
                        "speed" | "accel" | "heading" | "binding" | "jump" | "release" => {
                            let mut d = play::read::<CharacterController3D>(map, actor, DRIVER)
                                .ok_or_else(bad)?;
                            match verb {
                                "speed" => d.speed = n.try_into().map_err(|_| bad())?,
                                "accel" => d.acceleration = n.try_into().map_err(|_| bad())?,
                                "heading" => d.heading = n.try_into().map_err(|_| bad())?,
                                "jump" => d.jump_speed = n.try_into().map_err(|_| bad())?,
                                "release" => d.release = n.try_into().map_err(|_| bad())?,
                                "binding" => {
                                    let mut names = vec![""];
                                    names.extend(input.bindings().iter().map(|b| b.name.as_str()));
                                    let at = names
                                        .iter()
                                        .position(|&s| s == d.jump_action)
                                        .unwrap_or_default();
                                    d.jump_action = names[(at + 1) % names.len()].into();
                                }
                                _ => return Err(bad()),
                            }
                            d.validate(&input).map_err(invalid)?;
                            data.insert(DRIVER.into(), Inspection::collect(&d).stored);
                        }
                        _ => {
                            let mut m =
                                play::read::<CharacterMotor>(map, actor, MOTOR).ok_or_else(bad)?;
                            tune(&mut m, verb, n)?;
                            data.insert(MOTOR.into(), Inspection::collect(&m).stored);
                        }
                    }
                    map.set_components(actor, data)?;
                    map.validate_components(profile)?;
                    profile.start(map, Default::default())?;
                    Ok::<_, io::Error>(())
                })?;
                if changed {
                    editor.plugin_event(PluginEvent::SceneChanged);
                    editor.draw(ui, false);
                }
            }
        }
        self.publish(editor.doc.current(), ui)
    }
}

fn tune(m: &mut CharacterMotor, verb: &str, n: i64) -> io::Result<()> {
    let metres = n as f64 * 0.01;
    let o = &mut m.options;
    match verb {
        "radius" if (1..=10000).contains(&n) => m.radius = metres,
        "segment" if (0..=10000).contains(&n) => m.segment = metres,
        "step" if (-1..=10000).contains(&n) => m.step_height = (n != -1).then_some(metres),
        "snap" if (-1..=10000).contains(&n) => o.snap_distance = (n != -1).then_some(metres),
        "slope" if (-1..=89).contains(&n) => o.max_slope = (n != -1).then_some(n as f64),
        "mass" => o.push_mass = n as f64,
        "control" => o.mid_air_control = !o.mid_air_control,
        "inherit" => o.inherit_platform_velocity = !o.inherit_platform_velocity,
        "support" => m.step_requires_support = !m.step_requires_support,
        "hits" => o.report_hits = !o.report_hits,
        "gravity" if (-100000..=100000).contains(&n) => {
            let [x, _, z] = o.gravity.unwrap_or_default();
            o.gravity = (x != 0. || z != 0. || n != -981).then_some([x, metres, z]);
        }
        "grace" => o.grace_ms = n.try_into().map_err(|_| bad())?,
        "buffer" => o.buffer_ms = n.try_into().map_err(|_| bad())?,
        "extra" => o.air_jumps = n.try_into().map_err(|_| bad())?,
        "air" => o.air_jump_speed = metres,
        "slide" => o.wall_slide = metres,
        "push" => o.wall_jump = metres,
        "lock" => o.wall_lock_ms = n.try_into().map_err(|_| bad())?,
        "reset" => {
            let default = MotorOptions::default();
            o.air_jump_speed = default.air_jump_speed;
            o.air_jumps = default.air_jumps;
            o.mid_air_control = default.mid_air_control;
            o.wall_jump = default.wall_jump;
            o.wall_slide = default.wall_slide;
            o.wall_lock_ms = default.wall_lock_ms;
        }
        _ => return Err(bad()),
    }
    if !m.valid() {
        return Err(bad());
    }
    Ok(())
}
