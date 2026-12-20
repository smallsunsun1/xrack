//! Portable prefab definitions. Local template indices are remapped on
//! export and import. Instance handles and overrides belong to the scene.
use super::{Prefab, WorldMap, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Registry;

pub const MAX_PREFAB_BYTES: usize = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    version: u32,
    templates: Vec<Prefab>,
}

/// Both directions are needed: old-to-new for references, new-to-old
/// for preserving live entity IDs. Slots by themselves are not identities.
struct Relocation {
    previous: Vec<Option<usize>>,
    next: Vec<Option<usize>>,
}
impl Relocation {
    fn between(base: &Prefab, incoming: &Prefab) -> io::Result<Self> {
        let ids = |p: &Prefab| p.parts.iter().map(|m| m.source_id).collect::<Vec<_>>();
        let (a, b) = (ids(base), ids(incoming));
        if a == b {
            let order: Vec<_> = (0..a.len()).map(Some).collect();
            return Ok(Self {
                previous: order.clone(),
                next: order,
            });
        }
        if a.first() != b.first() || a.contains(&0) || b.contains(&0) {
            return Err(invalid(
                "Keep the prefab anchor and stable source identities",
            ));
        }
        Ok(Self {
            previous: b
                .iter()
                .map(|id| a.iter().position(|other| other == id))
                .collect(),
            next: a
                .iter()
                .map(|id| b.iter().position(|other| other == id))
                .collect(),
        })
    }
    fn slot(&self, old: usize) -> io::Result<usize> {
        self.next
            .get(old)
            .copied()
            .flatten()
            .ok_or_else(|| invalid("A removed prefab member still has references"))
    }
    fn align(&self, prior: &Prefab, incoming: &Prefab) -> io::Result<Prefab> {
        let mut aligned = prior.clone();
        for child in &mut aligned.nested {
            child.parent = self.slot(child.parent)?;
        }
        // Local dependencies use scene indices, portable records use library
        // indices. Compare IDs only between two portable versions below.
        aligned.parts.clear();
        for (idx, prev) in self.previous.iter().enumerate() {
            let mut part = if let Some(old) = *prev {
                let mut part = prior
                    .parts
                    .get(old)
                    .ok_or_else(|| invalid("Missing prefab slot"))?
                    .clone();
                for (_, _, slot) in &mut part.references {
                    *slot = self.slot(*slot)?;
                }
                part
            } else {
                incoming.parts[idx].clone()
            };
            part.source_id = incoming.parts[idx].source_id;
            aligned.parts.push(part);
        }
        aligned.links.clone_from(&incoming.links);
        Ok(aligned)
    }
}
impl Prefab {
    fn dependencies(&self) -> impl Iterator<Item = usize> + '_ {
        self.base
            .into_iter()
            .chain(self.nested.iter().map(|child| child.prefab))
    }
    fn relocate(&mut self, indices: &BTreeMap<usize, usize>) -> io::Result<()> {
        let resolve = |i: &mut usize| -> io::Result<()> {
            *i = *indices
                .get(i)
                .ok_or_else(|| invalid("Invalid or recursive prefab dependency"))?;
            Ok(())
        };
        if let Some(index) = &mut self.base {
            resolve(index)?;
        }
        for child in &mut self.nested {
            resolve(&mut child.prefab)?;
        }
        Ok(())
    }
}

impl WorldMap {
    /// Export just the selected definition, variant bases and nested
    /// dependencies. Mesh and material references remain asset keys.
    pub fn export_prefab(&self, index: usize) -> io::Result<Vec<u8>> {
        self.validate()?;
        let mut needed = BTreeSet::new();
        let mut stack = vec![index];
        while let Some(key) = stack.pop() {
            if needed.insert(key) {
                let item = self
                    .scene
                    .prefabs
                    .get(key)
                    .ok_or_else(|| invalid("Unknown prefab"))?;
                stack.extend(item.dependencies());
            }
        }
        let mut indices = BTreeMap::new();
        let mut templates = Vec::with_capacity(needed.len());
        for key in needed {
            let mut template = self.scene.prefabs[key].clone();
            template.relocate(&indices)?;
            indices.insert(key, templates.len());
            templates.push(template);
        }
        let bytes = serde_json::to_vec_pretty(&Library {
            version: 1,
            templates,
        })?;
        if bytes.len() > MAX_PREFAB_BYTES {
            return Err(invalid("Prefab file is too large"));
        }
        Ok(bytes)
    }

