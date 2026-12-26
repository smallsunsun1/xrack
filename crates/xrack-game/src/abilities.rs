//! Slot zero is the ordinary Skill component, including its link, instance
//! overrides and effect chain. Other slots have independent timers. All
//! slots share the actor's mana, windup lock, recovery and tag policy.
use crate::{
    brain::CastTiming,
    combat::{self, EffectChain, Rejected, Skill, Vitals},
};
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};

pub const MAX_SLOTS: usize = xrack_runtime::native::game_catalog::MAX_ABILITIES;

#[derive(Default, Clone, Debug, Reflect)]
pub struct SkillSlot {
    pub key: String,
    pub skill: Skill,
    pub timing: CastTiming,
    pub chain: EffectChain,
    pub delivery: crate::delivery::Delivery,
}

#[derive(Default, Clone, Debug, Component, Reflect)]
pub struct SkillSet {
    pub primary: String,
    pub automatic: bool,
    pub additional: Vec<SkillSlot>,
}
impl SkillSet {
    pub fn slot(&self, name: &str) -> Option<u32> {
        if !name.is_empty() && self.primary == name {
            return Some(0);
        }
        self.additional
            .iter()
            .position(|s| !name.is_empty() && s.key == name)
            .map(|i| i as u32 + 1)
    }
    pub fn valid(&self) -> bool {
        let mut keys = std::collections::BTreeSet::from([self.primary.as_str()]);
        !self.primary.is_empty()
            && self.additional.len() < MAX_SLOTS
            && self.additional.iter().all(|s| {
                !s.key.is_empty()
                    && keys.insert(&s.key)
                    && s.skill.cooldown > 0
                    && s.skill.strength > 0
                    && s.skill.range > 0
                    && s.delivery.valid()
                    && s.chain.effects.len() <= xrack_runtime::native::game_catalog::MAX_EFFECTS
            })
    }
}

#[derive(Default, Clone, Debug, Component, Reflect)]
pub struct SlotTimers {
    pub remaining: Vec<u32>,
}

