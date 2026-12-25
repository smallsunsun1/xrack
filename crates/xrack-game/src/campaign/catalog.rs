//! Typed content shared with the compiler, runtime and game hosts.
use crate::{
    abilities::{AbilityControl, SkillSet, SkillSlot},
    brain::Brain,
    brain::CastTiming,
    combat::{Attributes, Skill, SkillKind},
    inventory::{DropEntry, Item, LootTable},
    perception::{Faction, Perception},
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
    pub overrides: Vec<super::overrides::InheritedField>,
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
    let mut candidate = data.clone();
    project_with_overrides(catalog, key, rate, &mut candidate)?;
    *data = candidate;
    Ok(())
}

fn project_with_overrides(
    catalog: &Catalog,
    key: &str,
    rate: u32,
    data: &mut ComponentData,
) -> io::Result<()> {
    let local = super::overrides::strip(data)?;
    project_enemy(catalog, key, rate, data)?;
    super::overrides::reapply(data, local)
}

/// Compile the same base skill and ordered effects for every attack slot.
/// Gameplay definitions use milliseconds. ECS components hold simulation ticks.
fn load_skill(
    catalog: &Catalog,
    key: &str,
    rate: u32,
    mut skill: Skill,
    mut timing: CastTiming,
) -> io::Result<SkillSlot> {
    use crate::combat::{EffectChain, Recipient, SkillEffect};
    let Resource::Ability {
        damage,
        cooldown,
        windup,
        recovery,
        delivery,
        range,
        cost,
        effect,
        effects,
        ..
    } = resolve(catalog, key, "ability")?
    else {
        return Err(io::Error::other("Invalid ability"));
    };
    skill.kind = SkillKind::Damage;
    skill.strength = *damage;
    skill.cooldown = cooldown.ticks(rate);
    if let Some(n) = range {
        skill.range = *n;
    }
    if let Some(n) = cost {
        skill.cost = *n;
    }
    timing.windup = windup.ticks(rate);
    timing.recovery = recovery.unwrap_or(Millis(240)).ticks(rate);
    let mut chain = EffectChain::default();
    for name in effect_keys(effect, effects) {
        let Resource::Effect {
            duration,
            power,
            operation,
            recipient,
        } = resolve(catalog, name, "effect")?
        else {
            return Err(io::Error::other("Invalid effect"));
        };
        let duration = duration.ticks(rate).max(1);
        let strength =
            u32::try_from(*power).map_err(|_| io::Error::other("Invalid effect power"))?;
        if duration > 60_000 || !(1..=100_000).contains(&strength) {
            return Err(io::Error::other(format!("Invalid effect {name}")));
        }
        if chain.effects.is_empty() {
            skill.duration = duration;
        }
        chain.effects.push(SkillEffect {
            kind: match operation {
                EffectKind::Empower => SkillKind::Empower,
                EffectKind::Shield => SkillKind::Shield,
                EffectKind::Heal => SkillKind::Heal,
                EffectKind::Damage => SkillKind::Damage,
            },
            recipient: match recipient {
                EffectTarget::Caster => Recipient::Caster,
                EffectTarget::Target => Recipient::Target,
            },
            duration,
            strength,
            ..Default::default()
        });
    }
    if !(1..=10_000).contains(&skill.strength)
        || skill.cost > 10_000
        || !(1..=10_000).contains(&skill.range)
        || !(1..=60_000).contains(&skill.cooldown)
        || timing.windup > 3_600
        || timing.recovery > 3_600
        || !(1..=60_000).contains(&skill.duration)
        || chain.effects.len() > MAX_EFFECTS
    {
        return Err(io::Error::other(format!(
            "Out-of-range combat definition {key}"
        )));
    }
    let delivery = crate::delivery::Delivery::from_spec(delivery.unwrap_or_default(), rate)?;
    Ok(SkillSlot {
        delivery,
        key: key.into(),
        skill,
        timing,
        chain,
    })
}

