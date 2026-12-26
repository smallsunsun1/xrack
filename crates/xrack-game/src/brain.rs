//! Authored reactive selector. Each row is a condition/action sequence.
//! State transitions are published in stable entity creation order.
use crate::graph::{CompiledGraphs, DecisionGraph, Domain, Plan};
use crate::{
    FixedTime, Plugin,
    abilities::{self, AbilityControl, CastRequest},
    combat::{self, CombatEvent, Rejected, Skill, Vitals},
    gameplay::{Behavior, Outcome},
    map::Placement,
    perception::{self, Perception},
    transform::GlobalTransform,
};
use std::collections::BTreeMap;
use xrack_ecs::{Component, Entity, EntityRef, Reflect, Schedule, System, World};

#[derive(Clone, Copy, Debug, Reflect, PartialEq, Eq, Default)]
pub enum Condition {
    #[default]
    #[inspect(label = "Always")]
    Always,
    #[inspect(label = "Target in range")]
    InRange,
    #[inspect(label = "Can cast")]
    Ready,
    #[inspect(label = "Health below")]
    LowHealth(#[inspect(label = "Percent", max = 100)] u32),
    #[inspect(label = "Time elapsed")]
    After(#[inspect(label = "Frames", step = 10)] u32),
    #[inspect(label = "Remembered flag")]
    Remembered(#[inspect(max = 31)] u32),
    #[inspect(label = "Has item")]
    HasItem(#[inspect(min = 1)] u32),
}
#[derive(Clone, Copy, Debug, Reflect, PartialEq, Eq, Default)]
pub enum Task {
    #[default]
    #[inspect(label = "Wait")]
    Wait,
    #[inspect(label = "Approach")]
    Seek,
    #[inspect(label = "Retreat")]
    Withdraw,
    #[inspect(label = "Cast")]
    Cast,
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Rule {
    #[inspect(label = "Condition")]
    pub condition: Condition,
    #[inspect(label = "Action")]
    pub task: Task,
    #[inspect(label = "Enable")]
    pub enabled: bool,
}
impl Rule {
    pub fn new(condition: Condition, task: Task) -> Self {
        Self {
            condition,
            task,
            enabled: true,
        }
    }
}
#[derive(Component, Clone, Debug, Reflect)]
pub struct Brain {
    #[inspect(label = "Rule")]
    pub rules: Vec<Rule>,
    #[inspect(label = "Speed", min = 1, max = 24)]
    pub speed: u32,
    #[inspect(label = "Enable")]
    pub enabled: bool,
}
impl Default for Brain {
    fn default() -> Self {
        Self {
            enabled: true,
            speed: 3,
            rules: vec![
                Rule::new(Condition::Ready, Task::Cast),
                Rule::new(Condition::InRange, Task::Wait),
                Rule::new(Condition::Always, Task::Seek),
            ],
        }
    }
}
/// Durable per-agent facts and a staggered decision cadence. The movement
/// motor still integrates every tick. A cast is never replayed while waiting.
#[derive(Component, Clone, Debug, Reflect)]
pub struct Blackboard {
    pub flags: u32,
    /// Zero follows the current WorldPartition grant. Standalone agents
    /// keep the default of one decision per tick.
    #[inspect(max = 600)]
    pub interval: u32,
}
impl Default for Blackboard {
    fn default() -> Self {
        Self {
            flags: 0,
            interval: 1,
        }
    }
}
impl Blackboard {
    pub fn set(&mut self, index: u32, value: bool) -> bool {
        let Some(mask) = 1u32.checked_shl(index) else {
            return false;
        };
        if value {
            self.flags |= mask;
        } else {
            self.flags &= !mask;
        }
        true
    }
    pub fn has(&self, index: u32) -> bool {
        1u32.checked_shl(index)
            .is_some_and(|mask| self.flags & mask != 0)
    }
    fn due(&self, tick: u64, placement: u32) -> bool {
        let period = u64::from(self.interval.clamp(1, 600));
        tick % period == u64::from(placement) % period
    }
}

#[derive(Component, Clone, Default, Debug, Reflect)]
pub struct Decision {
    pub active: Option<usize>,
    pub last: Task,
    pub ticks: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleChanged {
    pub entity: Entity,
    pub from: Option<usize>,
    pub to: Option<usize>,
}
#[derive(Component, Clone, Default, Reflect)]
pub struct CastOrder {
    pub target: EntityRef,
}
/// Optional anticipation and recovery for manual and AI cast orders.
/// The release step rechecks range, status and resource requirements.
#[derive(Component, Clone, Copy, Reflect, Debug)]
pub struct CastTiming {
    #[inspect(max = 3600)]
    pub windup: u32,
    #[inspect(max = 3600)]
    pub recovery: u32,
    pub interrupt_on_damage: bool,
}
impl Default for CastTiming {
    fn default() -> Self {
        Self {
            windup: 0,
            recovery: 12,
            interrupt_on_damage: true,
        }
    }
}

#[derive(Component, Clone, Copy, Default, Reflect, Debug)]
pub struct PendingCast {
    pub slot: u32,
    automatic: bool,
    target: EntityRef,
    remaining: u32,
    health: u32,
}
impl PendingCast {
    /// Stable cast state for replay diagnostics.
    pub fn progress(&self) -> [u32; 5] {
        [
            self.slot,
            self.target.id().unwrap_or_default(),
            self.remaining,
            self.health,
            self.automatic.into(),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastStarted(pub Entity);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastInterrupted(pub Entity);

pub fn cancel_cast(world: &mut World, actor: Entity) -> bool {
    let swing = crate::melee::interrupt(world, actor);
    if !swing && world.remove::<PendingCast>(actor).is_none() {
        return false;
    }
    if let Some(v) = world.get_mut::<Vitals>(actor) {
        v.casting = 0;
    }
    world.send(CastInterrupted(actor));
    true
}

#[derive(Clone, Copy)]
enum Leaf {
    Check(usize),
    Perform(usize),
}
#[derive(Component)]
struct Compiled {
    rules: Vec<Rule>,
    tree: Behavior<Leaf>,
}
impl Compiled {
    fn new(rules: &[Rule]) -> Self {
        let tree = Behavior::Selector(
            (0..rules.len())
                .map(|i| {
                    Behavior::Sequence(vec![
                        Behavior::Leaf(Leaf::Check(i)),
                        Behavior::Leaf(Leaf::Perform(i)),
                    ])
                })
                .collect(),
        );
        Self {
            rules: rules.to_vec(),
            tree,
        }
    }
}
fn choose(
    world: &World,
    id: Entity,
    target: Entity,
    slot: u32,
    skill: &Skill,
    time: FixedTime,
    graphs: &CompiledGraphs<DecisionGraph, Plan>,
) -> Option<(usize, Task)> {
    let brain = world.get::<Brain>(id)?;
    if !brain.enabled {
        return None;
    }
    let me = world.get::<Vitals>(id)?;
    if !me.alive() {
        return None;
    }
    let active = world.get::<Vitals>(target).is_some_and(Vitals::alive);
    // This decision observes a single immutable world snapshot. Never
    // carry readiness across ticks or a subsequent cast.
    let in_range = std::cell::LazyCell::new(|| {
        active
            && combat::distance(world, id, target).is_some_and(|r| r <= f64::from(skill.range))
            && crate::pursuit::clear_shot(world, id, target)
    });
    let ready = std::cell::LazyCell::new(|| combat::check_slot(world, id, target, slot).is_ok());
    let check = |c| match c {
        Condition::Always => true,
        Condition::Remembered(index) => world.get::<Blackboard>(id).is_some_and(|b| b.has(index)),
        Condition::HasItem(item) => world
            .get::<crate::inventory::Inventory>(id)
            .is_some_and(|i| i.count(item) > 0),
        Condition::InRange => *in_range,
        Condition::Ready => *ready,
        Condition::After(n) => time.tick >= u64::from(n),
        Condition::LowHealth(percent) => world
            .get::<combat::Attributes>(id)
            .is_some_and(|s| u64::from(me.health) * 100 < u64::from(s.health) * u64::from(percent)),
    };
    let available = |task| match task {
        Task::Cast => *ready,
        Task::Withdraw | Task::Seek => active && id != target && world.parent(id).is_none(),
        Task::Wait => true,
    };
    if world.has::<DecisionGraph>(id) {
        return graphs
            .get(id)?
            .choose(check, available)
            .map(|(node, t)| (node as usize, t));
    }
    let plan = world.get::<Compiled>(id)?;
    let mut action = None;
    plan.tree.tick(|leaf| {
        let ok = match *leaf {
            Leaf::Check(i) => plan.rules[i].enabled && check(plan.rules[i].condition),
            Leaf::Perform(i) => {
                let task = plan.rules[i].task;
                if available(task) {
                    action = Some((i, task));
                    true
                } else {
                    false
                }
            }
        };
        if ok {
            Outcome::Success
        } else {
            Outcome::Failure
        }
    });
    action
}
fn decide(world: &mut World, graphs: &CompiledGraphs<DecisionGraph, Plan>) {
    let Some(time) = world.resource::<FixedTime>().copied() else {
        return;
    };
    if world.query::<Brain>().next().is_none()
        && world.query::<CastOrder>().next().is_none()
        && !world.query::<AbilityControl>().any(|(_, c)| c.pending)
        && world.query::<PendingCast>().next().is_none()
        && world.query::<crate::melee::Swing>().next().is_none()
    {
        return;
    }
    let keys: BTreeMap<_, _> = world.query::<Placement>().map(|(e, p)| (p.id, e)).collect();
    let actors: Vec<_> = world
        .entities()
        .filter(|&id| {
            world.has::<Brain>(id)
                || world.has::<CastOrder>(id)
                || world.has::<PendingCast>(id)
                || world.has::<crate::melee::Swing>(id)
                || world.get::<AbilityControl>(id).is_some_and(|c| c.pending)
        })
        .collect();
    let mut candidates = perception::SearchPass::default();
    for (cursor, &id) in actors.iter().enumerate() {
        if !crate::play::LocalStep::active(world, id) {
            continue;
        }
        if world.has::<Brain>(id)
            && let Some(motor) = world.get_mut::<crate::physics::CharacterMotor>(id)
        {
            motor.velocity[0] = 0.;
            motor.velocity[2] = 0.;
        }
        let command = if world.get::<AbilityControl>(id).is_some_and(|c| c.pending) {
            world.get_mut::<AbilityControl>(id).map(std::mem::take)
        } else {
            None
        };
        let manual = world
            .remove::<CastOrder>(id)
            .map(|o| CastRequest {
                slot: 0,
                target: o.target,
            })
            .or_else(|| {
                command.map(|c| CastRequest {
                    slot: c.slot,
                    target: c.target,
                })
            });
        if world.has::<crate::physics::Rider>(id) || crate::melee::staggered(world, id) {
            cancel_cast(world, id);
            if manual.is_some() {
                world.send(CombatEvent::Rejected {
                    source: id,
                    reason: Rejected::Busy,
                });
            }
            continue;
        }
        let manual = if let Some(swing) = world.get::<crate::melee::Swing>(id) {
            let target = keys.get(&swing.target).copied();
            match crate::melee::advance(world, id, target, time, manual) {
                crate::melee::Progress::Continue => continue,
                crate::melee::Progress::Follow(slot, key) => {
                    Some(CastRequest { slot, target: key })
                }
                crate::melee::Progress::Finish => manual,
            }
        } else {
            manual
        };
        if let Some(mut cast) = world.get::<PendingCast>(id).copied() {
            let Ok(timing) = abilities::timing(world, id, cast.slot) else {
                cancel_cast(world, id);
                continue;
            };
            if manual.is_some() {
                world.send(CombatEvent::Rejected {
                    source: id,
                    reason: Rejected::Busy,
                });
            }
            let actor = world.get::<Vitals>(id);
            let target = match cast.target.id() {
                Some(key) => keys.get(&key).copied(),
                None => Some(id),
            };
            if cast.automatic && !target.is_some_and(|other| perception::retains(world, id, other))
                || actor.is_none_or(|v| {
                    !v.alive() || (timing.interrupt_on_damage && v.health < cast.health)
                })
                || target
                    .and_then(|e| world.get::<Vitals>(e))
                    .is_none_or(|v| !v.alive())
            {
                cancel_cast(world, id);
                continue;
            }
            if cast.remaining > 1 {
                cast.remaining -= 1;
                let _ = world.insert(id, cast);
                continue;
            }
            world.remove::<PendingCast>(id);
            if let Some(v) = world.get_mut::<Vitals>(id) {
                v.casting = 0;
            }
            let result = target
                .ok_or(Rejected::InvalidTarget)
                .and_then(|target| combat::cast_slot(world, id, target, cast.slot));
            if let Some(v) = world.get_mut::<Vitals>(id) {
                v.casting = if result.is_ok() { timing.recovery } else { 0 };
            }
            if let Err(reason) = result {
                world.send(CastInterrupted(id));
                world.send(CombatEvent::Rejected { source: id, reason });
            }
            continue;
        }
        // A world can suspend autonomous decisions without disabling manual
        // input or abandoning a cast which is already in progress.
        if manual.is_none() && !crate::worlds::ai_enabled(world) {
            continue;
        }
        let automatic = manual.is_none() && world.has::<Perception>(id);
        let key = if let Some(request) = manual {
            request.target
        } else if automatic {
            let Some(key) = perception::acquire(
                world,
                id,
                &keys,
                &mut candidates,
                &actors[cursor..],
                time.delta.as_secs_f64(),
            ) else {
                if let Some(old) = world.remove::<Decision>(id).and_then(|d| d.active) {
                    world.send(RuleChanged {
                        entity: id,
                        from: Some(old),
                        to: None,
                    });
                }
                continue;
            };
            key
        } else {
            let Ok(primary) = combat::equipped_skill(world, id) else {
                continue;
            };
            primary.target
        };
        let target = match key.id() {
            None => id,
            Some(k) => match keys.get(&k) {
                Some(&id) => id,
                None => {
                    world.send(CombatEvent::Rejected {
                        source: id,
                        reason: Rejected::InvalidTarget,
                    });
                    continue;
                }
            },
        };
        let request = manual.unwrap_or_else(|| CastRequest {
            slot: abilities::choose(world, id, target),
            target: key,
        });
        let slot = request.slot;
        let Ok((skill, timing)) = request.resolve(world, id) else {
            if manual.is_some() {
                world.send(CombatEvent::Rejected {
                    source: id,
                    reason: Rejected::InvalidSkillSource,
                });
            }
            continue;
        };
        let mut action = manual.map(|_| Task::Cast);
        if action.is_none()
            && let Some(brain) = world.get::<Brain>(id)
        {
            let speed = brain.speed;
            if !world.has::<DecisionGraph>(id)
                && world
                    .get::<Compiled>(id)
                    .is_none_or(|c| c.rules != brain.rules)
            {
                let plan = Compiled::new(&brain.rules);
                let _ = world.insert(id, plan);
            }
            let mut decision = world.get::<Decision>(id).cloned().unwrap_or_default();
            let deferred = world.get::<Brain>(id).is_some_and(|b| b.enabled)
                && world.get::<Vitals>(id).is_some_and(Vitals::alive)
                && world.get::<Vitals>(target).is_some_and(Vitals::alive)
                && world.get::<Blackboard>(id).is_some_and(|b| {
                    if b.interval == 0 && world.has::<crate::partition::PersistentId>(id) {
                        world
                            .get::<crate::partition::SimStep>(id)
                            .is_none_or(|grant| grant.tick != time.tick)
                    } else {
                        decision.ticks != 0
                            && !b.due(time.tick, world.get::<Placement>(id).map_or(0, |p| p.id))
                    }
                });
            let selected = if deferred {
                decision.active.map(|i| (i, decision.last))
            } else {
                choose(world, id, target, slot, &skill, time, graphs)
            };
            let active = selected.map(|(i, _)| i);
            decision.last = selected.map_or(Task::Wait, |(_, task)| task);
            if decision.active != active {
                world.send(RuleChanged {
                    entity: id,
                    from: decision.active,
                    to: active,
                });
                decision.active = active;
                decision.ticks = 0;
            }
            decision.ticks = decision.ticks.saturating_add(1);
            let _ = world.insert(id, decision);
            action = selected
                .map(|(_, a)| a)
                .filter(|task| !deferred || *task != Task::Cast);
            if matches!(action, Some(Task::Seek | Task::Withdraw))
                && let Some(to) = world
                    .get::<GlobalTransform>(target)
                    .map(|g| g.current.origin())
                && id != target
            {
                perception::move_towards(
                    world,
                    id,
                    [to.x, to.z],
                    speed,
                    time.delta.as_secs_f64(),
                    action == Some(Task::Withdraw),
                    0.5,
                );
            }
        }
        if action == Some(Task::Cast)
            && let Err(reason) = begin_cast(world, id, target, request, timing, automatic, time)
        {
            world.send(CombatEvent::Rejected { source: id, reason });
        }
    }
}

// Shared release boundary for the player, script ports, AI and queued combos.
fn begin_cast(
    world: &mut World,
    id: Entity,
    target: Entity,
    request: CastRequest,
    timing: CastTiming,
    automatic: bool,
    time: FixedTime,
) -> Result<(), Rejected> {
    let slot = request.slot;
    if world
        .get::<crate::melee::AttackSet>(id)
        .and_then(|set| set.get(slot))
        .is_some()
    {
        return crate::melee::begin(world, id, target, slot, automatic, time);
    }
    if timing.windup == 0 {
        combat::cast_slot(world, id, target, slot)?;
        if let Some(v) = world.get_mut::<Vitals>(id) {
            v.casting = timing.recovery;
        }
        return Ok(());
    }
    combat::check_slot(world, id, target, slot)?;
    let v = world.get_mut::<Vitals>(id).ok_or(Rejected::MissingActor)?;
    v.casting = timing.windup;
    let health = v.health;
    world
        .insert(
            id,
            PendingCast {
                slot,
                automatic,
                target: request.target,
                remaining: timing.windup,
                health,
            },
        )
        .map_err(|_| Rejected::MissingActor)?;
    world.send(CastStarted(id));
    Ok(())
}
pub struct BrainPlugin;
impl Plugin for BrainPlugin {
    fn build(self, _: &mut World, s: &mut Schedule) {
        let mut graphs = CompiledGraphs::new(|source: &DecisionGraph| {
            source.graph.compile(Domain::Behavior).ok()
        });
        s.system(
            "logic.decide",
            &[],
            System::write(move |world, _| {
                graphs.refresh(world);
                decide(world, &graphs);
                crate::pursuit::integrate(world);
            }),
        );
        s.system(
            "logic.weapon-contacts",
            &[],
            System::write(|world, _| crate::melee::resolve(world))
                .in_stage(xrack_ecs::Stage::PostUpdate),
        );
    }
}
