//! Nested instances retain their own template membership. A newer template
//! only references older definitions, so a saved composition cannot recurse.
use super::{Placement, WorldMap, absolute, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Registry;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct Child {
    pub parent: usize,
    pub prefab: usize,
    pub offset: [i64; 2],
}

impl WorldMap {
    /// Capture a complete hierarchy, retaining already linked child instances.
    /// Only their definitions are shared. Edits on the original child remain
    /// overrides on that child, independent of the new outer definition.
    pub fn capture_hierarchy(
        &mut self,
        name: String,
        root: u32,
        registry: &Registry,
    ) -> io::Result<usize> {
        self.validate()?;
        let mut rows = self
            .hierarchy()
            .into_iter()
            .skip_while(|(id, _)| *id != root);
        let (_, depth) = rows.next().ok_or_else(|| invalid("missing root"))?;
        let ids = std::iter::once(root)
            .chain(rows.take_while(|(_, n)| *n > depth).map(|(id, _)| id))
            .collect::<Vec<_>>();
        let set = ids.iter().copied().collect::<BTreeSet<_>>();
        let points = self
            .objects
            .iter()
            .map(|p| (p.id, p))
            .collect::<BTreeMap<_, _>>();
        let mut owners = BTreeMap::new();
        for group in self
            .scene
            .instances
            .iter()
            .filter(|g| g.members.iter().any(|id| set.contains(id)))
        {
            for (slot, id) in group.members.iter().enumerate() {
                if !set.contains(id) {
                    return Err(invalid("cannot capture part of a linked instance"));
                }
                owners.insert(*id, (group, slot));
            }
        }
        if owners.contains_key(&root) {
            return Err(invalid("select a new unlinked parent for nested prefabs"));
        }
        let direct = ids
            .iter()
            .filter(|id| !owners.contains_key(*id))
            .copied()
            .collect::<Vec<_>>();
        let mut draft = self.clone();
        let index = draft.capture_registered(name, &direct, registry)?;
        if owners.is_empty() {
            *self = draft;
            return Ok(index);
        }
        let slots = draft
            .scene
            .instances
            .last()
            .ok_or_else(|| invalid("missing captured instance"))?
            .members
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect::<BTreeMap<_, _>>();
        let mut nested = Vec::new();
        let mut inherited = BTreeMap::<u32, Vec<Child>>::new();
        for &id in &ids[1..] {
            let parent = self
                .scene
                .parent_id(id)
                .ok_or_else(|| invalid("missing parent"))?;
            let Some(&(group, slot)) = owners.get(&id) else {
                if !slots.contains_key(&parent) {
                    return Err(invalid("capture the modified child hierarchy first"));
                }
                continue;
            };
            let template = &self.scene.prefabs[group.prefab];
            if slot != 0 {
                if !template
                    .links
                    .iter()
                    .any(|&(child, up)| child == slot && group.members[up] == parent)
                {
                    return Err(invalid("nested instances need one intact hierarchy"));
                }
                continue;
            }
            let delta = offset(group.origin, points[&parent]);
            if let Some(&owner) = slots.get(&parent) {
                nested.push(Child {
                    parent: owner,
                    prefab: group.prefab,
                    offset: delta,
                });
            } else {
                let (outer, owner) = owners[&parent];
                inherited.entry(outer.members[0]).or_default().push(Child {
                    parent: owner,
                    prefab: group.prefab,
                    offset: delta,
                });
            }
        }
        // Do not silently flatten or drop a relationship added beneath an
        // existing linked instance. It has to belong to that template.
        for (id, (group, slot)) in &owners {
            if *slot == 0 {
                let mut expected = self.scene.prefabs[group.prefab].nested.clone();
                let actual = inherited.entry(*id).or_default();
                expected.sort();
                actual.sort();
                if *actual != expected {
                    return Err(invalid("nested structure differs from its template"));
                }
            }
        }
        draft.scene.prefabs[index].nested = nested;
        draft.validate()?;
        *self = draft;
        Ok(index)
    }

    /// Return direct members, matching the slots in the template. Descendants
    /// are reachable via the normal parent links and their own instances.
    pub fn instantiate(&mut self, prefab: usize, origin: [u32; 2]) -> io::Result<Vec<u32>> {
        self.instantiate_at(prefab, origin, None)
    }

    /// Position the first root at an exact world location. The other roots
    /// inherit the same displacement without acquiring local overrides.
    pub fn instantiate_3d(&mut self, prefab: usize, position: [f64; 3]) -> io::Result<Vec<u32>> {
        self.instantiate_at(prefab, self.project_position(position), Some(position))
    }
    fn instantiate_at(
        &mut self,
        prefab: usize,
        origin: [u32; 2],
        target: Option<[f64; 3]>,
    ) -> io::Result<Vec<u32>> {
        self.validate()?;
        let mut draft = self.clone();
        let mut pending = vec![(prefab, origin, None)];
        let mut direct = vec![];
        while let Some((index, at, parent)) = pending.pop() {
            let template = self
                .scene
                .prefabs
                .get(index)
                .ok_or_else(|| invalid("missing prefab"))?;
            let translation = if parent.is_none()
                && let Some([x, y, z]) = target
            {
                let pose = template
                    .parts
                    .first()
                    .and_then(|p| p.components.get(crate::scene::TRANSFORM))
                    .ok_or_else(|| invalid("Select a spatial prefab"))?;
                let root = crate::scene::SceneTransform::read(pose)?;
                Some(super::InstanceOffset::try_from([
                    x - root.x,
                    y - root.y,
                    z - root.z,
                ])?)
            } else if let Some(base) = template.spatial_origin {
                let k = self.scene_units().2;
                Some(super::InstanceOffset::try_from([
                    (f64::from(at[0]) - f64::from(base[0])) / k,
                    0.,
                    (f64::from(at[1]) - f64::from(base[1])) / k,
                ])?)
            } else {
                None
            };
            let mut members = Vec::with_capacity(template.len());
            let mut positions = Vec::with_capacity(template.len());
            for part in &template.parts {
                let position = if part.components.contains_key(crate::scene::TRANSFORM) {
                    at
                } else {
                    absolute(at, part.offset)?
                };
                positions.push(position);
                members.push(draft.place(&part.kind, position)?);
            }
            for (part, &member) in template.parts.iter().zip(&members) {
                draft.scene.assign(member, part.resolved(&members));
            }
            for &(child, up) in &template.links {
                draft.scene.parents.insert(members[child], members[up]);
            }
            if let Some(parent) = parent {
                draft.scene.parents.insert(members[0], parent);
            } else {
                direct = members.clone();
            }
            for child in template.nested.iter().rev() {
                pending.push((
                    child.prefab,
                    // A spatial child's local pose already carries its offset.
                    // Adding it to a clamped map pin can leave the map and
                    // would apply the same displacement a second time.
                    if self.scene.prefabs[child.prefab].is_spatial() {
                        positions[child.parent]
                    } else {
                        absolute(positions[child.parent], child.offset)?
                    },
                    Some(members[child.parent]),
                ));
            }
            draft.scene.instances.push(super::Instance {
                tile_root: None,
                translation,
                prefab: index,
                origin: at,
                members,
            });
        }
        draft.sync_anchors()?;
        draft.validate()?;
        *self = draft;
        Ok(direct)
    }
}
fn offset(origin: [u32; 2], parent: &Placement) -> [i64; 2] {
    std::array::from_fn(|i| i64::from(origin[i]) - i64::from(parent.at[i]))
}