fn project_enemy(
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
        abilities,
        behavior,
        loot,
    } = resolve(catalog, key, "enemy")?
    else {
        return Err(io::Error::other("Invalid enemy"));
    };
    let prior = read::<EnemyResource>(data, BINDING)?;
    let mut attributes = read::<Attributes>(data, "Attributes")?;
    if !data.contains_key("Attributes") {
        attributes.power = 0;
        attributes.armor = 0;
    }
    attributes.health = *health;
    let mut local = read::<Skill>(data, "Skill")?;
    if !data.contains_key("Skill") {
        local.cost = 0;
    }
    if prior.owns_effect {
        local.duration = Skill::default().duration;
    }
    let mut attacks = crate::melee::AttackSet::default();
    for (slot, id) in ability_keys(ability, abilities).enumerate() {
        if let Resource::Ability {
            attack: Some(spec), ..
        } = resolve(catalog, id, "ability")?
        {
            attacks
                .tracks
                .push(crate::melee::Strike::from_spec(slot as u32, spec));
        }
    }
    attacks.validate()?;
    let melee = !attacks.tracks.is_empty();
    if melee {
        data.insert("AttackSet".into(), Inspection::collect(&attacks).stored);
    } else if !prior.key.is_empty() {
        data.remove("AttackSet");
    }
    let mut keys = ability_keys(ability, abilities);
    let primary = keys
        .next()
        .ok_or_else(|| io::Error::other("Empty enemy skill set"))?;
    let SkillSlot {
        skill,
        timing,
        chain,
        delivery,
        ..
    } = load_skill(
        catalog,
        primary,
        rate,
        local,
        read::<CastTiming>(data, "CastTiming")?,
    )?;
    if delivery != Default::default() {
        data.insert("Delivery".into(), Inspection::collect(&delivery).stored);
    } else if !prior.key.is_empty() {
        data.remove("Delivery");
    }
    let extra = (!chain.effects.is_empty()).then_some(chain);
    let additional = keys
        .map(|name| {
            load_skill(
                catalog,
                name,
                rate,
                Skill {
                    cost: 0,
                    ..Default::default()
                },
                CastTiming::default(),
            )
        })
        .collect::<io::Result<Vec<_>>>()?;
    let was_automatic = read::<SkillSet>(data, "SkillSet")?.automatic;
    if !additional.is_empty() || behavior.is_some() || melee {
        let set = SkillSet {
            primary: primary.into(),
            automatic: behavior.is_some(),
            additional,
        };
        if attacks
            .tracks
            .iter()
            .any(|track| !track.combo_next.is_empty() && set.slot(&track.combo_next).is_none())
        {
            return Err(io::Error::other(
                "Combo target missing from actor skill set",
            ));
        }
        if !set.valid() {
            return Err(io::Error::other("Invalid skill set"));
        }
        data.insert("SkillSet".into(), Inspection::collect(&set).stored);
        data.entry("AbilityControl".into())
            .or_insert_with(|| Inspection::collect(&AbilityControl::default()).stored);
    } else if !prior.key.is_empty() && data.contains_key("SkillSet") {
        data.remove("SkillSet");
        data.remove("AbilityControl");
    }
    if let Some(name) = behavior {
        let Resource::Behavior {
            team,
            sight,
            leash,
            speed,
            navigate,
        } = resolve(catalog, name, "behavior")?
        else {
            return Err(io::Error::other("Invalid behavior"));
        };
        if *navigate {
            data.insert(
                "Pursuit".into(),
                Inspection::collect(&crate::pursuit::Pursuit::default()).stored,
            );
        } else if was_automatic {
            data.remove("Pursuit");
        }
        let mut brain = read::<Brain>(data, "Brain")?;
        brain.speed = *speed;
        let eyes = Perception {
            sight: *sight,
            leash: *leash,
        };
        if !eyes.valid() || !(1..=24).contains(speed) || *team == 0 {
            return Err(io::Error::other("Invalid guard behavior"));
        }
        data.insert("Brain".into(), Inspection::collect(&brain).stored);
        data.insert("Perception".into(), Inspection::collect(&eyes).stored);
        data.insert(
            "Faction".into(),
            Inspection::collect(&Faction { team: *team }).stored,
        );
    } else if was_automatic {
        for name in ["Brain", "Perception", "Faction", "Pursuit"] {
            data.remove(name);
        }
    }
    if attributes.health > 100_000 || attributes.health == 0 {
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
            overrides: Vec::new(),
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
        project_with_overrides(resources, &id, rate, &mut data)?;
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
