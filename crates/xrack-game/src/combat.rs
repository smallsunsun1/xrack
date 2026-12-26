//! Fixed-step combat for games and editor previews. Configuration is
//! separate from mutable vitals, which can be registered for checkpoints.
use crate::{
    FixedTime, Plugin,
    gameplay::{Ability, CastError, Effect, Stacking},
    transform::GlobalTransform,
};
use xrack_ecs::{Component, Entity, EntityRef, Reflect, Schedule, Stage, System, World};

#[derive(Component, Clone, Copy, Reflect, Debug)]
pub struct Attributes {
    #[inspect(label = "Max health", min = 1, max = 100000, step = 10)]
    pub health: u32,
    #[inspect(label = "Max mana", max = 100000, step = 10)]
    pub mana: u32,
    #[inspect(label = "Power", max = 10000)]
    pub power: u32,
    #[inspect(label = "Armor", max = 10000)]
    pub armor: u32,
    #[inspect(label = "Mana per second", max = 1000)]
    pub regen: u32,
}
impl Default for Attributes {
    fn default() -> Self {
        Self {
            health: 100,
            mana: 100,
            power: 5,
            armor: 2,
            regen: 4,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Reflect)]
pub enum SkillKind {
    #[default]
    #[inspect(label = "Damage")]
    Damage,
    #[inspect(label = "Heal")]
    Heal,
    #[inspect(label = "Shield")]
    Shield,
    #[inspect(label = "Buff")]
    Empower,
}
#[derive(Component, Clone, Copy, Debug, Reflect)]
pub struct Skill {
    #[inspect(label = "Effect")]
    pub kind: SkillKind,
    #[inspect(label = "Target")]
    pub target: EntityRef,
    #[inspect(label = "Intensity", min = 1, max = 10000)]
    pub strength: u32,
    #[inspect(label = "Cost", max = 10000)]
    pub cost: u32,
    #[inspect(label = "Cooldown frames", max = 60000, step = 5)]
    pub cooldown: u32,
    #[inspect(label = "Distance", max = 10000)]
    pub range: u32,
    #[inspect(label = "Duration in frames", min = 1, max = 60000, step = 10)]
    pub duration: u32,
}
impl Default for Skill {
    fn default() -> Self {
        Self {
            kind: SkillKind::Damage,
            target: EntityRef::default(),
            strength: 12,
            cost: 8,
            cooldown: 45,
            range: 20,
            duration: 150,
        }
    }
}

#[derive(Clone, Copy, Debug, Reflect, Default, PartialEq, Eq)]
pub struct TimedStat {
    pub amount: u32,
    pub remaining: u32,
}
impl TimedStat {
    fn add(&mut self, amount: u32, duration: u32, policy: Stacking) {
        let existing = Effect {
            strength: self.amount,
            remaining: self.remaining,
        };
        if let Some(v) = (Effect {
            strength: amount,
            remaining: duration,
        })
        .merge(Some(existing), policy)
        {
            self.amount = v.strength;
            self.remaining = v.remaining;
        }
    }
    fn tick(&mut self) {
        self.remaining = self.remaining.saturating_sub(1);
        if self.remaining == 0 {
            self.amount = 0;
        }
    }
}
#[derive(Component, Default, Clone, Debug, PartialEq, Eq, Reflect)]
pub struct Vitals {
    pub health: u32,
    pub mana: u32,
    pub cooldown: u32,
    pub shield: TimedStat,
    pub power: TimedStat,
    pub casting: u32,
    pub hurt: u32,
    regen_ns: u64,
}
impl Vitals {
    pub fn full(stats: Attributes) -> Self {
        Self {
            health: stats.health,
            mana: stats.mana,
            ..Default::default()
        }
    }
    pub fn alive(&self) -> bool {
        self.health != 0
    }
    fn advance(&mut self, stats: Attributes, delta: std::time::Duration) {
        self.cooldown = xrack_runtime::native::gameplay::remaining(self.cooldown.into(), 1) as u32;
        self.casting = xrack_runtime::native::gameplay::remaining(self.casting.into(), 1) as u32;
        self.hurt = xrack_runtime::native::gameplay::remaining(self.hurt.into(), 1) as u32;
        self.shield.tick();
        self.power.tick();
        self.health = self.health.min(stats.health);
        let energy = u128::from(self.regen_ns) + u128::from(stats.regen) * delta.as_nanos();
        self.regen_ns = (energy % 1_000_000_000) as u64;
        if self.alive() {
            self.mana =
                (u128::from(self.mana) + energy / 1_000_000_000).min(stats.mana.into()) as u32;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    MissingActor,
    InvalidSkillSource,
    Busy,
    InvalidTarget,
    OutOfRange,
    Defeated,
    Gate(CastError),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillActivation {
    pub source: Entity,
    pub target: Entity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatEvent {
    Launched {
        source: Entity,
        target: Entity,
        slot: u32,
    },
    Cast {
        source: Entity,
        target: Entity,
        kind: SkillKind,
        amount: u32,
        absorbed: u32,
    },
    Defeated {
        source: Entity,
        target: Entity,
    },
    Rejected {
        source: Entity,
        reason: Rejected,
    },
}
/// Stable fallback for an untargeted attack. Explicit teams use the same
/// team-zero convention as perception. Unteamed duels allow either actor.
pub fn nearest_opponent(world: &World, source: Entity, range: u32) -> Option<u32> {
    use crate::{map::Placement, perception::Faction};
    let team = world.get::<Faction>(source).map(|f| f.team);
    world
        .query::<Vitals>()
        .filter_map(|(other, stats)| {
            if source == other || !stats.alive() || !world.has::<Attributes>(other) {
                return None;
            }
            let target = world.get::<Faction>(other).map(|f| f.team);
            if (team.is_some() || target.is_some()) && team.unwrap_or(0) == target.unwrap_or(0) {
                return None;
            }
            let id = world.get::<Placement>(other)?.id;
            let dist = distance(world, source, other)?;
            (dist <= f64::from(range) && crate::pursuit::clear_shot(world, source, other))
                .then_some((dist, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

pub fn distance(world: &World, a: Entity, b: Entity) -> Option<f64> {
    let a = world.get::<GlobalTransform>(a)?.current.origin();
    let b = world.get::<GlobalTransform>(b)?.current.origin();
    let d = (a.x - b.x).hypot(a.z - b.z);
    d.is_finite().then_some(d)
}
/// Named values use integer percent scaling and saturate at the domain boundary.
#[derive(Clone, Debug, Default, Reflect)]
pub struct Stat {
    #[inspect(label = "Property name")]
    pub name: String,
    #[inspect(label = "Base value")]
    pub base: i32,
    #[inspect(label = "Bonus")]
    pub bonus: i32,
    #[inspect(label="Boost %",min=-100,max=10000)]
    pub percent: i32,
}
impl Stat {
    pub fn value(&self) -> u32 {
        let sum = i64::from(self.base) + i64::from(self.bonus);
        (sum.saturating_mul(100 + i64::from(self.percent)) / 100).clamp(0, i64::from(u32::MAX))
            as u32
    }
}
#[derive(Component, Clone, Debug, Default, Reflect)]
pub struct StatSheet {
    #[inspect(label = "Property")]
    pub values: Vec<Stat>,
}
impl StatSheet {
    pub fn get(&self, key: &str) -> Option<u32> {
        let mut items = self.values.iter().filter(|v| v.name == key);
        let value = items.next()?.value();
        items.next().is_none().then_some(value)
    }
}
#[derive(Clone, Copy, Debug, Default, Reflect, PartialEq, Eq)]
pub enum Recipient {
    #[default]
    #[inspect(label = "Target")]
    Target,
    #[inspect(label = "Self")]
    Caster,
}
#[derive(Clone, Debug, Reflect)]
pub struct SkillEffect {
    #[inspect(label = "Effect")]
    pub kind: SkillKind,
    #[inspect(label = "Applies to")]
    pub recipient: Recipient,
    #[inspect(label = "Base strength", max = 100000)]
    pub strength: u32,
    #[inspect(label = "Duration in frames", min = 1, max = 60000)]
    pub duration: u32,
    #[inspect(label = "Bonus attribute")]
    pub stat: String,
    #[inspect(label = "Factor %", max = 10000, step = 5)]
    pub percent: u32,
}
impl Default for SkillEffect {
    fn default() -> Self {
        Self {
            kind: SkillKind::Shield,
            recipient: Recipient::Caster,
            strength: 5,
            duration: 100,
            stat: String::new(),
            percent: 100,
        }
    }
}
#[derive(Component, Clone, Debug, Default, Reflect)]
pub struct EffectChain {
    #[inspect(label = "Append effect")]
    pub effects: Vec<SkillEffect>,
}
impl SkillEffect {
    fn resolve(
        &self,
        world: &World,
        source: Entity,
        target: Entity,
    ) -> Result<(Entity, Skill), Rejected> {
        let target = if self.recipient == Recipient::Caster {
            source
        } else {
            target
        };
        let extra = if self.stat.is_empty() {
            0
        } else {
            let value = world
                .get::<StatSheet>(source)
                .and_then(|s| s.get(&self.stat))
                .ok_or(Rejected::InvalidTarget)?;
            let value = modified(world, source, Attribute::Stat, &self.stat, value);
            ((u64::from(value) * u64::from(self.percent) / 100).min(u64::from(u32::MAX))) as u32
        };
        let strength = self.strength.saturating_add(extra);
        if strength == 0 || self.duration == 0 || self.kind == SkillKind::Damage && source == target
        {
            return Err(Rejected::InvalidTarget);
        }
        Ok((
            target,
            Skill {
                kind: self.kind,
                strength,
                duration: self.duration,
                ..Default::default()
            },
        ))
    }
}
/// Reuse the Skill and optional EffectChain of a scene placement. The
/// caster always owns targeting, mana, cooldown, vitals and event identity.
/// Each enabled override reads the corresponding field on its local Skill.
#[derive(Component, Debug, Default, Clone, Copy, Reflect)]
pub struct SkillLink {
    pub source: EntityRef,
    pub local_strength: bool,
    pub local_cost: bool,
    pub local_cooldown: bool,
    pub local_range: bool,
    pub local_duration: bool,
}

#[derive(Component, Clone, Copy)]
struct BoundSource(Entity);

/// Bind all references in one pass. Only stable placement IDs are serialized.
/// A missing or chained source invalidates the whole binding operation.
pub fn bind_skills(world: &mut World) -> Result<(), Rejected> {
    use crate::map::Placement;
    if world.query::<SkillLink>().next().is_none() {
        return Ok(());
    }
    let mut placements = std::collections::BTreeMap::new();
    for (e, placement) in world.query::<Placement>() {
        if placements.insert(placement.id, e).is_some() {
            return Err(Rejected::InvalidSkillSource);
        }
    }
    let mut changed = Vec::new();
    for (actor, link) in world.query::<SkillLink>() {
        let source = link
            .source
            .id()
            .and_then(|k| placements.get(&k).copied())
            .filter(|&e| {
                world.has::<Skill>(actor) && world.has::<Skill>(e) && !world.has::<SkillLink>(e)
            })
            .ok_or(Rejected::InvalidSkillSource)?;
        if world
            .get::<BoundSource>(actor)
            .is_none_or(|old| old.0 != source)
        {
            changed.push((actor, source));
        }
    }
    for (actor, source) in changed {
        world
            .insert(actor, BoundSource(source))
            .map_err(|_| Rejected::InvalidSkillSource)?;
    }
    Ok(())
}

fn resolve_skill(
    world: &World,
    actor: Entity,
    local: Skill,
) -> Result<(Skill, Option<&EffectChain>), Rejected> {
    let chain = world.get::<EffectChain>(actor);
    let Some(link) = world.get::<SkillLink>(actor) else {
        return Ok((local, chain));
    };
    let source = world
        .get::<BoundSource>(actor)
        .map(|b| b.0)
        .filter(|&e| {
            !world.has::<SkillLink>(e)
                && world
                    .get::<crate::map::Placement>(e)
                    .is_some_and(|p| Some(p.id) == link.source.id())
        })
        .ok_or(Rejected::InvalidSkillSource)?;
    let base = world
        .get::<Skill>(source)
        .ok_or(Rejected::InvalidSkillSource)?;
    let skill = Skill {
        target: local.target,
        kind: base.kind,
        strength: if link.local_strength {
            local.strength
        } else {
            base.strength
        },
        cost: if link.local_cost {
            local.cost
        } else {
            base.cost
        },
        cooldown: if link.local_cooldown {
            local.cooldown
        } else {
            base.cooldown
        },
        range: if link.local_range {
            local.range
        } else {
            base.range
        },
        duration: if link.local_duration {
            local.duration
        } else {
            base.duration
        },
    };
    Ok((skill, chain.or_else(|| world.get::<EffectChain>(source))))
}

pub fn equipped_skill(world: &World, actor: Entity) -> Result<Skill, Rejected> {
    let local = world
        .get::<Skill>(actor)
        .copied()
        .ok_or(Rejected::MissingActor)?;
    resolve_skill(world, actor, local).map(|(skill, _)| skill)
}

#[derive(Reflect, Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Attribute {
    #[default]
    Power,
    Armor,
    Cost,
    Cooldown,
    Strength,
    Stat,
}

#[derive(Reflect, Clone, Default, Debug)]
pub struct Modifier {
    pub attribute: Attribute,
    /// Required for a named stat, otherwise left empty.
    pub stat: String,
    /// An optional tag grants one contribution per active stack.
    pub tag: Option<crate::rules::Tag>,
    /// Zero is unconditional. Other IDs require the item to be equipped.
    pub equipped: u32,
    pub flat: i32,
    #[inspect(min=-100,max=10000)]
    pub percent: i32,
}
#[derive(Component, Reflect, Clone, Default, Debug)]
pub struct Modifiers {
    pub entries: Vec<Modifier>,
}
impl Modifiers {
    pub fn valid(&self) -> bool {
        self.entries.len() <= 64
            && self.entries.iter().all(|e| {
                (e.attribute == Attribute::Stat) == !e.stat.trim().is_empty()
                    && (-100..=10000).contains(&e.percent)
            })
    }
}

/// Combine all additive bonuses first, then apply one signed percentage.
/// Reading an effective value never mutates the saved base attributes.
pub fn modified(world: &World, actor: Entity, attribute: Attribute, key: &str, base: u32) -> u32 {
    let Some(mods) = world.get::<Modifiers>(actor) else {
        return base;
    };
    let now = world.resource::<FixedTime>().map_or(0, |t| t.tick);
    let mut total = i128::from(base);
    let mut scale = 100i128;
    for m in &mods.entries {
        if m.attribute != attribute || (attribute == Attribute::Stat && m.stat != key) {
            continue;
        }
        if m.equipped != 0
            && !world
                .get::<crate::inventory::Inventory>(actor)
                .is_some_and(|bag| {
                    bag.stacks
                        .iter()
                        .any(|s| s.item.id == m.equipped && s.equipped)
                })
        {
            continue;
        }
        let n = m.tag.as_ref().map_or(1, |tag| {
            world
                .get::<crate::rules::Tags>(actor)
                .map_or(0, |tags| tags.count(tag, now))
        }) as i128;
        total += i128::from(m.flat) * n;
        scale += i128::from(m.percent) * n;
    }
    (total.max(0).saturating_mul(scale.max(0)) / 100).min(i128::from(u32::MAX)) as u32
}

struct CastPlan {
    delivery: crate::delivery::Delivery,
    skill: Skill,
    extra: Vec<(Entity, Skill)>,
    tags: Option<crate::rules::Tags>,
}
fn current_tick(world: &World) -> u64 {
    world.resource::<FixedTime>().map_or(0, |t| t.tick)
}

/// Validate both actors before consuming any mana or changing the cooldown.
pub fn check(world: &World, source: Entity, target: Entity, skill: &Skill) -> Result<(), Rejected> {
    plan_cast(world, source, target, skill, None, current_tick(world), 0).map(drop)
}
pub fn check_slot(
    world: &World,
    source: Entity,
    target: Entity,
    slot: u32,
) -> Result<(), Rejected> {
    let skill = crate::abilities::skill(world, source, slot)?;
    plan_cast(
        world,
        source,
        target,
        &skill,
        None,
        current_tick(world),
        slot,
    )
    .map(drop)
}
fn plan_cast(
    world: &World,
    source: Entity,
    target: Entity,
    skill: &Skill,
    policy: Option<&crate::rules::AbilityPolicy>,
    now: u64,
    slot: u32,
) -> Result<CastPlan, Rejected> {
    if crate::melee::staggered(world, source)
        || world.has::<crate::brain::PendingCast>(source)
        || world.has::<crate::physics::Rider>(source)
    {
        return Err(Rejected::Busy);
    }
    let (mut skill, chain) = if slot == 0 {
        resolve_skill(world, source, *skill)?
    } else {
        let entry = crate::abilities::additional(world, source, slot)?;
        (entry.skill, Some(&entry.chain))
    };
    skill.cost = modified(world, source, Attribute::Cost, "", skill.cost);
    skill.cooldown = modified(world, source, Attribute::Cooldown, "", skill.cooldown);
    skill.strength = modified(world, source, Attribute::Strength, "", skill.strength);
    let actor = world.get::<Vitals>(source).ok_or(Rejected::MissingActor)?;
    if actor.casting > 0
        && (world.has::<crate::brain::CastTiming>(source)
            || world.has::<crate::abilities::SkillSet>(source)
            || world.has::<crate::melee::Swing>(source))
    {
        return Err(Rejected::Busy);
    }
    let other = world.get::<Vitals>(target).ok_or(Rejected::InvalidTarget)?;
    if !actor.alive() || !other.alive() {
        return Err(Rejected::Defeated);
    }
    if !world.has::<Attributes>(source)
        || !world.has::<Attributes>(target)
        || skill.strength == 0
        || skill.duration == 0
        || (source == target && skill.kind == SkillKind::Damage)
    {
        return Err(Rejected::InvalidTarget);
    }
    if source != target
        && (distance(world, source, target).is_none_or(|d| d > f64::from(skill.range))
            || !crate::pursuit::clear_shot(world, source, target))
    {
        return Err(Rejected::OutOfRange);
    }
    let policy = policy
        .or_else(|| world.get::<crate::rules::AbilityPolicy>(source))
        .or_else(|| {
            world.get::<SkillLink>(source)?;
            world.get::<crate::rules::AbilityPolicy>(world.get::<BoundSource>(source)?.0)
        });
    let tags = policy
        .map(|p| p.prepare(world, source, target, now))
        .transpose()?
        .flatten();
    let extra = chain
        .into_iter()
        .flat_map(|c| &c.effects)
        .map(|effect| effect.resolve(world, source, target))
        .collect::<Result<Vec<_>, _>>()?;
    Ability {
        cost: skill.cost,
        cooldown: skill.cooldown,
    }
    .check(
        actor.mana,
        crate::abilities::remaining(world, source, slot)?,
        true,
    )
    .map_err(Rejected::Gate)?;
    let delivery = crate::delivery::preflight(world, source, target, slot, skill.kind)?;
    Ok(CastPlan {
        skill,
        extra,
        tags,
        delivery,
    })
}
pub fn cast(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
) -> Result<CombatEvent, Rejected> {
    cast_at(world, source, target, skill, None, current_tick(world))
}
pub(crate) fn cast_at(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
    policy: Option<&crate::rules::AbilityPolicy>,
    now: u64,
) -> Result<CombatEvent, Rejected> {
    let plan = plan_cast(world, source, target, skill, policy, now, 0)?;
    commit(world, source, target, 0, plan)
}

/// Immediate release. Use an AbilityControl request to observe cast windup.
pub fn cast_slot(
    world: &mut World,
    source: Entity,
    target: Entity,
    slot: u32,
) -> Result<CombatEvent, Rejected> {
    let skill = crate::abilities::skill(world, source, slot)?;
    let plan = plan_cast(
        world,
        source,
        target,
        &skill,
        None,
        current_tick(world),
        slot,
    )?;
    commit(world, source, target, slot, plan)
}

fn commit(
    world: &mut World,
    source: Entity,
    target: Entity,
    slot: u32,
    plan: CastPlan,
) -> Result<CombatEvent, Rejected> {
    let CastPlan {
        skill,
        extra,
        tags,
        delivery,
    } = plan;
    let mut timer = crate::abilities::remaining(world, source, slot)?;
    let recovery = crate::abilities::timing(world, source, slot)?.recovery;
    let actor = world
        .get_mut::<Vitals>(source)
        .ok_or(Rejected::MissingActor)?;
    Ability {
        cost: skill.cost,
        cooldown: skill.cooldown,
    }
    .commit(&mut actor.mana, &mut timer, true)
    .map_err(Rejected::Gate)?;
    actor.casting = recovery;
    if slot == 0 {
        actor.cooldown = timer;
    } else {
        crate::abilities::commit(world, source, slot, timer);
    }
    crate::delivery::cue(world, source, delivery, true);
    let first = if delivery.projectile_speed > 0 {
        crate::delivery::launch(world, source, target, slot, skill, delivery, &extra)
    } else {
        crate::delivery::impact(world, source, target, slot, &skill, delivery)?
    };
    world.send(SkillActivation { source, target });
    world.send(crate::abilities::SlotActivated {
        actor: source,
        target,
        slot,
    });
    for (to, effect) in extra {
        if (delivery.projectile_speed == 0 || to == source)
            && world.get::<Vitals>(to).is_some_and(Vitals::alive)
        {
            apply_effect(world, source, to, &effect)?;
        }
    }
    if let Some(tags) = tags {
        let _ = world.insert(target, tags);
    }
    Ok(first)
}
pub(crate) fn apply_effect(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
) -> Result<CombatEvent, Rejected> {
    apply_hit(world, source, target, skill, None)
}
/// Periodic damage has a fixed power budget, but still goes through the
/// victim's current armor, shield, interruption, defeat and loot handling.
pub(crate) fn apply_hit(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
    fixed: Option<u32>,
) -> Result<CombatEvent, Rejected> {
    let defense = *world
        .get::<Attributes>(target)
        .ok_or(Rejected::InvalidTarget)?;
    let power = world
        .get::<Attributes>(source)
        .ok_or(Rejected::MissingActor)?
        .power;
    let equipped = |id| {
        world
            .get::<crate::inventory::Inventory>(id)
            .map_or((0, 0), |bag| bag.bonuses())
    };
    let armor = defense.armor.saturating_add(equipped(target).1);
    let attack = power.saturating_add(equipped(source).0).saturating_add(
        world
            .get::<Vitals>(source)
            .ok_or(Rejected::MissingActor)?
            .power
            .amount,
    );
    let attack = modified(world, source, Attribute::Power, "", attack);
    let armor = modified(world, target, Attribute::Armor, "", armor);
    let other = world
        .get_mut::<Vitals>(target)
        .ok_or(Rejected::InvalidTarget)?;
    let mut absorbed = 0;
    let amount = match skill.kind {
        SkillKind::Damage => {
            let raw = fixed
                .unwrap_or_else(|| skill.strength.saturating_add(attack))
                .saturating_sub(armor);
            let report = xrack_runtime::native::game::damage(
                xrack_runtime::native::game::spawn_health(
                    other.health.into(),
                    other.shield.amount.into(),
                ),
                raw.into(),
                xrack_runtime::world::DamageMode::ShieldFirst,
                String::new(),
                0.,
            );
            absorbed = report.shield_lost as u32;
            other.shield.amount = report.remaining.shield as u32;
            other.health = report.remaining.health as u32;
            let n = report.health_lost as u32;
            if n > 0 {
                other.hurt = 8;
            }
            n
        }
        SkillKind::Heal => {
            let mut state = xrack_runtime::native::game::spawn_health(defense.health.into(), 0);
            state.health = other.health.into();
            let result =
                xrack_runtime::native::game::restore_health(state, skill.strength.into(), 0);
            let gained = (result.health as u32).saturating_sub(other.health);
            other.health += gained;
            gained
        }
        SkillKind::Shield => {
            other.shield.add(
                skill.strength,
                skill.duration,
                Stacking::Add {
                    cap: defense.health,
                },
            );
            other.shield.amount
        }
        SkillKind::Empower => {
            other
                .power
                .add(skill.strength, skill.duration, Stacking::Strongest);
            other.power.amount
        }
    };
    let defeated = !other.alive();
    if skill.kind == SkillKind::Damage
        && amount > 0
        && (defeated
            || world
                .get::<crate::brain::CastTiming>(target)
                .is_some_and(|t| t.interrupt_on_damage))
    {
        crate::brain::cancel_cast(world, target);
    }
    let event = CombatEvent::Cast {
        source,
        target,
        kind: skill.kind,
        amount,
        absorbed,
    };
    world.send(event);
    if defeated {
        world.send(CombatEvent::Defeated { source, target });
        crate::inventory::on_defeat(world, source, target);
    }
    Ok(event)
}

/// Timer advancement precedes decisions. Do not call this for render interpolation.
pub struct CombatPlugin;
impl Plugin for CombatPlugin {
    fn build(self, w: &mut World, s: &mut Schedule) {
        initialize(w);
        s.system(
            "combat.timers",
            &[],
            System::write(|world, _| {
                initialize(world);
                let Some(time) = world.resource::<FixedTime>().copied() else {
                    return;
                };
                let skipped: std::collections::BTreeSet<_> = world
                    .query::<crate::play::LocalStep>()
                    .filter_map(|(e, s)| (!s.advances).then_some(e))
                    .collect();
                crate::abilities::advance(world, &skipped);
                let released: Vec<_> = world
                    .query::<crate::melee::Stagger>()
                    .filter(|(_, s)| s.until <= time.tick)
                    .map(|(id, _)| id)
                    .collect();
                for id in released {
                    world.remove::<crate::melee::Stagger>(id);
                }
                for (_, tags) in world.query_mut::<crate::rules::Tags>() {
                    tags.expire(time.tick);
                }
                for (id, current, stats) in world.join_mut::<Vitals, Attributes>() {
                    if skipped.contains(&id) {
                        continue;
                    }
                    current.advance(*stats, time.delta);
                }
                crate::pursuit::refresh(world);
                crate::delivery::step(world, time.delta.as_secs_f64());
            })
            .in_stage(Stage::PreUpdate),
        );
    }
}
pub fn initialize(w: &mut World) {
    // Dynamic rosters may be missing a definition until the next spawn.
    // Unresolved casts fail without consuming mana or advancing cooldown.
    let _ = bind_skills(w);
    let missing: Vec<_> = w
        .without::<Attributes, Vitals>()
        .map(|(id, &stats)| (id, stats))
        .collect();
    for (id, stats) in missing {
        let _ = w.insert(id, Vitals::full(stats));
    }
}
