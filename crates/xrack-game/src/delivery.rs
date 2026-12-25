//! Delayed combat is part of the fixed simulation. Positions and remaining
//! times live on the owning actor, never on a renderer or an OS timer.
use crate::{
    FixedTime, abilities,
    combat::{self, Attributes, CombatEvent, Rejected, Skill, SkillKind, Vitals},
    effects::{Cue, FeedbackEvent, Trigger},
    map::Placement,
    perception::Faction,
    transform::{GlobalTransform, LocalTransform},
};
use std::{collections::BTreeMap, io};
use xrack_ecs::{Component, Entity, Reflect, World};
use xrack_runtime::native::game_catalog::DeliverySpec;

const MAX_ACTIVE: usize = 32;

/// A slot's authored distances and fixed-step timings.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Component, Reflect)]
pub struct Delivery {
    pub projectile_speed: u32,
    pub radius: u32,
    pub knockback_cm: u32,
    pub tick_damage: u32,
    pub interval: u32,
    pub duration: u32,
    pub launch_sound: u32,
    pub launch_particles: u32,
    pub hit_sound: u32,
    pub hit_particles: u32,
}
impl Delivery {
    pub fn from_spec(s: DeliverySpec, rate: u32) -> io::Result<Self> {
        let result = Self {
            projectile_speed: s.projectile_speed,
            radius: s.radius,
            knockback_cm: s.knockback_cm,
            tick_damage: s.tick_damage,
            interval: s.interval.ticks(rate),
            duration: s.duration.ticks(rate),
            launch_sound: s.launch_sound,
            launch_particles: s.launch_particles,
            hit_sound: s.hit_sound,
            hit_particles: s.hit_particles,
        };
        if rate == 0 || !s.valid() || !result.valid() {
            return Err(io::Error::other("Invalid skill delivery"));
        }
        Ok(result)
    }
    pub fn valid(self) -> bool {
        self.projectile_speed <= 10_000
            && self.radius <= 1_000
            && self.knockback_cm <= 10_000
            && if self.tick_damage == 0 {
                self.interval == 0 && self.duration == 0
            } else {
                self.tick_damage <= 10_000
                    && self.interval > 0
                    && self.duration >= self.interval
                    && self.duration <= 60_000
                    && self.duration / self.interval <= 1_000
            }
    }
}

/// Placement IDs are soft references. A removed target dissipates its shots.
#[derive(Default, Clone, Debug, Reflect)]
pub struct Projectile {
    pub target: u32,
    pub slot: u32,
    pub position: [f64; 2],
    pub remaining: f64,
    damage: u32,
    delivery: Delivery,
    effects: Vec<Skill>,
}
#[derive(Default, Clone, Debug, Component, Reflect)]
pub struct Flights {
    pub shots: Vec<Projectile>,
}

#[derive(Default, Clone, Debug, Reflect)]
pub struct Affliction {
    pub source: u32,
    pub slot: u32,
    pub damage: u32,
    pub interval: u32,
    pub next: u32,
    pub remaining: u32,
}
#[derive(Default, Clone, Debug, Component, Reflect)]
pub struct Afflictions {
    pub active: Vec<Affliction>,
}

#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub source: Entity,
    pub target: Entity,
    pub slot: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Expired {
    pub source: Entity,
    pub slot: u32,
}

fn position(w: &World, id: Entity) -> Option<[f64; 2]> {
    let p = w.get::<GlobalTransform>(id)?.current.origin();
    (p.x.is_finite() && p.z.is_finite()).then_some([p.x, p.z])
}
fn placement(w: &World, id: Entity) -> u32 {
    w.get::<Placement>(id).map_or(0, |p| p.id)
}
fn alive(w: &World, id: Entity) -> bool {
    w.has::<Attributes>(id) && w.get::<Vitals>(id).is_some_and(Vitals::alive)
}

pub(crate) fn preflight(
    w: &World,
    source: Entity,
    target: Entity,
    slot: u32,
    kind: SkillKind,
) -> Result<Delivery, Rejected> {
    let d = if slot == 0 {
        w.get::<Delivery>(source).copied().unwrap_or_default()
    } else {
        abilities::additional(w, source, slot)?.delivery
    };
    if d == Delivery::default() {
        return Ok(d);
    }
    if !d.valid() || kind != SkillKind::Damage {
        return Err(Rejected::InvalidSkillSource);
    }
    if placement(w, source) == 0
        || placement(w, target) == 0
        || position(w, source).is_none()
        || position(w, target).is_none()
    {
        return Err(Rejected::InvalidTarget);
    }
    if d.projectile_speed > 0
        && w.get::<Flights>(source)
            .is_some_and(|f| f.shots.len() >= MAX_ACTIVE)
    {
        return Err(Rejected::Busy);
    }
    Ok(d)
}

