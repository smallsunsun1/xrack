//! Fixed-step melee actions. Intent and root motion run before physics;
//! weapon contacts run against the actual post-physics transforms.
mod geometry;
#[cfg(test)]
mod tests;
mod track;
use crate::{
    FixedTime,
    abilities::{self, SkillSet},
    brain::{self, CastStarted},
    combat::{self, CombatEvent, Rejected, Vitals},
    map::Placement,
    physics::CharacterMotor,
    transform::{GlobalTransform, LocalTransform},
};
pub use geometry::{Point, swept_contact};
use std::collections::BTreeMap;
pub use track::{AttackSet, Sample, Strike, WeaponPose};
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};

#[derive(Component, Reflect, Debug, Clone, Copy)]
pub struct HurtSphere {
    pub height_cm: i32,
    #[inspect(min = 1, max = 1000)]
    pub radius_cm: u32,
}
impl Default for HurtSphere {
    fn default() -> Self {
        Self {
            height_cm: 100,
            radius_cm: 42,
        }
    }
}

#[derive(Component, Reflect, Default, Clone, Copy, Debug)]
pub struct Stagger {
    pub until: u64,
}

#[derive(Component, Reflect, Default, Clone, Copy, Debug)]
pub struct Swing {
    pub slot: u32,
    pub target: u32,
    pub started: u64,
    pub frame: f64,
    pub previous_frame: f64,
    pub hit: bool,
    pub(crate) occluded: bool,
    pub queued: Option<u32>,
    automatic: bool,
    forward: [f64; 2],
    previous_origin: Point,
    previous_target: Point,
    recovery_until: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct SocketSample {
    pub actor: Entity,
    pub grip: Point,
    pub tip: Point,
}
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub source: Entity,
    pub target: Entity,
    pub slot: u32,
    pub frame: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Miss {
    pub source: Entity,
    pub slot: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Staggered {
    pub actor: Entity,
    pub ticks: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct ComboQueued {
    pub actor: Entity,
    pub slot: u32,
}

pub fn staggered(w: &World, id: Entity) -> bool {
    w.get::<Stagger>(id)
        .is_some_and(|st| w.resource::<FixedTime>().is_some_and(|t| t.tick < st.until))
}

fn origin(w: &World, id: Entity) -> Option<Point> {
    let p = w.get::<GlobalTransform>(id)?.current.origin();
    Some([p.x, p.y, p.z])
}
fn facing([x, z]: [f64; 2], [right, back]: [f64; 2]) -> [f64; 2] {
    [-z * right - x * back, x * right - z * back]
}
fn oriented(mut p: WeaponPose, forward: [f64; 2], at: Point) -> WeaponPose {
    for end in [&mut p.grip, &mut p.tip] {
        let [x, z] = facing(forward, [end[0], end[2]]);
        *end = [at[0] + x, at[1] + end[1], at[2] + z];
    }
    p
}

/// Rotation and model-origin correction for the currently playing attack.
/// The controller already moved the actor. Subtract the baked translation
/// from the visual root only, leaving the simulation transform untouched.
pub fn model_pose(w: &World, id: Entity, alpha: f64) -> Option<(f64, [f64; 2])> {
    let swing = w.get::<Swing>(id)?;
    let strike = w.get::<AttackSet>(id)?.get(swing.slot)?;
    let yaw = (-swing.forward[0]).atan2(-swing.forward[1]).to_degrees();
    let offset = if strike.motion_root.is_empty() {
        [0.; 2]
    } else {
        let alpha = if alpha.is_finite() {
            alpha.clamp(0., 1.)
        } else {
            1.
        };
        let frame = swing.previous_frame + (swing.frame - swing.previous_frame) * alpha;
        facing(swing.forward, strike.sample(frame)?.root)
    };
    Some((yaw, offset))
}

/// The presentation can attach a weapon to exactly the pose used for contact.
pub fn socket(w: &World, id: Entity, name: &str) -> Option<WeaponPose> {
    let swing = w.get::<Swing>(id)?;
    let strike = w.get::<AttackSet>(id)?.get(swing.slot)?;
    if name != strike.socket {
        return None;
    }
    Some(oriented(
        strike.sample(swing.frame)?,
        swing.forward,
        origin(w, id)?,
    ))
}

pub fn combo_open(w: &World, id: Entity, next: u32, target: u32) -> bool {
    let Some(s) = w.get::<Swing>(id) else {
        return false;
    };
    let Some(track) = w.get::<AttackSet>(id).and_then(|a| a.get(s.slot)) else {
        return false;
    };
    s.target == target
        && s.hit
        && s.queued.is_none()
        && !staggered(w, id)
        && !track.combo_next.is_empty()
        && w.get::<SkillSet>(id)
            .and_then(|set| set.slot(&track.combo_next))
            == Some(next)
        && s.frame >= f64::from(track.combo_open)
        && (s.frame < f64::from(track.combo_close) + 1.
            || s.previous_frame < f64::from(track.combo_open))
}

pub(crate) fn begin(
    w: &mut World,
    id: Entity,
    target: Entity,
    slot: u32,
    automatic: bool,
    time: FixedTime,
) -> Result<(), Rejected> {
    combat::check_slot(w, id, target, slot)?;
    let p = origin(w, id).ok_or(Rejected::MissingActor)?;
    let q = origin(w, target).ok_or(Rejected::InvalidTarget)?;
    let target = w
        .get::<Placement>(target)
        .filter(|p| p.id != 0)
        .ok_or(Rejected::InvalidTarget)?
        .id;
    let (dx, dz) = (q[0] - p[0], q[2] - p[2]);
    let distance = dx.hypot(dz);
    let forward = if distance > 1e-8 {
        [dx / distance, dz / distance]
    } else {
        [0., -1.]
    };
    w.insert(
        id,
        Swing {
            slot,
            target,
            automatic,
            started: time.tick,
            forward,
            previous_origin: p,
            previous_target: q,
            ..Default::default()
        },
    )
    .map_err(|_| Rejected::MissingActor)?;
    stop_motor(w, id);
    if let Some(v) = w.get_mut::<Vitals>(id) {
        v.casting = 2;
    }
    w.send(CastStarted(id));
    Ok(())
}
fn stop_motor(w: &mut World, id: Entity) {
    if let Some(motor) = w.get_mut::<CharacterMotor>(id) {
        motor.velocity[0] = 0.;
        motor.velocity[2] = 0.;
    }
}
pub(crate) fn interrupt(w: &mut World, id: Entity) -> bool {
    if w.remove::<Swing>(id).is_none() {
        return false;
    }
    stop_motor(w, id);
    true
}

pub(crate) enum Progress {
    Continue,
    Follow(u32, EntityRef),
    Finish,
}

/// Commands from the previous tick use the pose that was actually visible
/// to that tick's handler. Only an accepted, confirmed hit can chain.
pub(crate) fn advance(
    w: &mut World,
    id: Entity,
    target: Option<Entity>,
    time: FixedTime,
    command: Option<crate::abilities::CastRequest>,
) -> Progress {
    let Some(mut swing) = w.get::<Swing>(id).copied() else {
        return Progress::Finish;
    };
    let allowed = target.is_some_and(|e| {
        w.get::<Vitals>(e).is_some_and(Vitals::alive)
            && (!swing.automatic || crate::perception::retains(w, id, e))
    });
    if !w.get::<Vitals>(id).is_some_and(Vitals::alive) || !allowed && !swing.hit {
        brain::cancel_cast(w, id);
        return Progress::Continue;
    }
    if let Some(crate::abilities::CastRequest { slot, target: key }) = command {
        if allowed && combo_open(w, id, slot, key.id().unwrap_or(0)) {
            swing.queued = Some(slot);
            w.send(ComboQueued { actor: id, slot });
        } else {
            w.send(CombatEvent::Rejected {
                source: id,
                reason: Rejected::Busy,
            });
        }
    }
    let Some(track) = w.get::<AttackSet>(id).and_then(|a| a.get(swing.slot)) else {
        brain::cancel_cast(w, id);
        return Progress::Continue;
    };
    let end = f64::from(track.last_frame());
    if swing.frame >= end {
        w.remove::<Swing>(id);
        stop_motor(w, id);
        if !swing.hit {
            w.send(Miss {
                source: id,
                slot: swing.slot,
            });
        }
        let recovery = swing.recovery_until.saturating_sub(time.tick) as u32;
        if let Some(v) = w.get_mut::<Vitals>(id) {
            v.casting = recovery;
        }
        if let Some(slot) = swing.queued.filter(|_| allowed) {
            if let Some(v) = w.get_mut::<Vitals>(id) {
                v.casting = 0;
            }
            if target.is_some_and(|t| combat::check_slot(w, id, t, slot).is_ok()) {
                return Progress::Follow(slot, EntityRef::new(swing.target));
            }
            if let Some(v) = w.get_mut::<Vitals>(id) {
                v.casting = recovery;
            }
            w.send(CombatEvent::Rejected {
                source: id,
                reason: Rejected::Busy,
            });
        }
        return Progress::Continue;
    }
    swing.occluded = false;
    swing.previous_frame = swing.frame;
    let dt = time.delta.as_secs_f64();
    // A longer telegraph holds the opening pose. The first active frame
    // still lands on the declared windup step. Keep the frame index exact
    // at integer boundaries even for clips sampled at a different FPS.
    let per_step = time.delta.as_nanos() * u128::from(track.fps);
    let windup = abilities::timing(w, id, swing.slot).map_or(0, |t| t.windup);
    let lead =
        (u128::from(windup) * per_step).saturating_sub(u128::from(track.hit_frame) * 1_000_000_000);
    let elapsed = u128::from(time.tick.saturating_sub(swing.started)).saturating_mul(per_step);
    swing.frame = (elapsed.saturating_sub(lead) as f64 / 1e9).min(end);
    let motion = track
        .sample(swing.previous_frame)
        .zip(track.sample(swing.frame))
        .map(|(a, b)| {
            facing(
                swing.forward,
                [b.root[0] - a.root[0], b.root[1] - a.root[1]],
            )
        })
        .unwrap_or_default();
    if let Some([x, _, z]) = origin(w, id)
        && w.parent(id).is_none()
        && dt > 0.
    {
        let step = crate::pursuit::clip_displacement(w, [x, z], motion);
        if let Some(motor) = w.get_mut::<CharacterMotor>(id) {
            motor.velocity[0] = step[0] / dt;
            motor.velocity[2] = step[1] / dt;
        } else if let Some(t) = w.get_mut::<LocalTransform>(id) {
            let p = t.0.origin();
            t.set_position(p.x + step[0], p.y, p.z + step[1]);
        }
    }
    if let Some(v) = w.get_mut::<Vitals>(id) {
        v.casting = 2;
    }
    if let Some(state) = w.get_mut::<Swing>(id) {
        *state = swing;
    }
    Progress::Continue
}

fn contact(track: &Strike, swing: Swing, p: Point, q: Point, body: HurtSphere) -> Option<u32> {
    let from = swing.previous_frame.max(f64::from(track.hit_frame));
    let to = swing.frame.min(f64::from(track.hit_end));
    if from > to || swing.hit || swing.occluded || swing.frame <= swing.previous_frame {
        return None;
    }
    // Work in target-relative coordinates so motion by either party counts.
    let pose = |f: f64| -> Option<WeaponPose> {
        let t = ((f - swing.previous_frame) / (swing.frame - swing.previous_frame)).clamp(0., 1.);
        let a = geometry::lerp(swing.previous_origin, p, t);
        let b = geometry::lerp(swing.previous_target, q, t);
        Some(oriented(
            track.sample(f)?,
            swing.forward,
            [a[0] - b[0], a[1] - b[1], a[2] - b[2]],
        ))
    };
    let mut previous = pose(from)?;
    let center = [0., f64::from(body.height_cm) * 0.01, 0.];
    let radius = (f64::from(body.radius_cm) + f64::from(track.radius_cm)) * 0.01;
    let keys = track
        .samples
        .iter()
        .map(|s| f64::from(s.frame))
        .filter(|f| *f > from && *f < to);
    for frame in keys.chain(std::iter::once(to)) {
        let current = pose(frame)?;
        if swept_contact(previous, current, center, radius) {
            return Some(frame.ceil() as u32);
        }
        previous = current;
    }
    None
}

fn stun(w: &mut World, target: Entity, millis: u32, time: FixedTime) {
    if millis == 0 || !w.get::<Vitals>(target).is_some_and(Vitals::alive) {
        return;
    }
    let ticks = (u128::from(millis) * 1_000_000)
        .div_ceil(time.delta.as_nanos().max(1))
        .min(u128::from(u32::MAX)) as u32;
    let until = time
        .tick
        .saturating_add(u64::from(ticks))
        .max(w.get::<Stagger>(target).map_or(0, |s| s.until));
    brain::cancel_cast(w, target);
    w.remove::<brain::CastOrder>(target);
    if let Some(orders) = w.get_mut::<abilities::AbilityControl>(target) {
        *orders = Default::default();
    }
    stop_motor(w, target);
    if let Some(v) = w.get_mut::<Vitals>(target) {
        v.hurt = until.saturating_sub(time.tick) as u32;
    }
    let _ = w.insert(target, Stagger { until });
    w.send(Staggered {
        actor: target,
        ticks,
    });
}

pub(crate) fn resolve(w: &mut World) {
    if w.query::<Swing>().next().is_none() {
        return;
    }
    let Some(time) = w.resource::<FixedTime>().copied() else {
        return;
    };
    let keys: BTreeMap<_, _> = w.query::<Placement>().map(|(e, p)| (p.id, e)).collect();
    let actors: Vec<_> = w.ordered::<Swing>().map(|(id, _)| id).collect();
    for id in actors {
        let Some(mut swing) = w.get::<Swing>(id).copied() else {
            continue;
        };
        let Some(&target) = keys.get(&swing.target) else {
            brain::cancel_cast(w, id);
            continue;
        };
        let (Some(p), Some(q)) = (origin(w, id), origin(w, target)) else {
            continue;
        };
        let Some(track) = w.get::<AttackSet>(id).and_then(|a| a.get(swing.slot)) else {
            continue;
        };
        let body = w.get::<HurtSphere>(target).copied().unwrap_or_default();
        let hit = contact(track, swing, p, q, body);
        let stagger = track.stagger_ms;
        if let Some(local) = track.sample(swing.frame) {
            let pose = oriented(local, swing.forward, p);
            w.send(SocketSample {
                actor: id,
                grip: pose.grip,
                tip: pose.tip,
            });
        }
        swing.previous_origin = p;
        swing.previous_target = q;
        if let Some(frame) = hit {
            if let Some(v) = w.get_mut::<Vitals>(id) {
                v.casting = 0;
            }
            match combat::cast_slot(w, id, target, swing.slot) {
                Ok(CombatEvent::Cast { amount, .. }) => {
                    swing.hit = true;
                    let delay = w.get::<Vitals>(id).map_or(0, |v| v.casting);
                    swing.recovery_until = time.tick.saturating_add(u64::from(delay));
                    w.send(Contact {
                        source: id,
                        target,
                        slot: swing.slot,
                        frame,
                    });
                    if amount > 0 {
                        stun(w, target, stagger, time);
                    }
                }
                Err(reason) => {
                    brain::cancel_cast(w, id);
                    w.send(CombatEvent::Rejected { source: id, reason });
                    continue;
                }
                _ => {
                    brain::cancel_cast(w, id);
                    continue;
                }
            }
            if let Some(v) = w.get_mut::<Vitals>(id) {
                v.casting = 2;
            }
        }
        if let Some(s) = w.get_mut::<Swing>(id) {
            *s = swing;
        }
    }
}
