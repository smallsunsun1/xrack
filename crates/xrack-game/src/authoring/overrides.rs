//! Selective prefab operations. Compare against resolved defaults, including
//! local entity IDs. Publishing one property cannot publish a sibling edit.
use super::{WorldMap, absolute, invalid, relative};
use std::{collections::BTreeSet, io};
use xrack_ecs::Registry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverrideKey {
    OffsetX,
    OffsetZ,
    Kind,
    Component(String),
    Field { component: String, field: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefabOverride {
    pub member: u32,
    pub key: OverrideKey,
    pub inherited: String,
    pub local: String,
}
impl WorldMap {
    /// Return the differences for every member of the selected instance.
    /// Structural changes (array length, variant, added/removed components)
    /// are indivisible so a restore cannot leave an invalid record shape.
    pub fn prefab_overrides(&self, id: u32) -> io::Result<Vec<PrefabOverride>> {
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let prefab = self
            .scene
            .prefabs
            .get(group.prefab)
            .ok_or_else(|| invalid("missing prefab"))?;
        let mut rows = vec![];
        let points: std::collections::BTreeMap<_, _> =
            self.objects.iter().map(|p| (p.id, p)).collect();
        for (&member, part) in group.members.iter().zip(&prefab.parts) {
            let point = points
                .get(&member)
                .ok_or_else(|| invalid("missing member"))?;
            let local = relative(&self.scene, point, group.origin);
            let base = part.resolved(&group.members);
            let mut add = |key, inherited: String, local: String| {
                rows.push(PrefabOverride {
                    member,
                    key,
                    inherited,
                    local,
                });
            };
            for (i, key) in [OverrideKey::OffsetX, OverrideKey::OffsetZ]
                .into_iter()
                .enumerate()
            {
                if !local.components.contains_key(crate::scene::TRANSFORM)
                    && local.offset[i] != part.offset[i]
                {
                    add(key, part.offset[i].to_string(), local.offset[i].to_string());
                }
            }
            if local.kind != part.kind {
                add(OverrideKey::Kind, part.kind.clone(), local.kind);
            }
            for name in base
                .keys()
                .chain(local.components.keys())
                .collect::<BTreeSet<_>>()
            {
                let before = base.get(name);
                let after = local.components.get(name);
                if before == after {
                    continue;
                }
                if let (Some(a), Some(b)) = (before, after)
                    && a.keys().eq(b.keys())
                    && !a
                        .iter()
                        .any(|(k, v)| (k == "$version" || k.ends_with(".len")) && b[k] != *v)
                {
                    for (key, value) in a {
                        if value != &b[key] {
                            add(
                                OverrideKey::Field {
                                    component: name.clone(),
                                    field: key.clone(),
                                },
                                value.clone(),
                                b[key].clone(),
                            );
                        }
                    }
                } else {
                    let show = |fields: Option<&xrack_ecs::Fields>| -> io::Result<String> {
                        fields
                            .map(|f| serde_json::to_string(f).map_err(io::Error::other))
                            .transpose()
                            .map(|v| v.unwrap_or_default())
                    };
                    add(
                        OverrideKey::Component(name.clone()),
                        show(before)?,
                        show(after)?,
                    );
                }
            }
        }
        Ok(rows)
    }

    /// Reject stale diffs and publish the complete validated result at once.
    pub fn resolve_override(
        &mut self,
        row: &PrefabOverride,
        promote: bool,
        registry: &Registry,
    ) -> io::Result<()> {
        self.validate()?;
        let id = row.member;
        if !self.prefab_overrides(id)?.contains(row) {
            return Err(invalid("prefab override changed"));
        }
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let index = group.prefab;
        let slot = group
            .members
            .iter()
            .position(|k| *k == id)
            .ok_or_else(|| invalid("missing member"))?;
        let mut parts = self.scene.prefabs[index].parts.clone();
        let mut inherited = parts[slot].clone();
        inherited.components = inherited.resolved(&group.members);
        let point = self
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("missing point"))?;
        let mut local = relative(&self.scene, point, group.origin);
        let (dst, src) = if promote {
            (&mut inherited, &local)
        } else {
            (&mut local, &inherited)
        };
        match &row.key {
            OverrideKey::OffsetX => dst.offset[0] = src.offset[0],
            OverrideKey::OffsetZ => dst.offset[1] = src.offset[1],
            OverrideKey::Kind => dst.kind.clone_from(&src.kind),
            OverrideKey::Component(name) => {
                if let Some(data) = src.components.get(name) {
                    dst.components.insert(name.clone(), data.clone());
                } else {
                    dst.components.remove(name);
                }
            }
            OverrideKey::Field { component, field } => {
                let value = src
                    .components
                    .get(component)
                    .and_then(|d| d.get(field))
                    .ok_or_else(|| invalid("missing field"))?;
                let fields = dst
                    .components
                    .get_mut(component)
                    .ok_or_else(|| invalid("missing component"))?;
                fields.insert(field.clone(), value.clone());
            }
        }
        let mut draft = self.clone();
        if promote {
            inherited.link(&group.members, registry)?;
            parts[slot] = inherited;
            draft.replace_defaults(index, parts)?;
        } else {
            let p = draft.get_mut(id).ok_or_else(|| invalid("missing member"))?;
            if !local.components.contains_key(crate::scene::TRANSFORM) {
                p.at = absolute(group.origin, local.offset)?;
            }
            p.kind = local.kind;
            draft.scene.assign(id, local.components);
        }
        draft.sync_anchors()?;
        draft.validate()?;
        draft.validate_references(registry)?;
        // Check dependencies on every affected copy, including those with
        // component removals of their own.
        for g in draft.scene.instances.iter().filter(|g| g.prefab == index) {
            let data = draft.scene.components(g.members[slot]);
            if let Some(data) = data {
                for name in data.keys() {
                    if registry
                        .dependencies(name)
                        .is_some_and(|deps| deps.iter().any(|d| !data.contains_key(d)))
                    {
                        return Err(invalid("required component missing"));
                    }
                }
            }
        }
        *self = draft;
        Ok(())
    }
}