pub(crate) fn cue(w: &mut World, id: Entity, d: Delivery, launch: bool) {
    let (sound, particles, trigger) = if launch {
        (d.launch_sound, d.launch_particles, Trigger::Cast)
    } else {
        (d.hit_sound, d.hit_particles, Trigger::Impact)
    };
    if sound == 0 && particles == 0 {
        return;
    }
    let Some(g) = w.get::<GlobalTransform>(id) else {
        return;
    };
    let p = g.current.origin();
    w.send(FeedbackEvent {
        entity: id,
        tick: w.resource::<FixedTime>().map_or(0, |t| t.tick),
        position: [p.x, p.y, p.z],
        cue: Cue {
            sound,
            particles,
            trigger,
        },
    });
}

pub(crate) fn launch(
    w: &mut World,
    source: Entity,
    target: Entity,
    slot: u32,
    skill: Skill,
    d: Delivery,
    extra: &[(Entity, Skill)],
) -> CombatEvent {
    let shot = Projectile {
        target: placement(w, target),
        slot,
        position: position(w, source).unwrap_or_default(),
        remaining: f64::from(skill.range) * 2.,
        damage: skill.strength,
        delivery: d,
        effects: extra
            .iter()
            .filter_map(|(id, e)| (*id == target).then_some(*e))
            .collect(),
    };
    if !w.has::<Flights>(source) {
        let _ = w.insert(source, Flights::default());
    }
    if let Some(flights) = w.get_mut::<Flights>(source) {
        flights.shots.push(shot);
    }
    let event = CombatEvent::Launched {
        source,
        target,
        slot,
    };
    w.send(event);
    event
}

fn burn(w: &mut World, id: Entity, source: u32, slot: u32, d: Delivery) {
    if d.tick_damage == 0 {
        return;
    }
    let item = Affliction {
        source,
        slot,
        damage: d.tick_damage,
        interval: d.interval,
        next: d.interval,
        remaining: d.duration,
    };
    if !w.has::<Afflictions>(id) {
        let _ = w.insert(id, Afflictions::default());
    }
    if let Some(list) = w.get_mut::<Afflictions>(id) {
        if let Some(old) = list
            .active
            .iter_mut()
            .find(|v| v.source == source && v.slot == slot)
        {
            *old = item;
        } else if list.active.len() < MAX_ACTIVE {
            list.active.push(item);
        }
    }
}

fn push(w: &mut World, source: Entity, target: Entity, cm: u32) {
    if cm == 0 || w.parent(target).is_some() {
        return;
    }
    let (Some(a), Some(b)) = (position(w, source), position(w, target)) else {
        return;
    };
    let dir = [b[0] - a[0], b[1] - a[1]];
    let len = dir[0].hypot(dir[1]);
    if len <= 1e-8 {
        return;
    }
    let delta = dir.map(|v| v / len * f64::from(cm) * 0.01);
    let allowed = crate::pursuit::clip_displacement(w, b, delta);
    if let Some(local) = w.get_mut::<LocalTransform>(target) {
        let p = local.0.origin();
        local.set_position(p.x + allowed[0], p.y, p.z + allowed[1]);
    }
}

pub(crate) fn impact(
    w: &mut World,
    source: Entity,
    target: Entity,
    slot: u32,
    skill: &Skill,
    d: Delivery,
) -> Result<CombatEvent, Rejected> {
    let center = position(w, target);
    let mut victims = Vec::new();
    if d.radius > 0
        && let Some(p) = center
    {
        let team = w.get::<Faction>(source).map_or(0, |f| f.team);
        for (id, row) in w.query::<Placement>() {
            if id == target
                || id == source
                || !alive(w, id)
                || w.get::<Faction>(id).map_or(0, |f| f.team) == team
            {
                continue;
            }
            if let Some(q) = position(w, id)
                && (q[0] - p[0]).hypot(q[1] - p[1]) <= f64::from(d.radius)
            {
                victims.push((row.id, id));
            }
        }
        victims.sort_unstable_by_key(|v| v.0);
    }
    let owner = placement(w, source);
    let apply = |w: &mut World, id| -> Result<CombatEvent, Rejected> {
        let hit = combat::apply_effect(w, source, id, skill)?;
        if alive(w, id) {
            burn(w, id, owner, slot, d);
            push(w, source, id, d.knockback_cm);
        }
        w.send(Impact {
            source,
            target: id,
            slot,
        });
        Ok(hit)
    };
    let primary = apply(w, target)?;
    cue(w, target, d, false);
    for (_, id) in victims {
        if alive(w, id) {
            apply(w, id)?;
        }
    }
    Ok(primary)
}

