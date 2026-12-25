//! Project definitions are immutable during play. Instances and cooldowns
//! belong to the world, references use stable keys rather than array slots.

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

pub const MAX_ABILITIES: usize = 8;

/// Socket positions are root-relative centimetres. Root motion is cumulative
/// and uses the same local XZ axes, with -Z pointing forwards.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponKey {
    pub frame: u32,
    pub grip: [i32; 3],
    pub tip: [i32; 3],
    #[serde(default)]
    pub root: [i32; 2],
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComboWindow {
    pub open: u32,
    pub close: u32,
    pub next: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackSpec {
    pub clip: String,
    pub socket: String,
    #[serde(default)]
    pub motion_root: String,
    pub fps: u32,
    pub hit_frame: u32,
    pub hit_end: u32,
    pub radius_cm: u32,
    #[serde(default)]
    pub stagger: Millis,
    #[serde(default)]
    pub combo: Option<ComboWindow>,
    pub samples: Vec<WeaponKey>,
}
impl AttackSpec {
    pub fn valid(&self) -> bool {
        let Some(last) = self.samples.last() else {
            return false;
        };
        let name =
            |s: &str| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        name(&self.clip)
            && name(&self.socket)
            && (self.motion_root.is_empty() || name(&self.motion_root))
            && (1..=240).contains(&self.fps)
            && (2..=64).contains(&self.samples.len())
            && self.samples[0].frame == 0
            && self.samples[0].root == [0; 2]
            && last.frame <= self.fps * 10
            && (1..=self.hit_end).contains(&self.hit_frame)
            && self.hit_end <= last.frame
            && (1..=200).contains(&self.radius_cm)
            && self.stagger.0 <= 10_000
            && self.samples.iter().all(|k| {
                k.grip != k.tip
                    && k.grip
                        .iter()
                        .chain(&k.tip)
                        .chain(&k.root)
                        .all(|n| n.unsigned_abs() <= 10_000)
            })
            && self.samples.windows(2).all(|pair| {
                let (a, b) = (&pair[0], &pair[1]);
                a.frame < b.frame
                    && f64::from(a.root[0].abs_diff(b.root[0]))
                        .hypot(f64::from(a.root[1].abs_diff(b.root[1])))
                        * f64::from(self.fps)
                        <= 10_000.0 * f64::from(b.frame - a.frame)
            })
            && self.combo.as_ref().is_none_or(|c| {
                c.open >= self.hit_frame
                    && c.open <= c.close
                    && c.close <= last.frame
                    && key(&c.next)
            })
    }
}

/// Distances are world units except for the explicit centimetre displacement.
/// A missing delivery is an immediate single-target strike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DeliverySpec {
    pub projectile_speed: u32,
    pub radius: u32,
    pub knockback_cm: u32,
    pub tick_damage: u32,
    pub interval: Millis,
    pub duration: Millis,
    pub launch_sound: u32,
    pub launch_particles: u32,
    pub hit_sound: u32,
    pub hit_particles: u32,
}
impl DeliverySpec {
    pub fn valid(self) -> bool {
        self.projectile_speed <= 10_000
            && self.radius <= 1_000
            && self.knockback_cm <= 10_000
            && (if self.tick_damage == 0 {
                self.duration.0 == 0 && self.interval.0 == 0
            } else {
                self.tick_damage <= 10_000
                    && self.interval.0 > 0
                    && self.duration.0 >= self.interval.0
                    && self.duration.0 <= 600_000
                    && self.duration.0 / self.interval.0 <= 1_000
            })
    }
}
pub const MAX_EFFECTS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Damage,
    Heal,
    Shield,
    #[default]
    Empower,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectTarget {
    Target,
    #[default]
    Caster,
}

pub fn ability_keys<'a>(
    ability: &'a str,
    abilities: &'a [String],
) -> impl Iterator<Item = &'a str> {
    (!ability.is_empty())
        .then_some(ability)
        .into_iter()
        .chain(abilities.iter().map(String::as_str))
}

