//! Local actor membership, independent of camera residency. A sublevel is
//! materialized into the parent map and can be refreshed with stable IDs.
use super::{Scene, WorldMap, absolute, invalid, relative};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Registry;

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataLayer {
    pub members: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mapping: BTreeMap<u32, u32>,
    #[serde(default)]
    pub offset: [i64; 2],
    /// Parent-space placement at the last import. A later authored move is
    /// an offset from this baseline, including in a nested source.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    origins: BTreeMap<u32, [u32; 2]>,
    /// Local positions in the imported scene, independent of map pins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    spatial_origins: BTreeMap<u32, super::InstanceOffset>,
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= 48
        && !name.chars().any(char::is_control)
}
impl Scene {
    /// Project per-object metadata into a partial document. The page
    /// journal only writes rows and never replaces full-scene metadata.
    pub(crate) fn retain_resident(&mut self, ids: &BTreeSet<u32>) {
        self.generated
            .retain(|_, item| ids.contains(&item.point.id));
        self.material_calls.retain(|id, _| ids.contains(id));
        self.instances
            .retain(|i| i.members.iter().any(|id| ids.contains(id)));
        for layer in self.layers.values_mut() {
            layer.members.retain(|id| ids.contains(id));
            layer.mapping.retain(|_, id| ids.contains(id));
            layer.origins.retain(|id, _| ids.contains(id));
            layer.spatial_origins.retain(|id, _| ids.contains(id));
        }
        if self
            .cinematic
            .as_ref()
            .is_some_and(|c| c.validate(|id| ids.contains(&id)).is_err())
        {
            self.cinematic = None;
        }
    }
    pub(crate) fn forget_layer_member(&mut self, id: u32) {
        for layer in self.layers.values_mut() {
            if layer.members.remove(&id) {
                layer.origins.remove(&id);
                layer.spatial_origins.remove(&id);
                layer.mapping.retain(|_, v| *v != id);
            }
        }
    }
    pub(super) fn validate_layers(&self, map: &WorldMap) -> io::Result<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let ids = map.objects.iter().map(|o| o.id).collect::<BTreeSet<_>>();
        let mut sourced = BTreeSet::new();
        if self.layers.len() > 64 {
            return Err(invalid("Up to 64 data layers"));
        }
        for (name, l) in &self.layers {
            if !valid_name(name) || !l.members.is_subset(&ids) {
                return Err(invalid("Invalid data layer name or object"));
            }
            if !l.origins.keys().all(|i| l.members.contains(i))
                || !l
                    .spatial_origins
                    .keys()
                    .all(|i| l.members.contains(i) && !l.origins.contains_key(i))
                || (l.source.is_empty() && (!l.origins.is_empty() || !l.spatial_origins.is_empty()))
            {
                return Err(invalid("Invalid sublevel origin"));
            }
            if !l.source.is_empty() {
                if !valid_name(&l.source)
                    || l.mapping.len() != l.members.len()
                    || l.mapping.values().copied().collect::<BTreeSet<_>>() != l.members
                    || l.members.iter().any(|v| !sourced.insert(*v))
                {
                    return Err(invalid("Incomplete or duplicate sublevel mapping"));
                }
            } else if !l.mapping.is_empty() {
                return Err(invalid("Standalone data layers cannot reference sublevels"));
            }
        }
        Ok(())
    }
}
impl WorldMap {
    /// Import placements, reflected component data, names and hierarchy.
    /// Terrain, world settings, prefab definitions and cinematics remain local.
    pub fn compose_sublevel(
        &mut self,
        layer: &str,
        source: &str,
        other: &WorldMap,
        offset: [i64; 2],
        reg: &Registry,
    ) -> io::Result<()> {
        self.validate()?;
        other.validate()?;
        other.validate_references(reg)?;
        if !valid_name(layer) || !valid_name(source) || other.objects.is_empty() {
            return Err(invalid(
                "Enter a valid layer name and select a nonempty source level",
            ));
        }
        let mut next = self.clone();
        let old = next.scene.layers.remove(layer).unwrap_or_default();
        if (!old.members.is_empty() || self.scene.layers.contains_key(layer))
            && old.source != source
        {
            return Err(invalid(
                "A layer with this name already exists, choose another name",
            ));
        }
        let mut link = DataLayer {
            source: source.into(),
            offset,
            ..Default::default()
        };
        let mut targets = Vec::new();
        let mut originals = Vec::new();
        for p in &other.objects {
            let local = other.transform3d(p.id)?;
            let at = if local.is_some() {
                [0, 0]
            } else {
                absolute(p.at, offset)?
            };
            let id = if let Some(&id) = old.mapping.get(&p.id) {
                let existing = next
                    .get_mut(id)
                    .ok_or_else(|| invalid("Sublevel object removed"))?;
                existing.at = if let Some(base) = old.origins.get(&id) {
                    absolute(
                        at,
                        std::array::from_fn(|i| i64::from(existing.at[i]) - i64::from(base[i])),
                    )?
                } else {
                    at
                };
                existing.kind = p.kind.clone();
                id
            } else {
                next.place(&p.kind, at)?
            };
            targets.push(id);
            originals.push(p.id);
            link.members.insert(id);
            link.mapping.insert(p.id, id);
            if let Some(mut pose) = local {
                if other.scene.parent_id(p.id).is_none() {
                    let world = other.world_pose(p.id)?.origin();
                    pose.x = world.x + offset[0] as f64 / self.scene_units().2;
                    pose.y = world.y;
                    pose.z = world.z + offset[1] as f64 / self.scene_units().2;
                }
                link.spatial_origins.insert(
                    id,
                    super::InstanceOffset::try_from([pose.x, pose.y, pose.z])?,
                );
            } else {
                link.origins.insert(id, at);
            }
        }
        for &id in old.members.difference(&link.members) {
            next.remove(id);
        }
        for p in &other.objects {
            let id = link.mapping[&p.id];
            let mut part = relative(&other.scene, p, [0, 0]);
            part.link(&originals, reg)?;
            let mut data = part.resolved(&targets);
            if let Some(origin) = link.spatial_origins.get(&id) {
                let mut pose = other
                    .transform3d(p.id)?
                    .ok_or_else(|| invalid("Missing source transform"))?;
                [pose.x, pose.y, pose.z] = origin.0;
                if let Some(base) = old.spatial_origins.get(&id)
                    && let Some(current) = self.transform3d(id)?
                {
                    pose.x += current.x - base.0[0];
                    pose.y += current.y - base.0[1];
                    pose.z += current.z - base.0[2];
                }
                data.insert(crate::scene::TRANSFORM.into(), pose.fields()?);
            }
            next.scene.assign(id, data);
            // Material node IDs are local to their graph. Only the owning
            // actor changes on import, so the call mapping remains valid.
            if let Some(calls) = other.scene.material_calls.get(&p.id) {
                next.scene.material_calls.insert(id, calls.clone());
            } else {
                next.scene.material_calls.remove(&id);
            }
            next.set_label(id, other.label(p.id).unwrap_or(""))?;
            next.scene.parents.remove(&id);
            if let Some(parent) = other.scene.parent_id(p.id) {
                let new = link
                    .mapping
                    .get(&parent)
                    .ok_or_else(|| invalid("Missing sublevel parent"))?;
                next.scene.parents.insert(id, *new);
            }
        }
        next.scene.layers.insert(layer.into(), link);
        next.sync_anchors()?;
        next.validate()?;
        next.validate_references(reg)?;
        next.to_scene()?;
        *self = next;
        Ok(())
    }
}
#[test]
fn sublevel_reuses_ids_and_rejects_invalid_offsets() -> io::Result<()> {
    let mut parent = WorldMap::new([8, 8], [32, 32])?;
    parent.place("origin", [9, 8])?;
    let mut child = WorldMap::new([8, 8], [32, 32])?;
    let a = child.place("oak", [10, 20])?;
    let b = child.place("leaves", [14, 20])?;
    child.reparent(b, Some(a))?;
    let reg = Registry::default();
    parent.compose_sublevel("forest", "sub", &child, [3, 2], &reg)?;
    let id = parent.scene.layers["forest"].mapping[&a];
    assert_ne!(a, id);
    assert_eq!(
        parent
            .scene
            .parent_id(parent.scene.layers["forest"].mapping[&b]),
        Some(id)
    );
    parent.compose_sublevel("forest", "sub", &child, [7, 2], &reg)?;
    assert_eq!(parent.scene.layers["forest"].mapping[&a], id);
    let before = parent.clone();
    assert!(
        parent
            .compose_sublevel("forest", "sub", &child, [-500, 0], &reg)
            .is_err()
    );
    assert_eq!(parent, before);
    assert_eq!(parent, WorldMap::from_tiled(&parent.to_tiled()?)?);
    Ok(())
}

