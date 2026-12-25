//! Project definitions are immutable during play. Instances and cooldowns
//! belong to the world, references use stable keys rather than array slots.
use super::{invalid, key};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Resource {
    Effect {
        duration_ticks: u32,
        power: i32,
    },
    Ability {
        damage: u32,
        cooldown_ticks: u32,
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

pub type Catalog = BTreeMap<String, Resource>;
impl Resource {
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
    if catalog.len() > 1024 {
        return Err(invalid("Too many resources"));
    }
    for (name, entry) in catalog {
        if !key(name) {
            return Err(invalid("Invalid resource key"));
        }
        let valid = match entry {
            Resource::Effect { duration_ticks, .. } => *duration_ticks > 0,
            Resource::Ability {
                cooldown_ticks,
                effect,
                ..
            } => {
                if let Some(id) = effect {
                    resolve(catalog, id, "effect")?;
                }
                *cooldown_ticks > 0
            }
            Resource::Enemy {
                health,
                ability,
                loot,
            } => {
                resolve(catalog, ability, "ability")?;
                if let Some(id) = loot {
                    resolve(catalog, id, "loot")?;
                }
                *health > 0
            }
            Resource::Item { limit, .. } => *limit > 0,
            Resource::Loot { item, count } => {
                matches!(resolve(catalog,item,"item")?,Resource::Item{limit,..} if *count>0 && count<=limit)
            }
            Resource::Data { schema, fields } => {
                for field in fields.values() {
                    if let Field::Ref(link) = field {
                        resolve(catalog, &link.target, &link.schema)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_checks_kind_count_and_custom_references() -> io::Result<()> {
        let mut c: Catalog = serde_json::from_str(
            r#"{
            "spark":{"kind":"effect","duration_ticks":8,"power":1},
            "hit":{"kind":"ability","damage":4,"cooldown_ticks":5,"effect":"spark"},
            "warden":{"kind":"enemy","health":30,"ability":"hit"},
            "gate":{"kind":"data","schema":"encounter","fields":{"boss":{"target":"warden","schema":"enemy"}}}
        }"#,
        )?;
        validate(&c)?;
        assert!(resolve(&c, "hit", "effect").is_err());
        c.remove("warden");
        assert!(validate(&c).is_err());
        c.remove("gate");
        c.insert(
            "spark".into(),
            Resource::Data {
                schema: "effect".into(),
                fields: Default::default(),
            },
        );
        assert!(validate(&c).is_err());
        Ok(())
    }
}
