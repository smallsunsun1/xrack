//! Project definitions are immutable during play. Instances and cooldowns
//! belong to the world, references use stable keys rather than array slots.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Resource {
    Effect {
        duration: Millis,
        power: i32,
    },
    Ability {
        damage: u32,
        cooldown: Millis,
        #[serde(default)]
        windup: Millis,
        #[serde(default)]
        effect: Option<String>,
    },
    Enemy {
        health: u32,
        ability: String,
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
                effect: Some(id), ..
            } => *id = bind(id, "effect")?,
            Self::Enemy { ability, loot, .. } => {
                *ability = bind(ability, "ability")?;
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
            Resource::Effect { duration, .. } => duration.0 > 0,
            Resource::Ability {
                cooldown, effect, ..
            } => {
                if let Some(id) = effect {
                    require(id, "effect")?;
                }
                cooldown.0 > 0
            }
            Resource::Enemy {
                health,
                ability,
                loot,
            } => {
                require(ability, "ability")?;
                if let Some(id) = loot {
                    require(id, "loot")?;
                }
                *health > 0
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
                        "item" | "loot" | "ability" | "effect" | "enemy"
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
