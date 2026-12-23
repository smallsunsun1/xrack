//! A scene-local named blueprint is stored with every instance. The map
//! remains self-contained on export and if a prefab is copied to a new map.
use super::{ActorSource, NAME, Projection, Studio, fields, invalid, ports};
use crate::desktop::play;
use std::{collections::BTreeMap, io};
use xrack_ecs::Registry;
use xrack_game::map::WorldMap;

fn members(map: &WorldMap) -> impl Iterator<Item = (u32, ActorSource)> + '_ {
    map.objects.iter().filter_map(|p| {
        let actor = play::read::<ActorSource>(map, p.id, NAME)?;
        (!actor.shared.is_empty()).then_some((p.id, actor))
    })
}
pub(super) fn publish(ui: &mut Studio, map: &WorldMap, current: &str) {
    let mut groups = BTreeMap::new();
    for (id, asset) in members(map) {
        let entry = groups.entry(asset.shared).or_insert((id, 0));
        entry.1 += 1;
    }
    ui.set_xr_shared(current.into());
    ui.set_xr_library(
        groups
            .into_iter()
            .enumerate()
            .map(|(slot, (name, (id, count)))| crate::studio_ui::LogicEntry {
                slot: slot as i64,
                object: id.into(),
                count,
                chosen: name == current,
                name,
            })
            .collect(),
    );
}
pub(super) fn named(map: &WorldMap, name: &str) -> io::Result<String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 40
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(invalid(
            "Use 1–40 letters, digits, underscores or hyphens for the component name.",
        ));
    }
    if members(map).any(|(_, a)| a.shared == name) {
        return Err(invalid("Component name already used"));
    }
    Ok(name.to_string())
}

pub(super) fn instance(map: &WorldMap, ui: &Studio, key: u32) -> io::Result<ActorSource> {
    let actor = play::read::<ActorSource>(map, key, NAME)
        .ok_or_else(|| invalid("Shared component removed"))?;
    if actor.shared.is_empty()
        || !ui
            .get_xr_library()
            .iter()
            .any(|r| r.object == i64::from(key) && r.name == actor.shared)
    {
        return Err(invalid("Component list changed. Select again"));
    }
    Ok(actor)
}

pub(super) fn targets(map: &WorldMap, id: u32, shared: &str) -> Vec<u32> {
    if shared.is_empty() {
        return vec![id];
    }
    members(map)
        .filter_map(|(n, a)| (a.shared == shared && n != id).then_some(n))
        .chain([id])
        .collect()
}

pub(super) fn check_member(
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    doc: &Projection,
) -> io::Result<()> {
    if !doc.requests.is_empty() {
        fields::validate(
            &doc.requests,
            &fields::catalog_for(reg, map, id, None, &doc.requests)?,
        )?;
    }
    if let Some(inputs) =
        crate::play::read::<crate::logic::host::ActorInputs>(map, id, "ActorInputs")
    {
        crate::logic::host::validate_inputs(doc, reg, &inputs)?;
    }
    ports::validate(doc, reg, map, id)
}
