//! Typed content shared with the compiler, runtime and game hosts.
use crate::{
    brain::CastTiming,
    combat::{Attributes, Skill, SkillKind},
    inventory::{DropEntry, Item, LootTable},
};
use std::io;
use xrack_ecs::{Component, ComponentData, Inspection, Reflect};
pub use xrack_runtime::native::game_catalog::*;

pub const BINDING: &str = "EnemyResource";
#[derive(Component, Reflect, Default, Clone)]
pub struct EnemyResource {
    pub key: String,
    // Track optional projections so a data-only edit can remove its own
    // effects and drops without clearing an actor's unrelated components.
    pub owns_effect: bool,
    pub owns_loot: bool,
}

pub(super) fn inventory_item(resource: &Resource) -> Option<Item> {
    match *resource {
        Resource::Item {
            id: Some(id),
            limit,
            slot,
            power,
            armor,
        } => Some(Item {
            id,
            limit,
            slot,
            power,
            armor,
        }),
        _ => None,
    }
}

fn read<T: Default + Reflect>(data: &ComponentData, name: &str) -> io::Result<T> {
    data.get(name)
        .map(|fields| T::from_fields(fields).map_err(io::Error::other))
        .unwrap_or_else(|| Ok(T::default()))
}

/// Materialize authored definitions before the first tick. Preserve local
/// targeting, movement and other unrelated overrides. Never reset live vitals.
pub fn materialize_enemy(
    catalog: &Catalog,
    key: &str,
    rate: u32,
    data: &mut ComponentData,
) -> io::Result<()> {
    if rate == 0 {
        return Err(io::Error::other("Invalid simulation rate"));
    }
    let Resource::Enemy {
        health,
        ability,
        loot,
    } = resolve(catalog, key, "enemy")?
    else {
        return Err(io::Error::other("Invalid enemy"));
    };
    let Resource::Ability {
        damage,
        cooldown,
        windup,
        effect,
    } = resolve(catalog, ability, "ability")?
    else {
        return Err(io::Error::other("Invalid ability"));
    };
    let prior = read::<EnemyResource>(data, BINDING)?;
    let mut attributes = read::<Attributes>(data, "Attributes")?;
    if !data.contains_key("Attributes") {
        attributes.power = 0;
        attributes.armor = 0;
    }
    attributes.health = *health;
    let mut skill = read::<Skill>(data, "Skill")?;
    skill.kind = SkillKind::Damage;
    skill.strength = *damage;
    skill.cooldown = cooldown.ticks(rate);
    if !data.contains_key("Skill") {
        skill.cost = 0;
    }
    let mut timing = read::<CastTiming>(data, "CastTiming")?;
    timing.windup = windup.ticks(rate);
    if prior.owns_effect {
        skill.duration = Skill::default().duration;
    }
    let mut extra = None;
    if let Some(effect) = effect
        && let Resource::Effect { duration, power } = resolve(catalog, effect, "effect")?
    {
        skill.duration = duration.ticks(rate);
        if *power != 0 {
            use crate::combat::{EffectChain, Recipient, SkillEffect};
            let bonus = u32::try_from(*power)
                .map_err(|_| io::Error::other("Empower requires nonnegative strength"))?;
            if bonus > 100000 {
                return Err(io::Error::other("Empower strength exceeds the ECS limit"));
            }
            extra = Some(EffectChain {
                effects: vec![SkillEffect {
                    kind: SkillKind::Empower,
                    recipient: Recipient::Caster,
                    strength: bonus,
                    duration: skill.duration,
                    ..Default::default()
                }],
            });
        }
    }
    if attributes.health > 100_000
        || attributes.health == 0
        || skill.strength == 0
        || skill.strength > 10_000
        || skill.cooldown > 60_000
        || skill.cooldown == 0
        || timing.windup > 3_600
        || skill.duration > 60_000
        || skill.duration == 0
    {
        return Err(io::Error::other(format!(
            "Out-of-range combat definition {key}"
        )));
    }
    if let Some(loot) = loot
        && let Resource::Loot { item, count } = resolve(catalog, loot, "loot")?
    {
        let definition = inventory_item(resolve(catalog, item, "item")?).ok_or_else(|| {
            io::Error::other(format!("Loot item {item} needs a stable numeric id"))
        })?;
        let table = LootTable {
            seed: 0,
            entries: vec![DropEntry {
                item: definition,
                count: *count,
                weight: 1,
            }],
        };
        table
            .validate()
            .map_err(|_| io::Error::other("Invalid loot definition"))?;
        data.insert("LootTable".into(), Inspection::collect(&table).stored);
    } else if prior.owns_loot {
        data.remove("LootTable");
    }
    let owns_effect = extra.is_some();
    if let Some(chain) = extra {
        data.insert("EffectChain".into(), Inspection::collect(&chain).stored);
    } else if prior.owns_effect {
        data.remove("EffectChain");
    }
    data.insert(
        BINDING.into(),
        Inspection::collect(&EnemyResource {
            key: key.into(),
            owns_effect,
            owns_loot: loot.is_some(),
        })
        .stored,
    );
    data.insert("Attributes".into(), Inspection::collect(&attributes).stored);
    data.insert("Skill".into(), Inspection::collect(&skill).stored);
    data.insert("CastTiming".into(), Inspection::collect(&timing).stored);
    Ok(())
}

