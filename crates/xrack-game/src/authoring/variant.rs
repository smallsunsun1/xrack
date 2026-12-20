//! Variants store materialized defaults. The parent is always an earlier
//! definition. Inheritance is evaluated when defaults change, never per frame.
use super::{ComponentData, Part, Prefab, WorldMap, invalid, merge_fields, relative};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Registry;

impl Prefab {
    pub fn base(&self) -> Option<usize> {
        self.base
    }
}

impl WorldMap {
    /// Turn this one instance into a variant without detaching sibling copies.
    /// Child templates keep their independent memberships.
    pub fn create_prefab_variant(
        &mut self,
        id: u32,
        name: &str,
        reg: &Registry,
    ) -> io::Result<usize> {
        self.validate()?;
        let name = name.trim();
        if name.is_empty() || name.len() > 128 || self.scene.prefabs.iter().any(|p| p.name == name)
        {
            return Err(invalid("variant name must be nonempty and unique"));
        }
        let pos = self
            .scene
            .instances
            .iter()
            .position(|g| g.members.contains(&id))
            .ok_or_else(|| invalid("missing instance"))?;
        let group = &self.scene.instances[pos];
        let points: BTreeMap<_, _> = self.objects.iter().map(|p| (p.id, p)).collect();
        let mut variant = self.scene.prefabs[group.prefab].clone();
        variant.base = Some(group.prefab);
        variant.name = name.to_owned();
        for (part, member) in variant.parts.iter_mut().zip(&group.members) {
            let mut next = relative(&self.scene, points[member], group.origin);
            next.source_id = part.source_id;
            next.link(&group.members, reg)?;
            *part = next;
        }
        let mut draft = self.clone();
        let index = draft.scene.prefabs.len();
        draft.scene.prefabs.push(variant);
        draft.scene.instances[pos].prefab = index;
        draft.validate()?;
        draft.validate_references(reg)?;
        *self = draft;
        Ok(index)
    }
    /// Restore a variant's inherited defaults while preserving local instance edits.
    pub fn reset_variant(&mut self, index: usize) -> io::Result<()> {
        self.validate()?;
        let parent = self
            .scene
            .prefabs
            .get(index)
            .and_then(Prefab::base)
            .ok_or_else(|| invalid("missing base prefab"))?;
        self.replace_defaults(index, self.scene.prefabs[parent].parts.clone())
    }

    pub(super) fn inherited_changes(
        &self,
        index: usize,
        new: Vec<Part>,
    ) -> BTreeMap<usize, Vec<Part>> {
        let mut replacements = BTreeMap::from([(index, new)]);
        for (key, derived) in self.scene.prefabs.iter().enumerate().skip(index + 1) {
            let Some(parent) = derived.base else { continue };
            let Some(updated) = replacements.get(&parent) else {
                continue;
            };
            let old = &self.scene.prefabs[parent].parts;
            let size = old.len();
            // Compare links by slot, not by the placement IDs of the instances
            // used to capture each template. Never collide with literal IDs.
            let reserved: BTreeSet<u32> = old
                .iter()
                .chain(updated)
                .chain(&derived.parts)
                .flat_map(|part| part.components.values())
                .flat_map(|fields| fields.values())
                .filter_map(|s| s.parse().ok())
                .collect();
            let ids: Vec<_> = (1..=u32::MAX)
                .filter(|id| !reserved.contains(id))
                .take(size)
                .collect();
            let next = derived
                .parts
                .iter()
                .zip(old)
                .zip(updated)
                .map(|((part, before), after)| part.inherit(before, after, &ids))
                .collect();
            replacements.insert(key, next);
        }
        replacements
    }
}
pub(super) fn inherit_fields(
    values: &mut ComponentData,
    previous: &ComponentData,
    promoted: &ComponentData,
) {
    for (name, defaults) in previous {
        let Some(fields) = values.get_mut(name) else {
            continue;
        };
        if let Some(next) = promoted.get(name) {
            merge_fields(fields, defaults, next)
        } else if fields == defaults {
            values.remove(name);
        }
    }
    for (name, fields) in promoted {
        if !previous.contains_key(name) {
            values.entry(name.clone()).or_insert_with(|| fields.clone());
        }
    }
}
impl Part {
    fn inherit(&self, old: &Part, new: &Part, slots: &[u32]) -> Self {
        let mut result = self.clone();
        if self.kind == old.kind {
            result.kind.clone_from(&new.kind);
        }
        for i in 0..2 {
            if self.offset[i] == old.offset[i] {
                result.offset[i] = new.offset[i];
            }
        }
        let mut data = self.resolved(slots);
        inherit_fields(&mut data, &old.resolved(slots), &new.resolved(slots));
        result.references.clear();
        for part in [self, new] {
            for (name, path, slot) in &part.references {
                let Some(value) = data.get_mut(name).and_then(|fields| fields.get_mut(path)) else {
                    continue;
                };
                if *value == slots[*slot].to_string() {
                    value.clone_from(&part.components[name][path]);
                    result.references.push((name.clone(), path.clone(), *slot));
                }
            }
        }
        result.components = data;
        result
    }
}