fn damage_ticks(w: &mut World, keys: &BTreeMap<u32, Entity>) {
    let targets: Vec<_> = w.ordered::<Afflictions>().map(|(id, _)| id).collect();
    for target in targets {
        let Some(mut rows) = w.remove::<Afflictions>(target) else {
            continue;
        };
        rows.active.retain_mut(|dot| {
            let Some(&source) = keys.get(&dot.source) else {
                return false;
            };
            if !alive(w, target) || dot.remaining == 0 || dot.interval == 0 {
                return false;
            }
            dot.remaining -= 1;
            dot.next = dot.next.saturating_sub(1);
            if dot.next == 0 {
                let skill = Skill {
                    kind: SkillKind::Damage,
                    strength: dot.damage,
                    ..Default::default()
                };
                if combat::apply_hit(w, source, target, &skill, Some(dot.damage)).is_err() {
                    return false;
                }
                dot.next = dot.interval;
            }
            dot.remaining > 0 && alive(w, target)
        });
        if !rows.active.is_empty() && alive(w, target) {
            let _ = w.insert(target, rows);
        }
    }
}

fn fly(
    w: &mut World,
    source: Entity,
    shot: &mut Projectile,
    keys: &BTreeMap<u32, Entity>,
    seconds: f64,
) -> Option<bool> {
    let &target = keys.get(&shot.target)?;
    if !alive(w, target) {
        return None;
    }
    let p = position(w, target)?;
    let vector = [p[0] - shot.position[0], p[1] - shot.position[1]];
    let dist = vector[0].hypot(vector[1]);
    let advance = (f64::from(shot.delivery.projectile_speed) * seconds).min(shot.remaining);
    let delta = if dist > advance && dist > 1e-9 {
        vector.map(|v| v * advance / dist)
    } else {
        vector
    };
    if !crate::pursuit::allows_flight(w, source, shot.position, delta) {
        return None;
    }
    if advance + 1e-9 < dist {
        if advance >= shot.remaining {
            return None;
        }
        for (x, v) in shot.position.iter_mut().zip(vector) {
            *x += v * advance / dist;
        }
        shot.remaining -= advance;
        return Some(true);
    }
    let skill = Skill {
        strength: shot.damage,
        kind: SkillKind::Damage,
        ..Default::default()
    };
    impact(w, source, target, shot.slot, &skill, shot.delivery).ok()?;
    for extra in &shot.effects {
        if alive(w, target) {
            combat::apply_effect(w, source, target, extra).ok()?;
        }
    }
    Some(false)
}