/// Keep the authored map borrowed for games without data-bound actors.
pub fn materialize_scene<'a>(
    map: &'a crate::map::WorldMap,
    resources: &Catalog,
    rate: u32,
) -> io::Result<std::borrow::Cow<'a, crate::map::WorldMap>> {
    let mut output = std::borrow::Cow::Borrowed(map);
    for row in &map.objects {
        let Some(original) = map
            .scene
            .components(row.id)
            .filter(|d| d.contains_key(BINDING))
        else {
            continue;
        };
        let id = read::<EnemyResource>(original, BINDING)?.key;
        let mut data = original.clone();
        materialize_enemy(resources, &id, rate, &mut data)?;
        if &data != original {
            output.to_mut().set_components(row.id, data)?;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_checks_kind_count_and_custom_references() -> io::Result<()> {
        let mut c: Catalog = serde_json::from_str(
            r#"{
            "spark":{"kind":"effect","duration":"1.5s","power":1},
            "hit":{"kind":"ability","damage":4,"cooldown":"550ms","effect":"spark"},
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

#[test]
fn numeric_item_identity_is_shared_across_shop_and_namespaces() -> io::Result<()> {
    let mut settings = super::GameSettings::default();
    settings.globals.insert("gold".into(), 10);
    settings.shop = serde_json::from_str(r#"[{"item":42,"currency":"gold","price":2,"power":4}]"#)?;
    settings.resources = serde_json::from_str(
        r#"{
        "weapon::blade":{"kind":"item","id":42,"limit":1,"slot":0,"armor":0,"power":4}
    }"#,
    )?;
    settings.validate(&Default::default())?;
    let mut other = settings.resources["weapon::blade"].clone();
    if let Resource::Item { power, .. } = &mut other {
        *power = 6;
    }
    settings.resources.insert("boss::loot".into(), other);
    assert!(settings.validate(&Default::default()).is_err());
    settings.shop.clear();
    assert!(settings.validate(&Default::default()).is_err());
    Ok(())
}

#[test]
fn fixed_time_units_rates_and_combat_projection() -> io::Result<()> {
    use xrack_runtime::native::{game, gameplay};
    assert_eq!("1.5s".parse::<Millis>()?, "1500ms".parse()?);
    for bad in ["1", "-1s", "1.0001s", "ms", "4294968s", "2ticks", "NaNs"] {
        assert!(bad.parse::<Millis>().is_err(), "{bad}");
    }
    let data: Catalog = serde_json::from_str(
        r#"{
        "ember":{"kind":"effect","duration":"1.5s","power":4},
        "slash":{"kind":"ability","damage":19,"cooldown":"550ms","windup":"220ms","effect":"ember"},
        "seal":{"kind":"item","id":7,"limit":2,"slot":1,"power":1,"armor":0},
        "gift":{"kind":"loot","item":"seal","count":1},
        "boss":{"kind":"enemy","health":120,"ability":"slash","loot":"gift"}
    }"#,
    )?;
    validate(&data)?;
    for (rate, cd, delay) in [(30, 17, 7), (50, 28, 11), (60, 33, 14)] {
        let mut actor = ComponentData::new();
        materialize_enemy(&data, "boss", rate, &mut actor)?;
        let skill = read::<Skill>(&actor, "Skill")?;
        assert_eq!(
            (skill.strength, skill.cooldown, skill.duration),
            (19, cd, rate * 3 / 2)
        );
        assert_eq!(read::<Attributes>(&actor, "Attributes")?.health, 120);
        assert_eq!(read::<CastTiming>(&actor, "CastTiming")?.windup, delay);
        let effects = read::<crate::combat::EffectChain>(&actor, "EffectChain")?;
        assert_eq!(effects.effects[0].strength, 4);
        assert_eq!(effects.effects[0].duration, rate * 3 / 2);
        assert_eq!(
            read::<LootTable>(&actor, "LootTable")?.entries[0].item.id,
            7
        );
        assert_eq!(game::game_ticks(550, rate.into()), i64::from(cd));
        assert_eq!(gameplay::remaining(cd.into(), 0), i64::from(cd));
        assert_eq!(gameplay::remaining(cd.into(), i64::from(cd) + 1), 0);
        assert!(!gameplay::ready(true, i64::from(cd)));
        assert!(gameplay::ready(true, 0));
        let mut updated = data.clone();
        if let Resource::Enemy { loot, .. } = updated.get_mut("boss").unwrap() {
            *loot = None;
        }
        if let Resource::Ability { effect, .. } = updated.get_mut("slash").unwrap() {
            *effect = None;
        }
        materialize_enemy(&updated, "boss", rate, &mut actor)?;
        assert!(!actor.contains_key("LootTable"));
        assert!(!actor.contains_key("EffectChain"));
        assert_eq!(
            read::<Skill>(&actor, "Skill")?.duration,
            Skill::default().duration
        );
    }
    Ok(())
}