impl DataLayer {
    pub fn new(ids: impl IntoIterator<Item = u32>) -> Self {
        Self {
            members: ids.into_iter().collect(),
            ..Default::default()
        }
    }
}

impl DataLayer {
    pub fn moved(&self, map: &WorldMap) -> usize {
        map.objects
            .iter()
            .filter(|p| {
                self.origins.get(&p.id).is_some_and(|pos| *pos != p.at)
                    || self.spatial_origins.get(&p.id).is_some_and(|origin| {
                        map.transform3d(p.id)
                            .ok()
                            .flatten()
                            .is_none_or(|pose| [pose.x, pose.y, pose.z] != origin.0)
                    })
            })
            .count()
    }
    pub fn reset_positions(&self, map: &mut WorldMap) -> io::Result<()> {
        let mut changes = Vec::new();
        for (&id, origin) in &self.spatial_origins {
            let mut pose = map
                .transform3d(id)?
                .ok_or_else(|| invalid("Missing sublevel transform"))?;
            [pose.x, pose.y, pose.z] = origin.0;
            changes.push((id, pose));
        }
        map.set_transforms3d(&changes)?;
        for (&id, &at) in &self.origins {
            map.get_mut(id)
                .ok_or_else(|| invalid("Sublevel object deleted"))?
                .at = at;
        }
        Ok(())
    }
}

