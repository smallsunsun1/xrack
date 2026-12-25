//! An instance stores its actual editable component fields once. Only fields
//! edited through the inspector carry an inherited value. This makes undo,
//! rebasing and conflict checks work without making a lockfile a runtime input.
use super::catalog::{BINDING, EnemyResource};
use std::io;
use xrack_ecs::{ComponentData, Fields, Inspection, Reflect};

#[derive(Default, Clone, Reflect)]
pub struct InheritedField {
    pub component: String,
    pub path: String,
    pub inherited: String,
}

fn owned(binding: &EnemyResource, name: &str) -> bool {
    match name {
        "Attributes" | "Delivery" | "Skill" | "CastTiming" | "Perception" | "Faction" | "Brain"
        | "SkillSet" => true,
        "LootTable" => binding.owns_loot,
        "EffectChain" => binding.owns_effect,
        _ => false,
    }
}

fn marker(data: &ComponentData) -> io::Result<EnemyResource> {
    let stored = data
        .get(BINDING)
        .ok_or_else(|| io::Error::other("Missing enemy binding"))?;
    EnemyResource::from_fields(stored).map_err(io::Error::other)
}

fn store(data: &mut ComponentData, binding: &EnemyResource) {
    data.insert(BINDING.into(), Inspection::collect(binding).stored);
}

/// Called only for authored edits, never for transient runtime writes.
pub fn edit(data: &mut ComponentData, component: &str, next: Fields) -> io::Result<()> {
    if data.contains_key(BINDING) && component != BINDING {
        let mut binding = marker(data)?;
        if owned(&binding, component) {
            let fields = data
                .get(component)
                .ok_or_else(|| io::Error::other("Missing bound component"))?;
            if !fields.keys().eq(next.keys()) {
                return Err(io::Error::other(
                    "Change the structure of a bound component in the kit",
                ));
            }
            for (path, inherited) in fields {
                if next.get(path) != Some(inherited)
                    && !binding
                        .overrides
                        .iter()
                        .any(|v| v.component == component && v.path == *path)
                {
                    binding.overrides.push(InheritedField {
                        component: component.into(),
                        path: path.clone(),
                        inherited: inherited.clone(),
                    });
                }
            }
            store(data, &binding);
        }
    }
    data.insert(component.into(), next);
    Ok(())
}

pub fn inherited<'a>(binding: &'a EnemyResource, component: &str, path: &str) -> Option<&'a str> {
    binding
        .overrides
        .iter()
        .find(|v| v.component == component && v.path == path)
        .map(|v| v.inherited.as_str())
}

pub fn reset(data: &mut ComponentData, component: &str, path: &str) -> io::Result<()> {
    let mut binding = marker(data)?;
    let index = binding
        .overrides
        .iter()
        .position(|v| v.component == component && v.path == path)
        .ok_or_else(|| io::Error::other(format!("No override for {component}.{path}")))?;
    let field = binding.overrides.remove(index);
    *slot(data, &binding, component, path)? = field.inherited;
    store(data, &binding);
    Ok(())
}

fn slot<'a>(
    data: &'a mut ComponentData,
    binding: &EnemyResource,
    component: &str,
    path: &str,
) -> io::Result<&'a mut String> {
    data.get_mut(component)
        .filter(|_| owned(binding, component))
        .and_then(|fields| fields.get_mut(path))
        .ok_or_else(|| io::Error::other(format!("Missing override target {component}.{path}")))
}

/// A skill override belongs to a resource key, even after an author changes
/// its position in the priority list.
#[derive(Default)]
pub struct InstanceEdits {
    fields: ComponentData,
    slots: Vec<String>,
}
impl InstanceEdits {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}
fn slot_keys(data: &ComponentData) -> io::Result<Vec<String>> {
    let Some(fields) = data.get("SkillSet") else {
        return Ok(Vec::new());
    };
    let set = crate::abilities::SkillSet::from_fields(fields).map_err(io::Error::other)?;
    Ok(std::iter::once(set.primary)
        .chain(set.additional.into_iter().map(|slot| slot.key))
        .collect())
}

fn skill_path<'a>(
    component: &str,
    path: &'a str,
) -> Option<(usize, &'static str, &'static str, &'a str)> {
    let (slot, part, field) = match component {
        "Skill" => (0, "skill", path),
        "CastTiming" => (0, "timing", path),
        "EffectChain" => (0, "chain", path),
        "Delivery" => (0, "delivery", path),
        "SkillSet" => {
            let (index, rest) = path.strip_prefix("additional[")?.split_once("].")?;
            let (part, field) = rest.split_once('.')?;
            (index.parse::<usize>().ok()?.checked_add(1)?, part, field)
        }
        _ => return None,
    };
    let (name, key) = match part {
        "skill" => ("Skill", "skill"),
        "timing" => ("CastTiming", "timing"),
        "chain" => ("EffectChain", "chain"),
        "delivery" => ("Delivery", "delivery"),
        _ => return None,
    };
    Some((slot, name, key, field))
}

