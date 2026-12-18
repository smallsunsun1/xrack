//! Authored reactive selector. Each row is a condition/action sequence.
//! State transitions are published in stable entity creation order.
use crate::graph::{DecisionGraph, Domain, Plan};
use crate::{
    FixedTime, Plugin,
    combat::{self, CombatEvent, Rejected, Skill, Vitals},
    gameplay::{Behavior, Outcome},
    map::Placement,
    transform::{GlobalTransform, LocalTransform},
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
#[derive(Component, Clone, Default, Debug, Reflect)]
pub struct Decision {
    pub active: Option<usize>,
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
#[derive(Clone, Copy)]
enum Leaf {
    Check(usize),
    Perform(usize),
}
#[derive(Component)]
struct CachedGraph {
    source: DecisionGraph,
    plan: Option<Plan>,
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
    skill: &Skill,
    time: FixedTime,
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
    let in_range =
        active && combat::distance(world, id, target).is_some_and(|r| r <= f64::from(skill.range));
    let check = |c| match c {
        Condition::Always => true,
        Condition::InRange => in_range,
        Condition::Ready => combat::check(world, id, target, skill).is_ok(),
        Condition::After(n) => time.tick >= u64::from(n),
        Condition::LowHealth(percent) => world
            .get::<combat::Attributes>(id)
            .is_some_and(|s| u64::from(me.health) * 100 < u64::from(s.health) * u64::from(percent)),
    };
    let available = |task| match task {
        Task::Cast => combat::check(world, id, target, skill).is_ok(),
        Task::Withdraw | Task::Seek => active && id != target && world.parent(id).is_none(),
        Task::Wait => true,
    };
    if world.has::<DecisionGraph>(id) {
        return world
            .get::<CachedGraph>(id)?
            .plan
            .as_ref()?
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
fn decide(world: &mut World, _: &mut xrack_ecs::Commands) {
    let Some(time) = world.resource::<FixedTime>().copied() else {
        return;
    };
    if world.query::<Brain>().next().is_none() && world.query::<CastOrder>().next().is_none() {
        return;
    }
    let keys: BTreeMap<_, _> = world.query::<Placement>().map(|(e, p)| (p.id, e)).collect();
    let actors: Vec<_> = world
        .entities()
        .filter(|&id| world.has::<Brain>(id) || world.has::<CastOrder>(id))
        .collect();
    for id in actors {
        let manual = world.remove::<CastOrder>(id);
        let Some(skill) = world.get::<Skill>(id).copied() else {
            if manual.is_some() {
                world.send(CombatEvent::Rejected {
                    source: id,
                    reason: Rejected::MissingActor,
                });
            }
            continue;
        };
        let key = manual.as_ref().map_or(skill.target, |order| order.target);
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
        let mut action = manual.map(|_| Task::Cast);
        if action.is_none()
            && let Some(brain) = world.get::<Brain>(id)
        {
            let speed = brain.speed;
            if let Some(source) = world.get::<DecisionGraph>(id) {
                if world
                    .get::<CachedGraph>(id)
                    .is_none_or(|cached| cached.source != *source)
                {
                    let plan = source.graph.compile(Domain::Behavior).ok();
                    let cached = CachedGraph {
                        source: source.clone(),
                        plan,
                    };
                    let _ = world.insert(id, cached);
                }
            } else if world
                .get::<Compiled>(id)
                .is_none_or(|c| c.rules != brain.rules)
            {
                let plan = Compiled::new(&brain.rules);
                let _ = world.insert(id, plan);
            }
            let selected = choose(world, id, target, &skill, time);
            let active = selected.map(|(i, _)| i);
            let mut decision = world.get::<Decision>(id).cloned().unwrap_or_default();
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
            action = selected.map(|(_, a)| a);
            if matches!(action, Some(Task::Seek | Task::Withdraw))
                && let Some(to) = world
                    .get::<GlobalTransform>(target)
                    .map(|g| g.current.origin())
                && let Some(at) = world.get_mut::<LocalTransform>(id)
            {
                let p = at.0.origin();
                let dx = to.x - p.x;
                let dz = to.z - p.z;
                let distance = dx.hypot(dz);
                if distance > 1e-8 {
                    let step = f64::from(speed) * time.delta.as_secs_f64();
                    let amount = if action == Some(Task::Withdraw) {
                        -step
                    } else {
                        step.min((distance - 0.5).max(0.))
                    };
                    let mut matrix = at.0.coefficients();
                    matrix[9] += amount * dx / distance;
                    matrix[11] += amount * dz / distance;
                    at.0 = xrack_runtime::scene3d::Transform3D::from_coefficients(matrix);
                }
            }
        }
        if action == Some(Task::Cast)
            && let Err(reason) = combat::cast(world, id, target, &skill)
        {
            world.send(CombatEvent::Rejected { source: id, reason });
        }
    }
}
pub struct BrainPlugin;
impl Plugin for BrainPlugin {
    fn build(self, _: &mut World, s: &mut Schedule) {
        s.system("logic.decide", &[], System::write(decide));
    }
}