pub(crate) fn step(w: &mut World, seconds: f64) {
    if w.query::<Afflictions>().next().is_none() && w.query::<Flights>().next().is_none() {
        return;
    }
    let keys = w.query::<Placement>().map(|(id, p)| (p.id, id)).collect();
    // Previously active effects tick first. A new burn waits a full interval.
    damage_ticks(w, &keys);
    let owners: Vec<_> = w.ordered::<Flights>().map(|(id, _)| id).collect();
    for source in owners {
        let Some(mut flights) = w.remove::<Flights>(source) else {
            continue;
        };
        flights
            .shots
            .retain_mut(|shot| match fly(w, source, shot, &keys, seconds) {
                Some(keep) => keep,
                None => {
                    w.send(Expired {
                        source,
                        slot: shot.slot,
                    });
                    false
                }
            });
        if !flights.shots.is_empty() {
            let _ = w.insert(source, flights);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GameApp, GameError,
        combat::{CombatPlugin, SkillActivation},
        transform::LocalTransform,
    };
    use std::time::Duration;
    fn spawn(app: &mut GameApp, id: u32, x: f64, team: u32) -> Entity {
        app.world.spawn((
            Placement {
                id,
                kind: "unit".into(),
                at: [0, 0],
            },
            LocalTransform::at(x, 0., 0.),
            Faction { team },
            Attributes {
                power: 0,
                armor: 0,
                regen: 0,
                ..Default::default()
            },
        ))
    }
    #[test]
    fn launch_impact_and_periodic_damage_have_distinct_ticks() -> Result<(), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let a = spawn(&mut app, 1, 0., 1);
        let target = spawn(&mut app, 2, 1., 0);
        let enemy = spawn(&mut app, 3, 2., 0);
        let friend = spawn(&mut app, 4, 1.2, 1);
        let far = spawn(&mut app, 5, 2.2, 0);
        let d = Delivery {
            projectile_speed: 10,
            radius: 1,
            knockback_cm: 50,
            tick_damage: 4,
            interval: 2,
            duration: 6,
            launch_sound: 1,
            hit_particles: 2,
            ..Default::default()
        };
        app.world.insert(a, d).unwrap();
        app.add_plugin(CombatPlugin)?;
        app.propagate();
        let skill = Skill {
            strength: 8,
            cost: 3,
            cooldown: 42,
            ..Default::default()
        };
        assert!(matches!(
            combat::cast(&mut app.world, a, target, &skill),
            Ok(CombatEvent::Launched { .. })
        ));
        assert_eq!(app.world.get::<Vitals>(a).unwrap().mana, 97);
        for _ in 0..4 {
            app.step()?;
        }
        assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 100);
        assert_eq!(app.world.get::<Flights>(a).unwrap().shots.len(), 1);
        app.step()?;
        assert!(app.world.current_events::<SkillActivation>().is_empty());
        assert_eq!(app.world.current_events::<Impact>().len(), 2);
        assert_eq!(
            app.world.current_events::<FeedbackEvent>()[0].cue.particles,
            2
        );
        assert!(!app.world.has::<Flights>(a));
        for id in [friend, far, a] {
            assert_eq!(app.world.get::<Vitals>(id).unwrap().health, 100);
        }
        for id in [target, enemy] {
            assert_eq!(app.world.get::<Vitals>(id).unwrap().health, 92);
        }
        assert_eq!(position(&app.world, target), Some([1.5, 0.]));
        for hp in [92, 88, 88, 84, 84, 80, 80] {
            app.step()?;
            assert_eq!(app.world.get::<Vitals>(target).unwrap().health, hp);
        }
        assert!(!app.world.has::<Afflictions>(target));
        assert_eq!(app.world.get::<Vitals>(a).unwrap().mana, 97);
        Ok(())
    }

    #[test]
    fn missing_target_and_invalid_delivery_leave_no_phantom_hits() -> Result<(), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let a = spawn(&mut app, 1, 0., 1);
        let b = spawn(&mut app, 2, 2., 0);
        app.add_plugin(CombatPlugin)?;
        app.propagate();
        app.world
            .insert(
                a,
                Delivery {
                    tick_damage: 3,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(combat::cast(&mut app.world, a, b, &Skill::default()).is_err());
        assert_eq!(app.world.get::<Vitals>(a).unwrap().mana, 100);
        app.world
            .insert(
                a,
                Delivery {
                    projectile_speed: 10,
                    ..Default::default()
                },
            )
            .unwrap();
        combat::cast(&mut app.world, a, b, &Skill::default()).unwrap();
        app.world.despawn(b);
        let other = spawn(&mut app, 3, 2., 0);
        app.step()?;
        assert_eq!(app.world.current_events::<Expired>().len(), 1);
        assert!(app.world.current_events::<Impact>().is_empty());
        assert_eq!(app.world.get::<Vitals>(other).unwrap().health, 100);
        Ok(())
    }

    #[test]
    fn repeated_burn_refreshes_one_source_and_lethal_tick_fires_once() -> Result<(), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let a = spawn(&mut app, 1, 0., 1);
        let b = spawn(&mut app, 2, 1., 0);
        app.add_plugin(CombatPlugin)?;
        app.propagate();
        app.world
            .insert(
                a,
                Delivery {
                    tick_damage: 5,
                    duration: 6,
                    interval: 2,
                    ..Default::default()
                },
            )
            .unwrap();
        app.world.get_mut::<Vitals>(b).unwrap().health = 7;
        let skill = Skill {
            strength: 1,
            cooldown: 0,
            cost: 0,
            ..Default::default()
        };
        combat::cast(&mut app.world, a, b, &skill).unwrap();
        app.step()?;
        combat::cast(&mut app.world, a, b, &skill).unwrap();
        assert_eq!(app.world.get::<Afflictions>(b).unwrap().active.len(), 1);
        for deaths in [0, 1, 0, 0] {
            app.step()?;
            assert_eq!(
                app.world
                    .current_events::<CombatEvent>()
                    .iter()
                    .filter(|e| matches!(e, CombatEvent::Defeated { .. }))
                    .count(),
                deaths
            );
        }
        assert!(!app.world.has::<Afflictions>(b));
        Ok(())
    }
}
