//! Compact scene metadata stored in a Tiled string property. Object positions
//! remain ordinary points, so moving a child in Tiled creates an override.
use crate::{
    map::{Placement, WorldMap},
    terrain::Terrain,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

const KEY: &str = "xrack.scene.v1";

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub abilities: BTreeMap<String, crate::gameplay::Ability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missions: Vec<crate::objectives::Mission>,
    #[serde(default)]
    prefabs: Vec<Prefab>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parents: BTreeMap<u32, u32>,
    #[serde(default)]
    instances: Vec<Instance>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Prefab {
    pub name: String,
    parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<(usize, usize)>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Part {
    kind: String,
    offset: [i64; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    prefab: usize,
    origin: [u32; 2],
    members: Vec<u32>,
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
fn relative(point: &Placement, origin: [u32; 2]) -> Part {
    Part {
        kind: point.kind.clone(),
        offset: std::array::from_fn(|i| i64::from(point.at[i]) - i64::from(origin[i])),
    }
}
fn absolute(origin: [u32; 2], delta: [i64; 2]) -> io::Result<[u32; 2]> {
    let add = |i: usize| {
        i64::from(origin[i])
            .checked_add(delta[i])
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| invalid("prefab outside map"))
    };
    Ok([add(0)?, add(1)?])
}
impl Instance {
    pub fn members(&self) -> &[u32] {
        &self.members
    }
    pub fn origin(&self) -> [u32; 2] {
        self.origin
    }
    pub fn prefab(&self) -> usize {
        self.prefab
    }
}
impl Prefab {
    pub fn len(&self) -> usize {
        self.parts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}
impl Scene {
    pub fn prefabs(&self) -> &[Prefab] {
        &self.prefabs
    }
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }
    pub fn parent(&self, id: u32) -> Option<&Instance> {
        self.instances
            .iter()
            .find(|group| group.members.contains(&id))
    }
    pub fn overridden(&self, point: &Placement) -> bool {
        let Some(group) = self.parent(point.id) else {
            return false;
        };
        let Some(index) = group.members.iter().position(|&id| id == point.id) else {
            return false;
        };
        self.prefabs
            .get(group.prefab)
            .and_then(|prefab| prefab.parts.get(index))
            .is_some_and(|part| relative(point, group.origin) != *part)
    }
    pub fn detach(&mut self, id: u32) -> bool {
        let old = self.instances.len();
        self.instances.retain(|g| !g.members.contains(&id));
        old != self.instances.len()
    }
    pub(crate) fn validate(&self, map: &WorldMap) -> io::Result<()> {
        if self.missions.len() > 64
            || self
                .missions
                .iter()
                .any(|m| m.target == 0 || m.objective.trim().is_empty() || m.objective.len() > 96)
        {
            return Err(invalid("invalid campaign objectives"));
        }
        if self.abilities.len() > 128
            || self
                .abilities
                .keys()
                .any(|s| s.trim().is_empty() || s.len() > 96)
        {
            return Err(invalid("invalid ability key"));
        }
        if self.prefabs.len() > 128 || self.instances.len() > 8192 {
            return Err(invalid("scene capacity exceeded"));
        }
        let extent = map.extent().ok_or_else(|| invalid("invalid map extent"))?;
        for prefab in &self.prefabs {
            if prefab
                .links
                .iter()
                .any(|&(child, parent)| child >= prefab.len() || parent >= child)
                || prefab
                    .links
                    .iter()
                    .map(|p| p.0)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != prefab.links.len()
            {
                return Err(invalid("prefab children must follow their parents"));
            }
            if prefab.is_empty()
                || prefab.len() > 256
                || prefab.name.trim().is_empty()
                || prefab.name.len() > 128
                || prefab.parts.iter().any(|p| {
                    p.kind.trim().is_empty()
                        || p.kind.len() > 96
                        || (0..2).any(|i| p.offset[i].unsigned_abs() >= u64::from(extent[i]))
                })
            {
                return Err(invalid("invalid prefab definition"));
            }
        }
        let mut free: BTreeSet<_> = map.objects.iter().map(|p| p.id).collect();
        self.validate_links(&free)?;
        for group in &self.instances {
            if self
                .prefabs
                .get(group.prefab)
                .is_none_or(|p| p.len() != group.members.len())
                || (0..2).any(|i| group.origin[i] >= extent[i])
                || group.members.iter().any(|id| !free.remove(id))
            {
                return Err(invalid(
                    "invalid, missing or multiply parented prefab member",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn read(doc: &serde_json::Value) -> io::Result<Self> {
        let Some(props) = doc.get("properties") else {
            return Ok(Self::default());
        };
        let mut matches = props
            .as_array()
            .ok_or_else(|| invalid("invalid map properties"))?
            .iter()
            .filter(|p| p["name"] == KEY);
        let Some(row) = matches.next() else {
            return Ok(Self::default());
        };
        if matches.next().is_some() || row["type"] != "string" {
            return Err(invalid("invalid scene property"));
        }
        Ok(serde_json::from_str(
            row["value"]
                .as_str()
                .ok_or_else(|| invalid("invalid scene payload"))?,
        )?)
    }
    pub(crate) fn write(&self, doc: &mut serde_json::Value) -> io::Result<()> {
        if let Some(properties) = doc.get_mut("properties").and_then(|a| a.as_array_mut()) {
            properties.retain(|p| p["name"] != KEY);
        }
        if self.terrain.is_none()
            && self.prefabs.is_empty()
            && self.parents.is_empty()
            && self.abilities.is_empty()
            && self.missions.is_empty()
        {
            return Ok(());
        }
        if doc.get("properties").is_none() {
            doc["properties"] = serde_json::json!([]);
        }
        let props = doc["properties"]
            .as_array_mut()
            .ok_or_else(|| invalid("invalid map properties"))?;
        props.push(
            serde_json::json!({"name":KEY,"type":"string","value":serde_json::to_string(self)?}),
        );
        Ok(())
    }
}

impl WorldMap {
    /// Capture a reusable definition and link the original selection.
    pub fn capture_prefab(&mut self, name: String, ids: &[u32]) -> io::Result<usize> {
        let mut draft = self.clone();
        let by_id: BTreeMap<_, _> = draft.objects.iter().map(|o| (o.id, o)).collect();
        let points = ids
            .iter()
            .map(|id| {
                by_id
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("missing object"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        if points.is_empty() {
            return Err(invalid("empty selection"));
        }
        let origin = std::array::from_fn(|i| {
            (points.iter().map(|p| u64::from(p.at[i])).sum::<u64>() / points.len() as u64) as u32
        });
        let parts = points.into_iter().map(|p| relative(p, origin)).collect();
        let prefab = draft.scene.prefabs.len();
        let links = ids
            .iter()
            .enumerate()
            .filter_map(|(i, &child)| {
                let parent = self.scene.parent_id(child)?;
                Some((i, ids.iter().position(|&v| v == parent)?))
            })
            .collect();
        draft.scene.prefabs.push(Prefab { name, parts, links });
        draft.scene.instances.push(Instance {
            prefab,
            origin,
            members: ids.to_vec(),
        });
        draft.validate()?;
        *self = draft;
        Ok(prefab)
    }
    pub fn instantiate(&mut self, prefab: usize, origin: [u32; 2]) -> io::Result<Vec<u32>> {
        let template = self
            .scene
            .prefabs
            .get(prefab)
            .ok_or_else(|| invalid("missing prefab"))?;
        let mut draft = self.clone();
        let mut members = Vec::new();
        for part in &template.parts {
            members.push(draft.place(&part.kind, absolute(origin, part.offset)?)?);
        }
        for &(child, parent) in &template.links {
            let (Some(&c), Some(&p)) = (members.get(child), members.get(parent)) else {
                return Err(invalid("unknown prefab link"));
            };
            draft.scene.parents.insert(c, p);
        }
        draft.scene.instances.push(Instance {
            prefab,
            origin,
            members: members.clone(),
        });
        draft.validate()?;
        *self = draft;
        Ok(members)
    }
    pub fn translate_group(&mut self, id: u32, delta: [i64; 2]) -> io::Result<()> {
        let mut draft = self.clone();
        let group = draft
            .scene
            .instances
            .iter_mut()
            .find(|g| g.members.contains(&id))
            .ok_or_else(|| invalid("no parent instance"))?;
        group.origin = absolute(group.origin, delta)?;
        for p in &mut draft.objects {
            if group.members.contains(&p.id) {
                p.at = absolute(p.at, delta)?;
            }
        }
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    /// Reset one entire instance, leaving all sibling overrides intact.
    pub fn reset_instance(&mut self, id: u32) -> io::Result<()> {
        self.validate()?;
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let mut draft = self.clone();
        for (&member, part) in group
            .members
            .iter()
            .zip(&self.scene.prefabs[group.prefab].parts)
        {
            let point = draft
                .get_mut(member)
                .ok_or_else(|| invalid("missing member"))?;
            point.at = absolute(group.origin, part.offset)?;
            point.kind.clone_from(&part.kind);
        }
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    /// Promote the selected instance to shared defaults. Only inherited
    /// fields in the other instances follow their corresponding defaults.
    pub fn apply_prefab(&mut self, id: u32) -> io::Result<()> {
        self.validate()?;
        let group = self
            .scene
            .parent(id)
            .ok_or_else(|| invalid("no parent instance"))?;
        let mut draft = self.clone();
        let index = group.prefab;
        let old = &self.scene.prefabs[index].parts;
        let points: BTreeMap<_, _> = self.objects.iter().map(|p| (p.id, p)).collect();
        let new = group
            .members
            .iter()
            .map(|key| {
                points
                    .get(key)
                    .map(|p| relative(p, group.origin))
                    .ok_or_else(|| invalid("missing prefab member"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut targets: BTreeMap<_, _> = draft.objects.iter_mut().map(|p| (p.id, p)).collect();
        for instance in self.scene.instances.iter().filter(|g| g.prefab == index) {
            for (i, member) in instance.members.iter().enumerate() {
                let point = targets
                    .get_mut(member)
                    .ok_or_else(|| invalid("missing member"))?;
                let local = relative(point, instance.origin);
                if local.offset == old[i].offset {
                    point.at = absolute(instance.origin, new[i].offset)?;
                }
                if local.kind == old[i].kind {
                    point.kind.clone_from(&new[i].kind);
                }
            }
        }
        draft.scene.prefabs[index].parts = new;
        draft.validate()?;
        *self = draft;
        Ok(())
    }
}

// Parent edges are independent of prefab membership. Points use world
// coordinates in Tiled, so reparenting always preserves their world pose.
impl Scene {
    pub fn parent_id(&self, id: u32) -> Option<u32> {
        self.parents.get(&id).copied()
    }
    pub(crate) fn unlink(&mut self, id: u32) {
        self.parents.remove(&id);
        self.parents.retain(|_, parent| *parent != id);
    }
    fn validate_links(&self, ids: &BTreeSet<u32>) -> io::Result<()> {
        let mut done = BTreeSet::new();
        for &id in self.parents.keys() {
            let mut visiting = BTreeSet::new();
            let mut at = id;
            loop {
                if !ids.contains(&at) {
                    return Err(invalid("missing parent or child"));
                }
                if done.contains(&at) {
                    break;
                }
                if !visiting.insert(at) {
                    return Err(invalid("hierarchy cycle"));
                }
                let Some(parent) = self.parent_id(at) else {
                    break;
                };
                at = parent;
            }
            done.extend(visiting);
        }
        Ok(())
    }
}
impl WorldMap {
    pub fn reparent(&mut self, child: u32, parent: Option<u32>) -> io::Result<()> {
        if !self.objects.iter().any(|o| o.id == child) {
            return Err(invalid("missing child"));
        }
        let mut next = self.scene.clone();
        if let Some(parent) = parent {
            next.parents.insert(child, parent);
        } else {
            next.parents.remove(&child);
        }
        next.validate(self)?;
        self.scene = next;
        Ok(())
    }
    /// Iterative preorder, stable even for very deep imported hierarchies.
    pub fn hierarchy(&self) -> Vec<(u32, usize)> {
        let mut children: BTreeMap<Option<u32>, Vec<u32>> = BTreeMap::new();
        for o in self.objects.iter().rev() {
            children
                .entry(self.scene.parent_id(o.id))
                .or_default()
                .push(o.id);
        }
        let mut stack = children
            .remove(&None)
            .unwrap_or_default()
            .into_iter()
            .map(|i| (i, 0))
            .collect::<Vec<_>>();
        let mut rows = Vec::with_capacity(self.objects.len());
        while let Some((id, depth)) = stack.pop() {
            rows.push((id, depth));
            if let Some(ids) = children.remove(&Some(id)) {
                stack.extend(ids.into_iter().map(|i| (i, depth + 1)));
            }
        }
        rows
    }
    pub fn move_subtree(&mut self, root: u32, delta: [i64; 2]) -> io::Result<()> {
        self.validate()?;
        let rows = self.hierarchy();
        let start = rows
            .iter()
            .position(|(id, _)| *id == root)
            .ok_or_else(|| invalid("missing root"))?;
        let mut ids = BTreeSet::from([root]);
        for &(id, d) in &rows[start + 1..] {
            if d <= rows[start].1 {
                break;
            }
            ids.insert(id);
        }
        let mut draft = self.clone();
        for o in &mut draft.objects {
            if ids.contains(&o.id) {
                o.at = absolute(o.at, delta)?;
            }
        }
        for group in &mut draft.scene.instances {
            if group.members.iter().all(|id| ids.contains(id)) {
                group.origin = absolute(group.origin, delta)?;
            }
        }
        draft.validate()?;
        *self = draft;
        Ok(())
    }
}

#[cfg(test)]
mod links {
    use crate::map::WorldMap;
    #[test]
    fn nested_subtrees_are_atomic_and_orphans_become_roots() -> std::io::Result<()> {
        let mut map = WorldMap::new([20, 20], [10, 10])?;
        let ids = (0..6)
            .map(|n| map.place("marker", [n * 12, 5]))
            .collect::<Result<Vec<_>, _>>()?;
        for pair in ids.windows(2) {
            map.reparent(pair[1], Some(pair[0]))?;
        }
        assert_eq!(map.hierarchy()[5], (ids[5], 5));
        let saved = map.clone();
        assert!(map.reparent(ids[0], Some(ids[5])).is_err());
        assert!(map.reparent(ids[1], Some(99)).is_err());
        assert!(map.move_subtree(ids[0], [150, 0]).is_err());
        assert_eq!(saved, map);
        map.move_subtree(ids[2], [3, 4])?;
        assert_eq!(map.objects[5].at, [63, 9]);
        assert_eq!(map.objects[1].at, [12, 5]);
        assert_eq!(map, WorldMap::from_tiled(&map.to_tiled()?)?);
        map.remove(ids[2]);
        assert!(map.scene.parent_id(ids[3]).is_none());
        map.validate()
    }
}
