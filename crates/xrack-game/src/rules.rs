//! Checked dataflow for reflected component fields and fixed-tick abilities.
//! Graph edges refer to an earlier node. Only the final write mutates the ECS.
use crate::combat::{self, CombatEvent, Rejected, Skill};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use xrack_ecs::{Component, EditError, Entity, FieldKind, PropertyValue, Reflect, Registry, World};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Tag(String);
impl TryFrom<String> for Tag {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        if s.len() > 128
            || s.split('.').any(|token| {
                token.is_empty()
                    || !token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        {
            return Err("invalid gameplay tag");
        }
        Ok(Self(s))
    }
}
impl From<Tag> for String {
    fn from(t: Tag) -> Self {
        t.0
    }
}
impl Default for Tag {
    fn default() -> Self {
        Self("state.active".into())
    }
}
impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl PropertyValue for Tag {
    fn parse_field(text: &str) -> Result<Self, EditError> {
        Self::new(text).map_err(|_| EditError::InvalidValue)
    }
}
impl Tag {
    pub fn new(s: &str) -> Result<Self, &'static str> {
        s.to_owned().try_into()
    }
    pub fn matches(&self, query: &Tag) -> bool {
        self == query
            || self
                .0
                .strip_prefix(&query.0)
                .is_some_and(|tail| tail.starts_with('.'))
    }
}
#[derive(Clone, Copy, Debug, Default, Reflect, Serialize, Deserialize, PartialEq, Eq)]
pub enum Stack {
    Replace,
    #[default]
    Refresh,
    Accumulate(#[inspect(min = 1, max = 64)] u8),
}
#[derive(Clone, Debug, Reflect, Serialize, Deserialize)]
pub struct Grant {
    pub tag: Tag,
    #[inspect(min = 1)]
    pub ticks: u32,
    pub stacking: Stack,
}
impl Default for Grant {
    fn default() -> Self {
        Self {
            tag: Tag::default(),
            ticks: 50,
            stacking: Stack::Refresh,
        }
    }
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Reflect, Serialize, Deserialize)]
struct TimedTag {
    key: Tag,
    expires: Vec<u64>,
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Component, Reflect, Serialize, Deserialize)]
pub struct Tags {
    permanent: Vec<Tag>,
    until: Vec<TimedTag>,
}
impl Tags {
    pub fn validate(&self) -> bool {
        self.permanent.len() <= 64
            && self.until.len() <= 64
            && self.permanent.iter().collect::<BTreeSet<_>>().len() == self.permanent.len()
            && self
                .until
                .iter()
                .map(|t| &t.key)
                .collect::<BTreeSet<_>>()
                .len()
                == self.until.len()
            && self.until.iter().all(|t| {
                (1..=64).contains(&t.expires.len())
                    && t.expires.is_sorted()
                    && !t.expires.contains(&0)
            })
    }
    pub fn set(&mut self, tag: Tag, on: bool) {
        if !on {
            self.permanent.retain(|key| key != &tag);
        } else if !self.permanent.contains(&tag) {
            self.permanent.push(tag);
        }
    }
    pub fn count(&self, key: &Tag, tick: u64) -> usize {
        self.permanent.iter().filter(|t| t.matches(key)).count()
            + self
                .until
                .iter()
                .filter(|entry| entry.key.matches(key))
                .flat_map(|entry| &entry.expires)
                .filter(|&&end| end > tick)
                .count()
    }
    pub fn expire(&mut self, tick: u64) {
        self.until.retain_mut(|entry| {
            entry.expires.retain(|&x| x > tick);
            !entry.expires.is_empty()
        });
    }
    pub fn dispel(&mut self, query: &Tag) {
        self.until.retain(|entry| !entry.key.matches(query))
    }
    pub fn grant(&mut self, g: &Grant, now: u64) -> Result<(), &'static str> {
        if g.ticks == 0 || matches!(g.stacking, Stack::Accumulate(0 | 65..)) {
            return Err("invalid duration or stack cap");
        }
        let end = now
            .checked_add(u64::from(g.ticks))
            .ok_or("effect clock overflow")?;
        self.expire(now);
        let slot = match self.until.iter().position(|s| s.key == g.tag) {
            Some(i) => i,
            None => {
                if self.until.len() >= 64 {
                    return Err("Too many active status tags");
                }
                self.until.push(TimedTag {
                    key: g.tag.clone(),
                    expires: vec![],
                });
                self.until.len() - 1
            }
        };
        let stacks = &mut self.until[slot].expires;
        match g.stacking {
            Stack::Replace => {
                stacks.clear();
                stacks.push(end)
            }
            Stack::Refresh => {
                let longest = stacks.iter().copied().max().unwrap_or(end);
                stacks.clear();
                stacks.push(longest.max(end))
            }
            Stack::Accumulate(limit) => {
                stacks.push(end);
                stacks.sort_unstable();
                let excess = stacks.len().saturating_sub(limit.into());
                stacks.drain(..excess);
            }
        }
        Ok(())
    }
}