    /// An identical dependency can be reused. A conflicting name fails
    /// atomically so no existing instance silently changes its definition.
    pub fn import_prefab(&mut self, bytes: &[u8], registry: &Registry) -> io::Result<usize> {
        if bytes.len() > MAX_PREFAB_BYTES {
            return Err(invalid("Prefab file is too large"));
        }
        let library: Library = serde_json::from_slice(bytes)?;
        let count = library.templates.len();
        if library.version != 1 || !(1..=128).contains(&count) {
            return Err(invalid("Unsupported prefab library"));
        }
        let mut pending = vec![count - 1];
        let mut needed = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if needed.insert(i) {
                let item = library
                    .templates
                    .get(i)
                    .ok_or_else(|| invalid("Unknown prefab dependency"))?;
                pending.extend(item.dependencies());
            }
        }
        if needed.len() != count {
            return Err(invalid("Unreferenced prefab definition"));
        }
        let mut draft = self.clone();
        let mut mapping = BTreeMap::new();
        for (slot, mut item) in library.templates.into_iter().enumerate() {
            item.relocate(&mapping)?;
            for part in &item.parts {
                super::check_data(&part.components)?;
                let mut fields = BTreeSet::new();
                for (name, data) in &part.components {
                    let inspection = registry
                        .inspect_fields(name, Some(data), None)
                        .map_err(io::Error::other)?;
                    for (key, property, value) in inspection.iter() {
                        if property.kind == xrack_ecs::FieldKind::Entity && value != "0" {
                            fields.insert((name.as_str(), key.to_owned()));
                        }
                    }
                }
                for (name, key, _) in &part.references {
                    if !fields.remove(&(name.as_str(), key.clone())) {
                        return Err(invalid("Invalid prefab reference mapping"));
                    }
                }
                if !fields.is_empty() {
                    return Err(invalid(
                        "Prefab references an object outside the definition",
                    ));
                }
            }
            let dest = if let Some(existing) =
                draft.scene.prefabs.iter().position(|p| p.name == item.name)
            {
                if draft.scene.prefabs[existing] != item {
                    return Err(invalid("A different prefab already uses this name"));
                }
                existing
            } else {
                let index = draft.scene.prefabs.len();
                draft.scene.prefabs.push(item);
                index
            };
            mapping.insert(slot, dest);
        }
        draft.validate()?;
        draft.validate_components(registry)?;
        let index = mapping[&(count - 1)];
        *self = draft;
        Ok(index)
    }
}