impl WorldMap {
    /// Resolve a whole dependency chain into independent candidates in
    /// leaf-to-root order. No original map is touched on a failed refresh.
    pub fn resolve_sublevels<'a>(
        root: &str,
        lookup: impl Fn(&str) -> Option<&'a WorldMap>,
        reg: &Registry,
    ) -> io::Result<Vec<(String, WorldMap)>> {
        let mut stack = vec![(root.to_owned(), false)];
        let mut active = BTreeSet::new();
        let mut ready = BTreeMap::<String, usize>::new();
        let mut result: Vec<(String, WorldMap)> = Vec::new();
        while let Some((key, leaving)) = stack.pop() {
            if ready.contains_key(&key) {
                continue;
            }
            let map = lookup(&key)
                .ok_or_else(|| invalid(&format!("Sublevel source not found · {key}")))?;
            if !leaving {
                if !active.insert(key.clone()) {
                    return Err(invalid(&format!("Cyclic sublevel reference · {key}")));
                }
                if ready.len() + active.len() > crate::scenes::MAX_SCENES {
                    return Err(invalid("Sublevel dependencies exceed the scene limit"));
                }
                stack.push((key, true));
                for l in map.scene.layers.values().filter(|l| !l.source.is_empty()) {
                    stack.push((l.source.clone(), false));
                }
            } else {
                let mut draft = map.clone();
                for (name, l) in map
                    .scene
                    .layers
                    .iter()
                    .filter(|(_, l)| !l.source.is_empty())
                {
                    let idx = ready
                        .get(&l.source)
                        .ok_or_else(|| invalid("Missing resolved sublevel"))?;
                    draft.compose_sublevel(name, &l.source, &result[*idx].1, l.offset, reg)?;
                }
                active.remove(&key);
                ready.insert(key.clone(), result.len());
                result.push((key, draft));
            }
        }
        Ok(result)
    }
}

#[test]
fn nested_refresh_preserves_local_moves_and_rejects_cycles() -> io::Result<()> {
    let reg = Registry::default();
    let mut leaf = WorldMap::new([16, 16], [32, 32])?;
    leaf.place("actor", [30, 40])?;
    let mut child = WorldMap::new([16, 16], [32, 32])?;
    child.compose_sublevel("inner", "leaf", &leaf, [5, 6], &reg)?;
    child.objects[0].at[0] += 7;
    let mut root = WorldMap::new([16, 16], [32, 32])?;
    root.compose_sublevel("mid", "child", &child, [100, 10], &reg)?;
    let id = root.objects[0].id;
    root.objects[0].at[1] += 3;
    leaf.objects[0].at = [33, 41];
    let mut maps = BTreeMap::from([("root", root), ("leaf", leaf), ("child", child)]);
    let out = WorldMap::resolve_sublevels("root", |k| maps.get(k), &reg)?;
    assert_eq!(out[2].1.objects[0].at, [145, 60]);
    assert_eq!(out[2].1.objects[0].id, id);
    assert_eq!(out[2].1.scene.layers["mid"].moved(&out[2].1), 1);
    let before = maps["root"].clone();
    maps.get_mut("leaf")
        .unwrap()
        .compose_sublevel("cycle", "root", &before, [0, 0], &reg)?;
    assert!(WorldMap::resolve_sublevels("root", |k| maps.get(k), &reg).is_err());
    assert_eq!(maps["root"], before);
    Ok(())
}