pub fn effect_keys<'a>(
    effect: &'a Option<String>,
    effects: &'a [String],
) -> impl Iterator<Item = &'a str> {
    effect
        .as_deref()
        .into_iter()
        .chain(effects.iter().map(String::as_str))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Resource {
    Effect {
        #[serde(default)]
        duration: Millis,
        power: i32,
        #[serde(default)]
        operation: EffectKind,
        #[serde(default)]
        recipient: EffectTarget,
    },
    Ability {
        damage: u32,
        cooldown: Millis,
        #[serde(default)]
        windup: Millis,
        #[serde(default)]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        effects: Vec<String>,
        #[serde(default)]
        range: Option<u32>,
        #[serde(default)]
        cost: Option<u32>,
        #[serde(default)]
        recovery: Option<Millis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delivery: Option<DeliverySpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attack: Option<AttackSpec>,
    },
    Behavior {
        team: u32,
        sight: u32,
        leash: u32,
        speed: u32,
        #[serde(default)]
        navigate: bool,
    },
    Enemy {
        health: u32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        ability: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        abilities: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        behavior: Option<String>,
        #[serde(default)]
        loot: Option<String>,
    },
    Loot {
        item: String,
        count: u32,
    },
    Item {
        #[serde(default)]
        id: Option<u32>,
        limit: u32,
        slot: u32,
        power: u32,
        armor: u32,
    },
    /// A game-owned schema with explicitly typed fields. References must
    /// resolve, and their target schema is checked even across packs.
    Data {
        schema: String,
        fields: BTreeMap<String, Field>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Field {
    Number(i64),
    Flag(bool),
    Text(String),
    Ref(Reference),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub target: String,
    pub schema: String,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn key(name: &str) -> bool {
    let mut pieces = name.split("::");
    let valid = |part: &str| {
        (1..=96).contains(&part.len())
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    };
    pieces.next().is_some_and(valid) && pieces.next().is_none_or(valid) && pieces.next().is_none()
}

/// Authored times use explicit units. Only the fixed-step boundary rounds,
/// always up, so cooldowns never complete earlier on a slower simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Millis(pub u32);

impl Millis {
    pub fn ticks(self, hz: u32) -> u32 {
        (u64::from(self.0) * u64::from(hz))
            .div_ceil(1000)
            .min(u64::from(u32::MAX)) as u32
    }
}
impl std::str::FromStr for Millis {
    type Err = io::Error;
    fn from_str(text: &str) -> io::Result<Self> {
        let bad = || invalid("Expected a duration such as 500ms or 1.5s");
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if let Some(s) = text.strip_suffix("ms").filter(|s| digits(s)) {
            return s.parse().map(Self).map_err(|_| bad());
        }
        let seconds = text.strip_suffix('s').ok_or_else(bad)?;
        let (s, frac) = if let Some((a, b)) = seconds.split_once('.') {
            if b.len() > 3 || !digits(b) {
                return Err(bad());
            }
            (
                a,
                b.parse::<u32>().map_err(|_| bad())? * 10u32.pow((3 - b.len()) as u32),
            )
        } else {
            (seconds, 0)
        };
        if !digits(s) {
            return Err(bad());
        }
        s.parse::<u32>()
            .ok()
            .and_then(|n| n.checked_mul(1000))
            .and_then(|n| n.checked_add(frac))
            .map(Self)
            .ok_or_else(bad)
    }
}
impl Serialize for Millis {
    fn serialize<T: serde::Serializer>(&self, s: T) -> Result<T::Ok, T::Error> {
        s.serialize_str(&format!("{}ms", self.0))
    }
}
impl<'de> Deserialize<'de> for Millis {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

pub type Catalog = BTreeMap<String, Resource>;
impl Resource {
    /// Traverse every edge with its required target type, including fields
    /// declared by games. The same traversal drives linking and validation.
    pub fn rebind(
        &mut self,
        mut bind: impl FnMut(&str, &str) -> io::Result<String>,
    ) -> io::Result<()> {
        match self {
            Self::Ability {
                effect,
                effects,
                attack,
                ..
            } => {
                if let Some(combo) = attack.as_mut().and_then(|a| a.combo.as_mut()) {
                    combo.next = bind(&combo.next, "ability")?;
                }
                for id in effect.iter_mut().chain(effects.iter_mut()) {
                    *id = bind(id, "effect")?;
                }
            }
            Self::Enemy {
                ability,
                abilities,
                behavior,
                loot,
                ..
            } => {
                if !ability.is_empty() {
                    *ability = bind(ability, "ability")?;
                }
                for id in abilities {
                    *id = bind(id, "ability")?;
                }
                if let Some(id) = behavior {
                    *id = bind(id, "behavior")?;
                }
                if let Some(id) = loot {
                    *id = bind(id, "loot")?;
                }
            }
            Self::Loot { item, .. } => *item = bind(item, "item")?,
            Self::Data { fields, .. } => {
                for v in fields.values_mut() {
                    if let Field::Ref(link) = v {
                        link.target = bind(&link.target, &link.schema)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn schema(&self) -> &str {
        match self {
            Self::Effect { .. } => "effect",
            Self::Ability { .. } => "ability",
            Self::Behavior { .. } => "behavior",
            Self::Enemy { .. } => "enemy",
            Self::Item { .. } => "item",
            Self::Loot { .. } => "loot",
            Self::Data { schema, .. } => schema,
        }
    }
}
pub fn resolve<'a>(catalog: &'a Catalog, name: &str, schema: &str) -> io::Result<&'a Resource> {
    catalog
        .get(name)
        .filter(|r| r.schema() == schema)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Expected resource {name} of type {schema}"),
            )
        })
}
pub fn validate(catalog: &Catalog) -> io::Result<()> {
    validate_imports(catalog, |_| false)
}
pub fn validate_imports(catalog: &Catalog, external: impl Fn(&str) -> bool) -> io::Result<()> {
    let require = |name: &str, schema: &str| {
        if !key(name) {
            return Err(invalid("Invalid resource reference"));
        }
        if !catalog.contains_key(name) && external(name) {
            return Ok(None);
        }
        resolve(catalog, name, schema).map(Some)
    };
    if catalog.len() > 1024 {
        return Err(invalid("Too many resources"));
    }
    for (name, entry) in catalog {
        if !key(name) {
            return Err(invalid("Invalid resource key"));
        }
        let valid = match entry {
            Resource::Effect {
                duration,
                power,
                operation,
                recipient,
            } => {
                (1..=100_000).contains(power)
                    && match operation {
                        EffectKind::Damage => *recipient == EffectTarget::Target,
                        EffectKind::Heal => true,
                        EffectKind::Shield | EffectKind::Empower => duration.0 > 0,
                    }
            }
            Resource::Ability {
                damage,
                cooldown,
                effect,
                effects,
                range,
                cost,
                delivery,
                attack,
                windup,
                ..
            } => {
                if let Some(combo) = attack.as_ref().and_then(|a| a.combo.as_ref()) {
                    require(&combo.next, "ability")?;
                }
                for id in effect_keys(effect, effects) {
                    require(id, "effect")?;
                }
                cooldown.0 > 0
                    && delivery.is_none_or(|d| d.valid() && *damage > 0)
                    && attack.as_ref().is_none_or(|a| {
                        a.valid()
                            && *damage > 0
                            && delivery.is_none_or(|d| d.projectile_speed == 0)
                            && (windup.0 == 0
                                || u64::from(windup.0)
                                    >= (u64::from(a.hit_frame) * 1000).div_ceil(u64::from(a.fps)))
                    })
                    && *damage <= 10_000
                    && effects.len() <= MAX_EFFECTS
                    && (effects.is_empty() || effect.is_none())
                    && range.is_none_or(|n| (1..=10_000).contains(&n))
                    && cost.is_none_or(|n| n <= 10_000)
            }
            Resource::Behavior {
                team,
                sight,
                leash,
                speed,
                ..
            } => {
                *team > 0
                    && *sight > 0
                    && leash >= sight
                    && *leash <= 10_000
                    && (1..=24).contains(speed)
            }
            Resource::Enemy {
                health,
                ability,
                abilities,
                behavior,
                loot,
            } => {
                let mut seen = BTreeSet::new();
                for id in ability_keys(ability, abilities) {
                    require(id, "ability")?;
                    if !seen.insert(id) {
                        return Err(io::Error::other(format!(
                            "Duplicate ability {id} on {name}"
                        )));
                    }
                }
                for id in &seen {
                    if let Some(Resource::Ability {
                        attack: Some(a), ..
                    }) = catalog.get(*id)
                        && let Some(c) = &a.combo
                        && !seen.contains(c.next.as_str())
                        && !external(&c.next)
                    {
                        return Err(io::Error::other(format!(
                            "{name} has no combo skill {}",
                            c.next
                        )));
                    }
                }
                if let Some(id) = behavior {
                    require(id, "behavior")?;
                }
                if let Some(id) = loot {
                    require(id, "loot")?;
                }
                (1..=100_000).contains(health)
                    && (1..=MAX_ABILITIES).contains(&seen.len())
                    && (abilities.is_empty() || ability.is_empty())
            }
            Resource::Item { limit, id, .. } => *limit > 0 && *id != Some(0),
            Resource::Loot { item, count } => {
                *count > 0
                    && match require(item, "item")? {
                        Some(Resource::Item { limit, .. }) => count <= limit,
                        None => true,
                        _ => false,
                    }
            }
            Resource::Data { schema, fields } => {
                for field in fields.values() {
                    if let Field::Ref(link) = field {
                        require(&link.target, &link.schema)?;
                    }
                }
                key(schema)
                    && !matches!(
                        schema.as_str(),
                        "item" | "loot" | "ability" | "effect" | "enemy" | "behavior"
                    )
                    && fields.keys().all(|k| key(k))
            }
        };
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid {} definition {name}", entry.schema()),
            ));
        }
    }
    Ok(())
}