/// Three-way decisions affect only competing edits to the same default.
/// Instance overrides are preserved by the normal inheritance path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefabResolution {
    Review,
    KeepLocal,
    Incoming,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    root: usize,
    baseline: String,
}
impl super::Scene {
    pub fn prefab_sources(&self) -> impl Iterator<Item = (&str, usize)> {
        self.prefab_sources
            .iter()
            .map(|(name, s)| (name.as_str(), s.root))
    }
    pub(super) fn validate_sources(&self) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        for (path, source) in &self.prefab_sources {
            if path.len() > 512
                || !path.ends_with(".xrprefab")
                || path.contains(['\\', ':'])
                || path.split('/').any(|p| matches!(p, "" | "." | ".."))
                || source.root >= self.prefabs.len()
                || !seen.insert(source.root)
                || source.baseline.len() > MAX_PREFAB_BYTES
            {
                return Err(invalid("Invalid prefab source"));
            }
        }
        Ok(())
    }
}
fn choose<T: Eq + Clone>(
    base: &T,
    local: &T,
    incoming: &T,
    policy: PrefabResolution,
    field: String,
    conflicts: &mut Vec<String>,
) -> T {
    if incoming == base || incoming == local {
        return local.clone();
    }
    if local != base {
        conflicts.push(field);
        if policy != PrefabResolution::Incoming {
            return local.clone();
        }
    }
    incoming.clone()
}
impl WorldMap {
    pub fn link_prefab_source(&mut self, index: usize, path: &str) -> io::Result<()> {
        let baseline = String::from_utf8(self.export_prefab(index)?).map_err(io::Error::other)?;
        if self
            .scene
            .prefab_sources
            .get(path)
            .is_some_and(|s| s.root != index)
        {
            return Err(invalid("Prefab source already linked"));
        }
        let mut next = self.scene.clone();
        next.prefab_sources.insert(
            path.into(),
            Source {
                root: index,
                baseline,
            },
        );
        next.validate_sources()?;
        self.scene = next;
        Ok(())
    }
    pub fn unlink_prefab_source(&mut self, index: usize) -> bool {
        let before = self.scene.prefab_sources.len();
        self.scene.prefab_sources.retain(|_, s| s.root != index);
        before != self.scene.prefab_sources.len()
    }
    /// Reconcile an entire family on the draft before inheriting field changes.
    fn refresh_structure(
        &mut self,
        root: usize,
        base: &Prefab,
        remote: &Prefab,
        order: &Relocation,
    ) -> io::Result<()> {
        let current = &self.scene.prefabs[root];
        let same_slots = |p: &Prefab, q: &Prefab| {
            p.parts
                .iter()
                .map(|m| m.source_id)
                .eq(q.parts.iter().map(|m| m.source_id))
        };
        if same_slots(current, remote) && current.links == remote.links {
            return Ok(());
        }
        if current.base.is_some() || !same_slots(current, base) || current.links != base.links {
            return Err(invalid("Cannot match local prefab structure"));
        }
        let mut family = BTreeSet::from([root]);
        for (i, p) in self.scene.prefabs.iter().enumerate() {
            if p.base.is_some_and(|parent| family.contains(&parent)) {
                family.insert(i);
            }
        }
        let before: BTreeMap<_, _> = base.links.iter().copied().collect();
        let after: BTreeMap<_, _> = remote.links.iter().copied().collect();
        let changed_parent = |old: usize, new: usize| {
            let parent = before.get(&old).map(|&i| base.parts[i].source_id);
            let target = after.get(&new).map(|&i| remote.parts[i].source_id);
            parent != target
        };
        let mut retired = BTreeSet::new();
        for &key in &family {
            let template = &self.scene.prefabs[key];
            for (slot, local) in template.parts.iter().enumerate() {
                if order.next[slot].is_none() && local != &base.parts[slot] {
                    return Err(invalid("A removed prefab member has local defaults"));
                }
            }
        }
        let points: BTreeMap<_, _> = self.objects.iter().map(|p| (p.id, p)).collect();
        for instance in self
            .scene
            .instances
            .iter()
            .filter(|i| family.contains(&i.prefab))
        {
            for (slot, &id) in instance.members.iter().enumerate() {
                if order.next[slot].is_none_or(|new| changed_parent(slot, new))
                    && self.scene.parent_id(id) != before.get(&slot).map(|&p| instance.members[p])
                {
                    return Err(invalid("A prefab member was reparented locally"));
                }
                if order.next[slot].is_none() {
                    let point = points
                        .get(&id)
                        .ok_or_else(|| invalid("Missing prefab member"))?;
                    if self.scene.overridden(point)
                        || self.label(id).is_some()
                        || self.generated_key(id).is_some()
                        || self.scene.material_calls.contains_key(&id)
                        || self
                            .scene
                            .layers
                            .values()
                            .any(|layer| layer.members.contains(&id))
                    {
                        return Err(invalid("Cannot delete a locally edited prefab member"));
                    }
                    retired.insert(id);
                }
            }
        }
        for &key in &family {
            self.scene.prefabs[key] = order.align(&self.scene.prefabs[key], remote)?;
        }
        for n in 0..self.scene.instances.len() {
            let mut instance = self.scene.instances[n].clone();
            if !family.contains(&instance.prefab) {
                continue;
            }
            let old = std::mem::take(&mut instance.members);
            for (i, prev) in order.previous.iter().enumerate() {
                let id = if let Some(slot) = *prev {
                    old[slot]
                } else {
                    let part = &remote.parts[i];
                    let at = if part.components.contains_key(crate::scene::TRANSFORM) {
                        instance.origin
                    } else {
                        super::absolute(instance.origin, part.offset)?
                    };
                    self.place(&part.kind, at)?
                };
                instance.members.push(id);
            }
            for (i, &id) in instance.members.iter().enumerate() {
                if order.previous[i].is_none() {
                    self.scene
                        .assign(id, remote.parts[i].resolved(&instance.members));
                }
                if order.previous[i].is_none_or(|slot| changed_parent(slot, i)) {
                    if let Some(&parent) = after.get(&i) {
                        self.scene.parents.insert(id, instance.members[parent]);
                    } else {
                        self.scene.parents.remove(&id);
                    }
                }
            }
            self.scene.instances[n] = instance;
        }
        if !retired.is_empty() {
            if self
                .scene
                .parents
                .iter()
                .any(|(child, parent)| retired.contains(parent) && !retired.contains(child))
            {
                return Err(invalid(
                    "A removed prefab member still has external children",
                ));
            }
            self.objects.retain(|o| !retired.contains(&o.id));
            self.scene
                .parents
                .retain(|child, _| !retired.contains(child));
            self.scene.components.retain(|id, _| !retired.contains(id));
        }
        self.sync_anchors()?;
        self.validate()
    }
    pub fn refresh_prefab_source(
        &mut self,
        path: &str,
        bytes: &[u8],
        reg: &Registry,
        policy: PrefabResolution,
    ) -> io::Result<Vec<String>> {
        let link = self
            .scene
            .prefab_sources
            .get(path)
            .ok_or_else(|| invalid("Unknown prefab source"))?;
        let mut imported = WorldMap::new(self.tiles, self.tile_size)?;
        let new_index = imported.import_prefab(bytes, reg)?;
        let canonical =
            String::from_utf8(imported.export_prefab(new_index)?).map_err(io::Error::other)?;
        if canonical == link.baseline {
            return Ok(vec![]);
        }
        let Library {
            templates: base, ..
        } = serde_json::from_str(&link.baseline)?;
        let Library {
            templates: local, ..
        } = serde_json::from_slice(&self.export_prefab(link.root)?)?;
        let Library {
            templates: incoming,
            ..
        } = serde_json::from_str(&canonical)?;
        let mut draft = self.clone();
        let mut conflicts = Vec::new();
        if base.len() != local.len() || base.len() != incoming.len() {
            return Err(invalid(
                "Prefab dependency structure changed. Import as a new definition",
            ));
        }
        for ((b, l), r) in base.iter().zip(&local).zip(&incoming) {
            if l.name != b.name
                || r.name != b.name
                || b.base != r.base
                || l.base != b.base
                || l.links != b.links
                || l.nested != b.nested
                || !l
                    .parts
                    .iter()
                    .map(|p| p.source_id)
                    .eq(b.parts.iter().map(|p| p.source_id))
            {
                return Err(invalid("Conflicting prefab structure or dependency"));
            }
            let dest = self
                .scene
                .prefabs
                .iter()
                .position(|p| p.name == b.name)
                .ok_or_else(|| invalid("Missing local definition"))?;
            let order = Relocation::between(b, r)?;
            draft.refresh_structure(dest, b, r, &order)?;
            let b = order.align(b, r)?;
            let mut expected = r.nested.clone();
            expected.sort();
            let mut before = b.nested.clone();
            before.sort();
            if before != expected {
                return Err(invalid("Nested dependencies changed"));
            }
            let l = order.align(l, r)?;
            let mut parts = l.parts.clone();
            for (i, part) in parts.iter_mut().enumerate() {
                let (base, local, remote) = (&b.parts[i], &l.parts[i], &r.parts[i]);
                let prefix = format!("{}[{}]", l.name, i);
                if base.references != local.references || base.references != remote.references {
                    return Err(invalid(
                        "Changed prefab reference topology requires a new definition",
                    ));
                }
                part.kind = choose(
                    &base.kind,
                    &local.kind,
                    &remote.kind,
                    policy,
                    format!("{prefix}.kind"),
                    &mut conflicts,
                );
                part.offset = choose(
                    &base.offset,
                    &local.offset,
                    &remote.offset,
                    policy,
                    format!("{prefix}.offset"),
                    &mut conflicts,
                );
                let keys: BTreeSet<_> = base
                    .components
                    .keys()
                    .chain(local.components.keys())
                    .chain(remote.components.keys())
                    .collect();
                for name in keys {
                    let [old, a, b] = [base, local, remote].map(|p| p.components.get(name));
                    let label = format!("{prefix}.{name}");
                    if let (Some(old), Some(a), Some(b)) = (old, a, b)
                        && old.keys().eq(a.keys())
                        && a.keys().eq(b.keys())
                    {
                        let mut values = a.clone();
                        for (k, v) in &mut values {
                            *v = choose(
                                &old[k],
                                &a[k],
                                &b[k],
                                policy,
                                format!("{label}.{k}"),
                                &mut conflicts,
                            );
                        }
                        part.components.insert(name.clone(), values);
                    } else if let Some(fields) = choose(&old, &a, &b, policy, label, &mut conflicts)
                    {
                        part.components.insert(name.clone(), fields.clone());
                    } else {
                        part.components.remove(name);
                    }
                }
            }
            if parts != draft.scene.prefabs[dest].parts {
                draft.replace_defaults(dest, parts)?;
            }
        }
        if policy == PrefabResolution::Review && !conflicts.is_empty() {
            return Ok(conflicts);
        }
        draft.scene.prefab_sources.insert(
            path.into(),
            Source {
                root: link.root,
                baseline: canonical,
            },
        );
        draft.validate_components(reg)?;
        draft.validate_references(reg)?;
        *self = draft;
        Ok(conflicts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{SceneTransform, TRANSFORM};
    #[test]
    fn middle_insert_delete_and_reorder_keep_overrides_and_ids() -> io::Result<()> {
        let mut registry = Registry::default();
        registry
            .register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let source = |order: &[usize]| -> io::Result<Vec<u8>> {
            let mut m = WorldMap::new_scene()?;
            let root = m.place_3d("base", None, SceneTransform::default())?;
            let mut ids = vec![root];
            for (i, name) in ["lamp", "post", "lever"].iter().enumerate() {
                ids.push(m.place_3d(name, Some(root), SceneTransform::at([i as f64, 1., 0.]))?);
            }
            let members = order.iter().map(|&slot| ids[slot]).collect::<Vec<_>>();
            let index = m.capture_registered("Frame".into(), &members, &registry)?;
            m.export_prefab(index)
        };
        let mut level = WorldMap::new_scene()?;
        let index = level.import_prefab(&source(&[0, 1, 2])?, &registry)?;
        level.link_prefab_source(index, "Frame.xrprefab")?;
        let ids = level.instantiate_3d(index, [10., 0., 0.])?;
        level.set_label(ids[1], "Keep")?;
        level.refresh_prefab_source(
            "Frame.xrprefab",
            &source(&[0, 3, 2, 1])?,
            &registry,
            PrefabResolution::Review,
        )?;
        let reordered = level.scene.parent(ids[0]).unwrap().members().to_vec();
        assert_eq!(&reordered[2..], &[ids[2], ids[1]]);
        level.refresh_prefab_source(
            "Frame.xrprefab",
            &source(&[0, 3, 1])?,
            &registry,
            PrefabResolution::Review,
        )?;
        assert_eq!(
            level.scene.parent(ids[0]).unwrap().members(),
            &[ids[0], reordered[1], ids[1]]
        );
        assert_eq!(level.label(ids[1]), Some("Keep"));
        let snapshot = level.clone();
        assert!(
            level
                .refresh_prefab_source(
                    "Frame.xrprefab",
                    &source(&[0, 3])?,
                    &registry,
                    PrefabResolution::Review
                )
                .is_err()
        );
        assert_eq!(level, snapshot);
        level.validate()
    }
    #[test]
    fn refresh_resizes_variants_reparents_and_protects_overrides() -> io::Result<()> {
        let mut registry = Registry::default();
        registry
            .register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let source = |count: usize, parent: bool| -> io::Result<Vec<u8>> {
            let mut m = WorldMap::new_scene()?;
            let root = m.place_3d("tower", None, SceneTransform::default())?;
            let lamp = m.place_3d(
                "lamp",
                parent.then_some(root),
                SceneTransform::at([4., 0., 0.]),
            )?;
            let mut ids = vec![root, lamp];
            if count == 3 {
                ids.push(m.place_3d("flare", Some(lamp), SceneTransform::at([1., 0., 0.]))?);
            }
            let key = m.capture_registered("Tower".into(), &ids, &registry)?;
            m.export_prefab(key)
        };
        let mut target = WorldMap::new_scene()?;
        let index = target.import_prefab(&source(2, false)?, &registry)?;
        let path = "Tower.xrprefab";
        target.link_prefab_source(index, path)?;
        let a = target.instantiate_3d(index, [20., 0., 0.])?;
        let b = target.instantiate_3d(index, [50., 0., 0.])?;
        target.create_prefab_variant(b[0], "Night", &registry)?;
        target.set_label(b[1], "Custom")?;
        target.refresh_prefab_source(
            path,
            &source(3, true)?,
            &registry,
            PrefabResolution::Review,
        )?;
        let mut leaves = vec![];
        for ids in [&a, &b] {
            let group = target.scene.parent(ids[0]).unwrap();
            assert_eq!(&group.members()[..2], ids);
            let leaf = group.members()[2];
            assert_eq!(target.scene.parent_id(leaf), Some(ids[1]));
            assert_eq!(target.scene.parent_id(ids[1]), Some(ids[0]));
            leaves.push(leaf);
        }
        assert_eq!(target.world_pose(leaves[1])?.origin().x, 55.);
        target.set_label(leaves[1], "Pinned")?;
        let prior = target.clone();
        assert!(
            target
                .refresh_prefab_source(path, &source(2, true)?, &registry, PrefabResolution::Review)
                .is_err()
        );
        assert_eq!(target, prior);
        target.set_label(leaves[1], "")?;
        target.refresh_prefab_source(
            path,
            &source(2, true)?,
            &registry,
            PrefabResolution::Review,
        )?;
        assert_eq!(target.objects.len(), 4);
        assert_eq!(target.label(b[1]), Some("Custom"));
        target.validate()
    }
    #[test]
    fn portable_prefabs_relocate_dependencies_and_reject_partial_imports() -> io::Result<()> {
        let mut registry = Registry::default();
        registry
            .register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let mut scene = WorldMap::new_scene()?;
        let unused = scene.place("unused", [1, 1])?;
        scene.capture_prefab("Unrelated".into(), &[unused])?;
        let root = scene.place_3d("tower", None, SceneTransform::default())?;
        let child = scene.place_3d("light", Some(root), SceneTransform::at([1., 2., 0.]))?;
        scene.capture_registered("Beacon".into(), &[child], &registry)?;
        let index = scene.capture_hierarchy("Tower".into(), root, &registry)?;
        let bytes = scene.export_prefab(index)?;
        assert!(!String::from_utf8_lossy(&bytes).contains("Unrelated"));
        let mut target = WorldMap::new_scene()?;
        let index = target.import_prefab(&bytes, &registry)?;
        assert_eq!(index, 1);
        assert_eq!(target.import_prefab(&bytes, &registry)?, index);
        let ids = target.instantiate_3d(index, [300., 0., 1.])?;
        let leaf = target
            .objects
            .iter()
            .find(|p| p.kind == "light")
            .unwrap()
            .id;
        assert_eq!(target.scene.parent_id(leaf), Some(ids[0]));
        assert_eq!(target.world_pose(leaf)?.origin().x, 301.);
        let before = target.clone();
        let mut bad: serde_json::Value = serde_json::from_slice(&bytes)?;
        bad["templates"][1]["nested"][0]["prefab"] = 1.into();
        assert!(
            target
                .import_prefab(&serde_json::to_vec(&bad)?, &registry)
                .is_err()
        );
        assert_eq!(before, target);
        Ok(())
    }
}
