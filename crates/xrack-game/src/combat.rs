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
        self.cooldown = self.cooldown.saturating_sub(1);
        self.casting = self.casting.saturating_sub(1);
        self.hurt = self.hurt.saturating_sub(1);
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
/// Validate both actors before consuming any mana or changing the cooldown.
pub fn check(world: &World, source: Entity, target: Entity, skill: &Skill) -> Result<(), Rejected> {
    let actor = world.get::<Vitals>(source).ok_or(Rejected::MissingActor)?;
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
        && distance(world, source, target).is_none_or(|d| d > f64::from(skill.range))
    {
        return Err(Rejected::OutOfRange);
    }
    if let Some(chain) = world.get::<EffectChain>(source) {
        for extra in &chain.effects {
            extra.resolve(world, source, target)?;
        }
    }
    Ability {
        cost: skill.cost,
        cooldown: skill.cooldown,
    }
    .check(actor.mana, actor.cooldown, true)
    .map_err(Rejected::Gate)
}
pub fn cast(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
) -> Result<CombatEvent, Rejected> {
    check(world, source, target, skill)?;
    let extra = world
        .get::<EffectChain>(source)
        .into_iter()
        .flat_map(|c| &c.effects)
        .map(|effect| effect.resolve(world, source, target))
        .collect::<Result<Vec<_>, _>>()?;
    let actor = world
        .get_mut::<Vitals>(source)
        .ok_or(Rejected::MissingActor)?;
    Ability {
        cost: skill.cost,
        cooldown: skill.cooldown,
    }
    .commit(&mut actor.mana, &mut actor.cooldown, true)
    .map_err(Rejected::Gate)?;
    actor.casting = 12;
    let first = apply_effect(world, source, target, skill)?;
    world.send(SkillActivation { source, target });
    for (to, effect) in extra {
        if world.get::<Vitals>(to).is_some_and(Vitals::alive) {
            apply_effect(world, source, to, &effect)?;
        }
    }
    Ok(first)
}
fn apply_effect(
    world: &mut World,
    source: Entity,
    target: Entity,
    skill: &Skill,
) -> Result<CombatEvent, Rejected> {
    let defense = *world
        .get::<Attributes>(target)
        .ok_or(Rejected::InvalidTarget)?;
    let power = world
        .get::<Attributes>(source)
        .ok_or(Rejected::MissingActor)?
        .power;
    let attack = power.saturating_add(
        world
            .get::<Vitals>(source)
            .ok_or(Rejected::MissingActor)?
            .power
            .amount,
    );
    let other = world
        .get_mut::<Vitals>(target)
        .ok_or(Rejected::InvalidTarget)?;
    let mut absorbed = 0;
    let amount = match skill.kind {
        SkillKind::Damage => {
            let raw = skill
                .strength
                .saturating_add(attack)
                .saturating_sub(defense.armor);
            absorbed = raw.min(other.shield.amount);
            other.shield.amount -= absorbed;
            let n = (raw - absorbed).min(other.health);
            other.health -= n;
            if n > 0 {
                other.hurt = 8;
            }
            n
        }
        SkillKind::Heal => {
            let n = skill
                .strength
                .min(defense.health.saturating_sub(other.health));
            other.health += n;
            n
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
                let Some(delta) = world.resource::<FixedTime>().map(|t| t.delta) else {
                    return;
                };
                for (_, current, stats) in world.join_mut::<Vitals, Attributes>() {
                    current.advance(*stats, delta);
                }
            })
            .in_stage(Stage::PreUpdate),
        );
    }
}
pub fn initialize(w: &mut World) {
    let missing: Vec<_> = w
        .without::<Attributes, Vitals>()
        .map(|(id, &stats)| (id, stats))
        .collect();
    for (id, stats) in missing {
        let _ = w.insert(id, Vitals::full(stats));
    }
}