#[derive(Component, Reflect, Clone, Debug, Default, Serialize, Deserialize)]
pub struct AbilityPolicy {
    pub required: Vec<Tag>,
    pub blocked: Vec<Tag>,
    pub immune: Vec<Tag>,
    pub dispel: Vec<Tag>,
    pub apply: Vec<Grant>,
}
impl AbilityPolicy {
    pub fn cast(
        &self,
        w: &mut World,
        source: Entity,
        target: Entity,
        skill: &Skill,
        now: u64,
    ) -> Result<CombatEvent, Rejected> {
        combat::cast_at(w, source, target, skill, Some(self), now)
    }
    pub fn valid(&self) -> bool {
        self.apply
            .iter()
            .all(|g| g.ticks > 0 && !matches!(g.stacking, Stack::Accumulate(0 | 65..)))
    }
    /// Build status changes on a private copy before charging the caster.
    pub(crate) fn prepare(
        &self,
        w: &World,
        source: Entity,
        target: Entity,
        now: u64,
    ) -> Result<Option<Tags>, Rejected> {
        let can = |e, key: &Tag| w.get::<Tags>(e).is_some_and(|t| t.count(key, now) > 0);
        if self.required.iter().any(|k| !can(source, k))
            || self.blocked.iter().any(|k| can(source, k))
            || self.immune.iter().any(|k| can(target, k))
        {
            return Err(Rejected::Gate(crate::gameplay::CastError::Disabled));
        }
        if self.apply.is_empty() && self.dispel.is_empty() {
            return Ok(None);
        }
        let mut after = w.get::<Tags>(target).cloned().unwrap_or_default();
        for key in &self.dispel {
            after.dispel(key);
        }
        for grant in &self.apply {
            after
                .grant(grant, now)
                .map_err(|_| Rejected::InvalidTarget)?;
        }
        Ok(Some(after))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Boolean,
    Text,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Value {
    Number(f64),
    Boolean(bool),
    Text(String),
}
impl Value {
    fn kind(&self) -> Kind {
        match self {
            Self::Number(_) => Kind::Number,
            Self::Boolean(_) => Kind::Boolean,
            Self::Text(_) => Kind::Text,
        }
    }
    fn display(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Boolean(v) => v.to_string(),
            Self::Text(s) => s.clone(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Field {
    pub component: String,
    pub path: String,
}
impl Field {
    fn kind(&self, registry: &Registry, writer: bool) -> Result<Kind, String> {
        let schema = registry
            .inspect_fields(&self.component, None, None)
            .map_err(|e| e.to_string())?;
        let (_, p, _) = schema
            .iter()
            .find(|(key, _, _)| *key == self.path)
            .ok_or_else(|| format!("missing field {}.{}", self.component, self.path))?;
        if writer && p.read_only {
            return Err("read-only destination".into());
        }
        match p.kind {
            FieldKind::Number => Ok(Kind::Number),
            FieldKind::Toggle => Ok(Kind::Boolean),
            FieldKind::Text => Ok(Kind::Text),
            _ => Err("unsupported graph field".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Node {
    Literal(Value),
    Read(Field),
    Has(Tag),
    Add(usize, usize),
    Multiply(usize, usize),
    Less(usize, usize),
    Equal(usize, usize),
    And(usize, usize),
    Choose {
        condition: usize,
        yes: usize,
        no: usize,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub output: usize,
    pub write: Option<Field>,
}
pub struct Program {
    graph: Graph,
    kinds: Vec<Kind>,
}
impl Graph {
    pub fn compile(self, r: &Registry) -> Result<Program, String> {
        use Kind::*;
        if self.nodes.len() > 256 {
            return Err("logic graph exceeds 256 nodes".into());
        }
        let mut types = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let input = |x: usize| {
                types
                    .get(x)
                    .copied()
                    .ok_or_else(|| format!("node {i}: dangling or forward edge"))
            };
            let ty = match n {
                Node::Literal(v) if !matches!(v,Value::Number(x) if !x.is_finite()) => v.kind(),
                Node::Read(f) => f.kind(r, false)?,
                Node::Has(_) => Boolean,
                Node::Add(a, b) | Node::Multiply(a, b) | Node::Less(a, b)
                    if input(*a)? == Number && input(*b)? == Number =>
                {
                    if matches!(n, Node::Less(..)) {
                        Boolean
                    } else {
                        Number
                    }
                }
                Node::Equal(a, b) if input(*a)? == input(*b)? => Boolean,
                Node::And(a, b) if input(*a)? == Boolean && input(*b)? == Boolean => Boolean,
                Node::Choose { condition, yes, no }
                    if input(*condition)? == Boolean && input(*yes)? == input(*no)? =>
                {
                    input(*yes)?
                }
                _ => return Err(format!("node {i}: type mismatch or nonfinite literal")),
            };
            types.push(ty);
        }
        let ty = types.get(self.output).ok_or("missing graph output")?;
        if let Some(f) = &self.write
            && f.kind(r, true)? != *ty
        {
            return Err("incompatible destination".into());
        }
        Ok(Program {
            graph: self,
            kinds: types,
        })
    }
}
impl Program {
    pub fn execute(
        &self,
        registry: &Registry,
        world: &mut World,
        id: Entity,
        tick: u64,
    ) -> Result<Value, String> {
        if !world.contains(id) {
            return Err("stale graph subject".into());
        }
        let mut cache = vec![None; self.kinds.len()];
        let output = self.eval(self.graph.output, registry, world, id, tick, &mut cache)?;
        if let Some(f) = &self.graph.write {
            if f.kind(registry, true)? != output.kind() {
                return Err("destination schema changed".into());
            }
            registry
                .write(world, id, &f.component, &f.path, &output.display())
                .map_err(|e| e.to_string())?;
        }
        Ok(output)
    }
    fn eval(
        &self,
        index: usize,
        reg: &Registry,
        w: &World,
        id: Entity,
        tick: u64,
        cache: &mut [Option<Value>],
    ) -> Result<Value, String> {
        if let Some(v) = &cache[index] {
            return Ok(v.clone());
        }
        use Value::*;
        let mut read = |i: &usize| self.eval(*i, reg, w, id, tick, cache);
        let value = match &self.graph.nodes[index] {
            Node::Literal(v) => v.clone(),
            Node::Read(f) => {
                let s = reg
                    .read(w, id, &f.component, &f.path)
                    .ok_or("missing source")?;
                match self.kinds[index] {
                    Kind::Boolean => Boolean(s.parse().map_err(|_| "expected boolean")?),
                    Kind::Number => Number(s.parse().map_err(|_| "expected number")?),
                    Kind::Text => Text(s),
                }
            }
            Node::Has(tag) => Boolean(
                w.get::<Tags>(id)
                    .is_some_and(|set| set.count(tag, tick) > 0),
            ),
            Node::Equal(a, b) => Boolean(read(a)? == read(b)?),
            Node::And(a, b) => Boolean(read(a)? == Boolean(true) && read(b)? == Boolean(true)),
            Node::Choose { condition, yes, no } => {
                if read(condition)? == Boolean(true) {
                    read(yes)?
                } else {
                    read(no)?
                }
            }
            n @ (Node::Add(a, b) | Node::Multiply(a, b) | Node::Less(a, b)) => {
                let (Number(x), Number(y)) = (read(a)?, read(b)?) else {
                    return Err("expected numbers".into());
                };
                match n {
                    Node::Less(..) => Boolean(x < y),
                    Node::Multiply(..) => Number(x * y),
                    _ => Number(x + y),
                }
            }
        };
        if matches!(&value,Number(x) if !x.is_finite()) {
            return Err(format!("node {index}: overflow"));
        }
        cache[index] = Some(value.clone());
        Ok(value)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Attributes;
    #[test]
    fn typed_output_and_dead_branch() {
        let mut registry = Registry::default();
        registry.register::<Attributes>("stats").unwrap();
        let mut w = World::new();
        let id = w.spawn((Attributes::default(),));
        let field = Field {
            component: "stats".into(),
            path: "health".into(),
        };
        let graph = Graph {
            nodes: vec![
                Node::Read(field.clone()),
                Node::Literal(Value::Number(4.)),
                Node::Add(0, 1),
                Node::Literal(Value::Boolean(true)),
                Node::Literal(Value::Number(f64::MAX)),
                Node::Multiply(4, 4),
                Node::Choose {
                    condition: 3,
                    yes: 2,
                    no: 5,
                },
            ],
            output: 6,
            write: Some(field),
        };
        let plan = graph.clone().compile(&registry).unwrap();
        assert_eq!(
            plan.execute(&registry, &mut w, id, 0).unwrap(),
            Value::Number(104.)
        );
        assert_eq!(w.get::<Attributes>(id).unwrap().health, 104);
        let mut invalid = graph.clone();
        invalid.output = 3;
        assert!(invalid.compile(&registry).is_err());
        let mut invalid = graph.clone();
        invalid.nodes[2] = Node::Add(2, 1);
        assert!(invalid.compile(&registry).is_err());
        let mut invalid = graph;
        invalid.output = 5;
        assert!(
            invalid
                .compile(&registry)
                .unwrap()
                .execute(&registry, &mut w, id, 0)
                .is_err()
        );
        assert_eq!(w.get::<Attributes>(id).unwrap().health, 104);
        w.despawn(id);
        assert!(plan.execute(&registry, &mut w, id, 1).is_err());
    }
    #[test]
    fn immunity_is_checked_before_mana_or_cooldown_changes() {
        use crate::combat::{SkillKind, Vitals};
        let mut w = World::new();
        let mut tags = Tags::default();
        let immune = Tag::new("defense.immune").unwrap();
        tags.set(immune.clone(), true);
        let stats = Attributes {
            mana: 50,
            ..Default::default()
        };
        let e = w.spawn((stats, Vitals::full(stats), tags));
        let grant = Tag::new("buff.shield").unwrap();
        let policy = AbilityPolicy {
            immune: vec![immune.clone()],
            apply: vec![Grant {
                tag: grant.clone(),
                ticks: 2,
                stacking: Stack::Replace,
            }],
            ..Default::default()
        };
        let skill = Skill {
            kind: SkillKind::Shield,
            ..Default::default()
        };
        assert!(policy.cast(&mut w, e, e, &skill, 1).is_err());
        let v = w.get::<Vitals>(e).unwrap();
        assert_eq!((v.mana, v.cooldown), (50, 0));
        w.get_mut::<Tags>(e).unwrap().set(immune, false);
        policy.cast(&mut w, e, e, &skill, 2).unwrap();
        assert_eq!(w.get::<Vitals>(e).unwrap().mana, 42);
        let active = w.get::<Tags>(e).unwrap();
        assert_eq!(active.count(&grant, 3), 1);
        assert_eq!(active.count(&grant, 4), 0);
    }
    #[test]
    fn tags_expire_stack_and_dispel_by_segment() {
        let mut t = Tags::default();
        let g = Grant {
            tag: Tag::new("state.burn.hot").unwrap(),
            ticks: 4,
            stacking: Stack::Accumulate(2),
        };
        for i in 0..3 {
            t.grant(&g, i).unwrap();
        }
        assert_eq!(t.count(&Tag::new("state.burn").unwrap(), 3), 2);
        assert_eq!(t.count(&Tag::new("state.bur").unwrap(), 3), 0);
        assert_eq!(t.count(&g.tag, 5), 1);
        t.dispel(&Tag::new("state").unwrap());
        assert_eq!(t.count(&g.tag, 5), 0);
        assert!(Tag::new("x..y").is_err());
    }
}