#[derive(Default, Clone, Debug, Component, Reflect)]
pub struct AbilityControl {
    pub pending: bool,
    pub slot: u32,
    pub target: EntityRef,
}
/// Both AI and manual controls resolve to a stable target before windup.
/// Internal decisions are reproduced by the fixed step, never injected again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastRequest {
    pub slot: u32,
    pub target: EntityRef,
}
impl CastRequest {
    pub fn validate(self) -> Result<Self, Rejected> {
        if self.slot as usize >= MAX_SLOTS {
            return Err(Rejected::InvalidSkillSource);
        }
        Ok(self)
    }
    pub fn resolve(self, world: &World, source: Entity) -> Result<(Skill, CastTiming), Rejected> {
        self.validate()?;
        Ok((
            skill(world, source, self.slot)?,
            timing(world, source, self.slot)?,
        ))
    }
}
impl AbilityControl {
    /// Enqueue one intent. The fixed-step system checks the target and
    /// resources at start and again on release.
    pub fn request(&mut self, slot: u32, target: EntityRef) -> Result<(), Rejected> {
        if self.pending {
            return Err(Rejected::Busy);
        }
        let CastRequest { slot, target } = CastRequest { slot, target }.validate()?;
        *self = Self {
            pending: true,
            slot,
            target,
        };
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotActivated {
    pub actor: Entity,
    pub target: Entity,
    pub slot: u32,
}

pub(crate) fn additional(world: &World, id: Entity, slot: u32) -> Result<&SkillSlot, Rejected> {
    let index = slot.checked_sub(1).ok_or(Rejected::InvalidSkillSource)? as usize;
    if slot as usize >= MAX_SLOTS {
        return Err(Rejected::InvalidSkillSource);
    }
    world
        .get::<SkillSet>(id)
        .and_then(|s| s.additional.get(index))
        .ok_or(Rejected::InvalidSkillSource)
}
pub fn skill(world: &World, id: Entity, slot: u32) -> Result<Skill, Rejected> {
    if slot == 0 {
        combat::equipped_skill(world, id)
    } else {
        Ok(additional(world, id, slot)?.skill)
    }
}
pub fn timing(world: &World, id: Entity, slot: u32) -> Result<CastTiming, Rejected> {
    if slot == 0 {
        Ok(world.get::<CastTiming>(id).copied().unwrap_or_default())
    } else {
        Ok(additional(world, id, slot)?.timing)
    }
}
pub fn remaining(world: &World, id: Entity, slot: u32) -> Result<u32, Rejected> {
    let vitals = world.get::<Vitals>(id).ok_or(Rejected::MissingActor)?;
    if slot == 0 {
        return Ok(vitals.cooldown);
    }
    additional(world, id, slot)?;
    Ok(world
        .get::<SlotTimers>(id)
        .and_then(|t| t.remaining.get(slot as usize - 1))
        .copied()
        .unwrap_or(0))
}
pub(crate) fn advance(world: &mut World, pulses: &std::collections::BTreeMap<Entity, u8>) {
    for (id, timers) in world.query_mut::<SlotTimers>() {
        let steps = pulses.get(&id).copied().unwrap_or(1);
        for cd in &mut timers.remaining {
            *cd = cd.saturating_sub(steps.into());
        }
    }
}
pub(crate) fn commit(world: &mut World, id: Entity, slot: u32, cd: u32) {
    debug_assert!(slot > 0 && (slot as usize) < MAX_SLOTS);
    if !world.has::<SlotTimers>(id) {
        let _ = world.insert(id, SlotTimers::default());
    }
    if let Some(timers) = world.get_mut::<SlotTimers>(id) {
        let end = slot as usize;
        if timers.remaining.len() < end {
            timers.remaining.resize(end, 0)
        }
        timers.remaining[end - 1] = cd;
    }
}
/// Choose the first castable slot in declared priority order. Fall back to
/// the primary range while waiting so a melee enemy keeps closing distance.
pub(crate) fn choose(world: &World, id: Entity, target: Entity) -> u32 {
    let Some(set) = world.get::<SkillSet>(id) else {
        return 0;
    };
    if world
        .get::<Vitals>(id)
        .is_none_or(|v| !v.alive() || v.casting > 0)
    {
        return 0;
    }
    for slot in 0..=set.additional.len().min(MAX_SLOTS - 1) as u32 {
        if remaining(world, id, slot) == Ok(0)
            && combat::check_slot(world, id, target, slot).is_ok()
        {
            return slot;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GameApp, GameError,
        brain::{Brain, BrainPlugin, CastInterrupted, PendingCast},
        combat::{Attributes, CombatPlugin, SkillEffect, SkillKind},
        map::Placement,
        perception::{Engagement, Faction, Perception},
        transform::LocalTransform,
    };
    use std::time::Duration;
    fn unit(app: &mut GameApp, id: u32, x: f64, team: u32) -> Entity {
        app.world.spawn((
            Placement {
                id,
                kind: "fighter".into(),
                at: [0, 0],
            },
            LocalTransform::at(x, 0., 0.),
            Attributes {
                armor: 0,
                power: 0,
                regen: 0,
                ..Default::default()
            },
            Faction { team },
        ))
    }
    fn fighter(app: &mut GameApp, windup: u32) -> Entity {
        let id = unit(app, 1, 0., 1);
        let primary = Skill {
            cost: 7,
            range: 2,
            strength: 10,
            cooldown: 12,
            ..Default::default()
        };
        let timing = CastTiming {
            recovery: 1,
            windup: 0,
            ..Default::default()
        };
        app.world.insert(id, primary).unwrap();
        app.world.insert(id, timing).unwrap();
        app.world
            .insert(
                id,
                SkillSet {
                    primary: "slash".into(),
                    automatic: true,
                    additional: vec![SkillSlot {
                        key: "bash".into(),
                        delivery: Default::default(),
                        skill: Skill {
                            range: 4,
                            cost: 5,
                            cooldown: 9,
                            strength: 8,
                            ..primary
                        },
                        timing: CastTiming { windup, ..timing },
                        chain: EffectChain {
                            effects: vec![SkillEffect {
                                kind: SkillKind::Shield,
                                strength: 6,
                                duration: 20,
                                ..Default::default()
                            }],
                        },
                    }],
                },
            )
            .unwrap();
        app.world.insert(id, AbilityControl::default()).unwrap();
        app.world.insert(id, Brain::default()).unwrap();
        app.world
            .insert(
                id,
                Perception {
                    sight: 8,
                    leash: 10,
                },
            )
            .unwrap();
        id
    }
    #[test]
    fn automatic_slots_choose_a_hostile_by_distance_then_id_and_tick_independently()
    -> Result<(), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let guard = fighter(&mut app, 0);
        let friend = unit(&mut app, 2, 0.5, 1);
        let other = unit(&mut app, 5, -1., 0);
        let target = unit(&mut app, 3, 1., 0);
        app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
        app.step()?;
        assert_eq!(app.world.current_events::<SlotActivated>()[0].slot, 0);
        assert_eq!(app.world.get::<Engagement>(guard).unwrap().target, 3);
        app.step()?;
        assert_eq!(app.world.current_events::<SlotActivated>()[0].slot, 1);
        let stats = app.world.get::<Vitals>(guard).unwrap();
        assert_eq!((stats.mana, stats.shield.amount), (88, 6));
        assert_eq!(remaining(&app.world, guard, 0), Ok(11));
        assert_eq!(remaining(&app.world, guard, 1), Ok(9));
        assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 82);
        for id in [friend, other] {
            assert_eq!(app.world.get::<Vitals>(id).unwrap().health, 100);
        }
        app.step()?;
        assert!(app.world.current_events::<SlotActivated>().is_empty());
        app.world.get_mut::<Vitals>(target).unwrap().health = 0;
        app.step()?;
        assert_eq!(app.world.get::<Engagement>(guard).unwrap().target, 5);
        Ok(())
    }
    #[test]
    fn leashed_guard_returns_home_and_cancels_unreleased_secondary_skill() -> Result<(), GameError>
    {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let guard = fighter(&mut app, 4);
        let target = unit(&mut app, 3, 7., 0);
        app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
        for _ in 0..100 {
            app.step()?;
            if app.world.has::<PendingCast>(guard) {
                break;
            }
        }
        assert_eq!(app.world.get::<PendingCast>(guard).unwrap().slot, 1);
        assert!(app.world.get::<LocalTransform>(guard).unwrap().0.origin().x > 2.);
        app.world
            .get_mut::<LocalTransform>(target)
            .unwrap()
            .set_position(13., 0., 0.);
        // External placement edits are propagated before the next decision.
        app.propagate();
        app.step()?;
        assert_eq!(app.world.current_events::<CastInterrupted>().len(), 1);
        for _ in 0..80 {
            app.step()?;
        }
        let state = app.world.get::<Engagement>(guard).unwrap();
        assert_eq!(state.target, 0);
        assert!(!state.returning);
        assert!(app.world.get::<LocalTransform>(guard).unwrap().0.origin().x < 0.05);
        assert_eq!(app.world.get::<Vitals>(guard).unwrap().mana, 100);
        assert_eq!(remaining(&app.world, guard, 1), Ok(0));
        assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 100);
        Ok(())
    }
    #[test]
    fn slot_keeps_its_target_and_windup_and_bad_choices_spend_nothing() -> Result<(), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let guard = fighter(&mut app, 2);
        let target = unit(&mut app, 2, 3., 0);
        app.world.remove::<Brain>(guard);
        app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
        assert!(combat::cast_slot(&mut app.world, guard, target, 4).is_err());
        let control = app.world.get_mut::<AbilityControl>(guard).unwrap();
        control.request(1, EntityRef::new(2)).unwrap();
        assert_eq!(control.request(0, EntityRef::new(2)), Err(Rejected::Busy));
        app.step()?;
        app.world
            .get_mut::<LocalTransform>(target)
            .unwrap()
            .set_position(1., 0., 0.);
        app.step()?;
        assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 100);
        app.step()?;
        assert_eq!(app.world.get::<Vitals>(target).unwrap().health, 92);
        assert_eq!(app.world.get::<Vitals>(guard).unwrap().mana, 95);
        assert_eq!(remaining(&app.world, guard, 0), Ok(0));
        assert_eq!(remaining(&app.world, guard, 1), Ok(9));
        Ok(())
    }
}