/// Separate local values before replacing the inherited data. Callers operate
/// on a private candidate and discard it on any error.
pub fn strip(data: &mut ComponentData) -> io::Result<InstanceEdits> {
    let mut values = InstanceEdits::default();
    if !data.contains_key(BINDING) {
        return Ok(values);
    }
    let mut binding = marker(data)?;
    if binding.overrides.is_empty() {
        return Ok(values);
    }
    values.slots = slot_keys(data)?;
    for field in std::mem::take(&mut binding.overrides) {
        let value = std::mem::replace(
            slot(data, &binding, &field.component, &field.path)?,
            field.inherited,
        );
        if values
            .fields
            .entry(field.component)
            .or_default()
            .insert(field.path, value)
            .is_some()
        {
            return Err(io::Error::other("Duplicate instance override"));
        }
    }
    store(data, &binding);
    Ok(values)
}

/// Preserve explicit overrides even if a later default equals the local value.
pub fn reapply(data: &mut ComponentData, values: InstanceEdits) -> io::Result<()> {
    if values.is_empty() {
        return Ok(());
    }
    let mut binding = marker(data)?;
    let new = slot_keys(data)?;
    for (name, fields) in values.fields {
        for (path, value) in fields {
            let (component, path) = if !values.slots.is_empty()
                && values.slots != new
                && let Some((slot, base, part, field)) = skill_path(&name, &path)
            {
                let old = values
                    .slots
                    .get(slot)
                    .ok_or_else(|| io::Error::other("Invalid skill override index"))?;
                let index = new.iter().position(|key| key == old).ok_or_else(|| {
                    io::Error::other(format!("Overridden skill {old} was removed"))
                })?;
                if index == 0 {
                    (base.to_owned(), field.to_owned())
                } else {
                    (
                        "SkillSet".to_owned(),
                        format!("additional[{}].{part}.{field}", index - 1),
                    )
                }
            } else {
                (name.clone(), path)
            };
            let inherited = std::mem::replace(slot(data, &binding, &component, &path)?, value);
            binding.overrides.push(InheritedField {
                component,
                path,
                inherited,
            });
        }
    }
    store(data, &binding);
    Ok(())
}

#[test]
fn overrides_follow_an_instance_across_rebalance_and_can_be_reset() -> io::Result<()> {
    use super::catalog::{Catalog, Resource, materialize_enemy};
    let mut resources: Catalog = serde_json::from_str(
        r#"{
        "strike":{"kind":"ability","damage":4,"cooldown":"550ms"},
        "guard":{"kind":"enemy","health":96,"ability":"strike"}
    }"#,
    )?;
    let mut data = ComponentData::new();
    materialize_enemy(&resources, "guard", 50, &mut data)?;
    let mut fields = data["Attributes"].clone();
    fields.insert("health".into(), "120".into());
    edit(&mut data, "Attributes", fields)?;
    if let Resource::Enemy { health, .. } = resources.get_mut("guard").unwrap() {
        *health = 85;
    }
    if let Resource::Ability { damage, .. } = resources.get_mut("strike").unwrap() {
        *damage = 18;
    }
    materialize_enemy(&resources, "guard", 50, &mut data)?;
    assert_eq!(data["Attributes"]["health"], "120");
    assert_eq!(data["Skill"]["strength"], "18");
    let once = data.clone();
    materialize_enemy(&resources, "guard", 50, &mut data)?;
    assert_eq!(data, once);
    reset(&mut data, "Attributes", "health")?;
    assert_eq!(data["Attributes"]["health"], "85");
    assert!(reset(&mut data, "Attributes", "health").is_err());
    Ok(())
}

#[test]
fn reordered_skill_override_follows_its_key_and_missing_key_rejects_the_upgrade() -> io::Result<()>
{
    use super::catalog::{Catalog, Resource, materialize_enemy};
    let mut resources: Catalog = serde_json::from_str(
        r#"{
        "slash":{"kind":"ability","damage":9,"cooldown":"250ms"},
        "bash":{"kind":"ability","damage":6,"cooldown":"1s"},
        "guard":{"kind":"enemy","health":96,"abilities":["slash","bash"]}
    }"#,
    )?;
    let mut data = ComponentData::new();
    materialize_enemy(&resources, "guard", 50, &mut data)?;
    let mut skills = data["SkillSet"].clone();
    assert_eq!(
        skills
            .insert("additional[0].skill.strength".into(), "23".into())
            .as_deref(),
        Some("6")
    );
    edit(&mut data, "SkillSet", skills)?;
    if let Resource::Enemy { abilities, .. } = resources.get_mut("guard").unwrap() {
        abilities.reverse();
    }
    materialize_enemy(&resources, "guard", 50, &mut data)?;
    assert_eq!(data["Skill"]["strength"], "23");
    assert_eq!(data["SkillSet"]["additional[0].skill.strength"], "9");
    let before = data.clone();
    if let Resource::Enemy { abilities, .. } = resources.get_mut("guard").unwrap() {
        abilities.remove(0);
    }
    assert!(materialize_enemy(&resources, "guard", 50, &mut data).is_err());
    assert_eq!(before, data);
    Ok(())
}
