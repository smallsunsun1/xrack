//! Bridge a sparse simulation revision to the renderer's rigid instance tables.
//! A key identifies one draw group (e.g. a prefab in a spatial cell). Slot
//! numbers can change after despawn. Entity identity and old snapshots cannot.
use super::{AnimationState, SceneDelta, transform};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use xrack_ecs::{Entity, Revision, World};
use xrack_runtime::scene3d::{
    InstanceHandle3D, InstancePool3D, InstanceTable3D, InstanceTableRow, MAX_MESH_INSTANCES,
};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum InstanceBatchError {
    StaleRevision,
    InvalidTransform(Entity),
    Capacity,
}
impl std::fmt::Display for InstanceBatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleRevision => f.write_str("scene patch has a different base revision"),
            Self::InvalidTransform(id) => write!(f, "invalid rigid instance transform for {id:?}"),
            Self::Capacity => write!(
                f,
                "instance group exceeds its capacity ({MAX_MESH_INSTANCES} rows)"
            ),
        }
    }
}
impl std::error::Error for InstanceBatchError {}

#[derive(Default)]
struct Batch {
    pool: InstancePool3D,
    entities: Vec<Entity>,
    table: InstanceTable3D,
}
#[derive(Clone, Copy)]
struct Binding<K> {
    key: K,
    handle: InstanceHandle3D,
    animation: Option<AnimationState>,
}

/// One table per key, with no intermediate GameObject3D or full table rebuild.
/// Keep each key within MAX_MESH_INSTANCES. Animated clips remain available
/// to a separate animation system and never change a rigid transform by themselves.
pub struct InstanceBatches<K> {
    groups: BTreeMap<K, Batch>,
    members: HashMap<Entity, Binding<K>>,
    revision: Option<Revision>,
}

impl<K> Default for InstanceBatches<K> {
    fn default() -> Self {
        Self {
            groups: BTreeMap::new(),
            members: HashMap::new(),
            revision: None,
        }
    }
}

#[derive(Default)]
struct Edits {
    removed: Vec<(Entity, InstanceHandle3D)>,
    added: usize,
    writes: Vec<(Entity, InstanceTableRow, Option<AnimationState>)>,
}

impl<K: Ord + Copy + Send + Sync + 'static> InstanceBatches<K> {
    pub fn revision(&self) -> Option<Revision> {
        self.revision
    }

    /// Returns None for a group that disappeared. Publish an empty table in
    /// its place when retaining a prior binding in a UI component.
    pub fn table(&self, key: K) -> Option<&InstanceTable3D> {
        Some(&self.groups.get(&key)?.table)
    }

    pub fn entity_at(&self, key: K, slot: usize) -> Option<Entity> {
        self.groups.get(&key)?.entities.get(slot).copied()
    }

    pub fn slot(&self, entity: Entity) -> Option<(K, usize)> {
        let member = self.members.get(&entity)?;
        Some((
            member.key,
            self.groups.get(&member.key)?.pool.index(member.handle)?,
        ))
    }

    pub fn animation(&self, entity: Entity) -> Option<AnimationState> {
        self.members.get(&entity)?.animation
    }

    pub fn sync_world(&mut self, world: &World) -> Result<Vec<K>, InstanceBatchError> {
        self.sync_delta(&SceneDelta::extract(world, self.revision))
    }

    /// Returns sorted keys whose tables must be published, including deleted
    /// groups. A rejected patch leaves the previous revision and tables intact.
    pub fn sync_delta(&mut self, delta: &SceneDelta<K>) -> Result<Vec<K>, InstanceBatchError> {
        if delta.base.is_some() && delta.base != self.revision {
            return Err(InstanceBatchError::StaleRevision);
        }
        if delta.is_full() {
            let mut next = Self::default();
            let mut changed = self.groups.keys().copied().collect::<BTreeSet<_>>();
            changed.extend(next.apply(delta)?);
            *self = next;
            return Ok(changed.into_iter().collect());
        }
        self.apply(delta)
    }

    fn apply(&mut self, delta: &SceneDelta<K>) -> Result<Vec<K>, InstanceBatchError> {
        let mut edits = BTreeMap::<K, Edits>::new();
        for &id in delta.removed() {
            if let Some(binding) = self.members.get(&id) {
                edits
                    .entry(binding.key)
                    .or_default()
                    .removed
                    .push((id, binding.handle));
            }
        }
        for row in delta.rows() {
            let id = row.entity;
            let key = row.instance.prefab;
            let m = row.instance.transform;
            let invalid = InstanceBatchError::InvalidTransform(id);
            let (orientation, scale) = transform::decompose(m).ok_or(invalid)?;
            let pose = InstanceTableRow {
                position: m.origin(),
                scale,
                orientation: Some(orientation),
                ..Default::default()
            };
            if !InstancePool3D::accepts(pose) {
                return Err(invalid);
            }
            let old = self.members.get(&id);
            if let Some(binding) = old.filter(|old| old.key != key) {
                edits
                    .entry(binding.key)
                    .or_default()
                    .removed
                    .push((id, binding.handle));
            }
            let group = edits.entry(key).or_default();
            group.added += usize::from(old.is_none_or(|old| old.key != key));
            group.writes.push((id, pose, row.animation));
        }

        // A move can cross keys in either sort order. Validate all inputs and
        // all final sizes first, then remove across *all* groups before inserting.
        for (key, edit) in &edits {
            let fits = match self.groups.get(key) {
                Some(batch) => batch.pool.can_resize(edit.removed.len(), edit.added),
                None => edit.added <= MAX_MESH_INSTANCES,
            };
            if !fits {
                return Err(InstanceBatchError::Capacity);
            }
        }
        for (key, edit) in &edits {
            if let Some(batch) = self.groups.get_mut(key) {
                for &(id, handle) in &edit.removed {
                    if let Some(slot) = batch.pool.index(handle) {
                        batch.pool.remove(handle);
                        batch.entities.swap_remove(slot);
                        self.members.remove(&id);
                    }
                }
            }
        }

        let mut changed = Vec::with_capacity(edits.len());
        for (key, edit) in edits {
            let batch = self.groups.entry(key).or_default();
            for (id, pose, animation) in edit.writes {
                if let Some(member) = self.members.get_mut(&id) {
                    let updated = batch.pool.update(member.handle, pose);
                    debug_assert!(updated);
                    member.animation = animation;
                } else {
                    let handle = batch
                        .pool
                        .insert(pose)
                        .ok_or(InstanceBatchError::Capacity)?;
                    batch.entities.push(id);
                    self.members.insert(
                        id,
                        Binding {
                            key,
                            handle,
                            animation,
                        },
                    );
                }
            }
            if batch.entities.is_empty() {
                self.groups.remove(&key);
                changed.push(key);
            } else {
                let table = batch.pool.snapshot();
                if batch.table != table {
                    batch.table = table;
                    changed.push(key);
                }
            }
        }
        self.revision = Some(delta.revision());
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Instance3D;
    use xrack_runtime::scene3d::Transform3D;
    fn pose(prefab: u8, x: f64) -> Instance3D<u8> {
        let mut words = Transform3D::IDENTITY.coefficients();
        words[9] = x;
        Instance3D {
            prefab,
            transform: Transform3D::from_coefficients(words),
        }
    }

    #[test]
    fn swaps_prefab_migration_and_animation_only_updates_preserve_identity() {
        let mut w = World::new();
        let a = w.spawn((pose(3, 0.),));
        let b = w.spawn((pose(3, 1.),));
        let c = w.spawn((pose(3, 2.),));
        let d = w.spawn((pose(2, 3.),));
        let mut groups = InstanceBatches::<u8>::default();
        assert_eq!(groups.sync_world(&w).unwrap(), [2, 3]);
        let old = groups.table(3).unwrap().clone();
        let stay = groups.table(2).unwrap().clone();
        assert!(w.despawn(b));
        assert_eq!(groups.sync_world(&w).unwrap(), [3]);
        assert_eq!(groups.slot(c), Some((3, 1)));
        assert_eq!(groups.entity_at(3, 1), Some(c));
        assert_eq!(groups.slot(b), None);
        assert_eq!(Some(&stay), groups.table(2));
        assert_eq!(old.len(), 3);
        use xrack_runtime::ListModel;
        let compacted = groups.table(3).unwrap();
        assert_eq!(old.row_key(2), compacted.row_key(1));
        assert_eq!(old.instance(2).origin, compacted.instance(1).origin);
        assert_eq!(compacted.instance(1).instance_index, 1);
        w.insert(a, pose(2, 0.)).unwrap();
        w.insert(d, pose(3, 3.)).unwrap();
        assert_eq!(groups.sync_world(&w).unwrap(), [2, 3]);
        assert_eq!(groups.slot(a), Some((2, 0)));
        assert_eq!(groups.slot(d), Some((3, 1)));
        let current = groups.table(3).unwrap().clone();
        let clip = AnimationState::new("idle");
        w.insert(d, clip).unwrap();
        assert!(groups.sync_world(&w).unwrap().is_empty());
        assert_eq!(groups.animation(d), Some(clip));
        assert_eq!(Some(&current), groups.table(3));
        w.remove::<AnimationState>(d);
        w.remove::<Instance3D<u8>>(a);
        assert_eq!(groups.sync_world(&w).unwrap(), [2]);
        assert!(groups.table(2).is_none());
        assert!(groups.animation(d).is_none());
        assert!(groups.sync_world(&w).unwrap().is_empty());
        assert_eq!(groups.sync_world(&World::new()).unwrap(), [3]);
        assert_eq!(groups.slot(d), None);
    }

    #[test]
    fn a_rejected_patch_never_publishes_any_partial_tables() {
        let mut w = World::new();
        let a = w.spawn((pose(1, 0.),));
        let b = w.spawn((pose(2, 1.),));
        let mut groups = InstanceBatches::<u8>::default();
        groups.sync_world(&w).unwrap();
        let base = groups.revision();
        let first = groups.table(1).unwrap().clone();
        let second = groups.table(2).unwrap().clone();
        w.insert(a, pose(1, 3.)).unwrap();
        let patch = SceneDelta::extract(&w, base);
        for (axis, bad) in [(0, -1.), (1, 1.), (9, f64::INFINITY), (9, 1e35)] {
            let mut words = Transform3D::IDENTITY.coefficients();
            words[axis] = bad;
            w.insert(
                b,
                Instance3D {
                    prefab: 1u8,
                    transform: Transform3D::from_coefficients(words),
                },
            )
            .unwrap();
            assert_eq!(
                groups.sync_world(&w),
                Err(InstanceBatchError::InvalidTransform(b))
            );
            assert_eq!(groups.table(1), Some(&first));
            assert_eq!(groups.table(2), Some(&second));
            assert_eq!(groups.revision(), base);
        }
        assert_eq!(groups.sync_delta(&patch).unwrap(), [1]);
        assert_eq!(
            groups.sync_delta(&patch),
            Err(InstanceBatchError::StaleRevision)
        );
        assert_eq!(groups.revision(), Some(patch.revision()));
    }

    #[test]
    fn a_full_group_can_replace_a_member_but_not_overflow() {
        let mut w = World::new();
        let a = w.spawn((pose(2, 0.),));
        for _ in 1..MAX_MESH_INSTANCES {
            w.spawn((pose(2, 0.),));
        }
        let b = w.spawn((pose(3, 0.),));
        let mut groups = InstanceBatches::<u8>::default();
        assert_eq!(groups.sync_world(&w).unwrap(), [2, 3]);
        let base = groups.revision();
        w.insert(b, pose(2, 1.)).unwrap();
        assert_eq!(groups.sync_world(&w), Err(InstanceBatchError::Capacity));
        assert_eq!(groups.slot(b), Some((3, 0)));
        assert_eq!(groups.revision(), base);
        w.despawn(a);
        assert_eq!(groups.sync_world(&w).unwrap(), [2, 3]);
        assert_eq!(groups.slot(b), Some((2, MAX_MESH_INSTANCES - 1)));
    }
}
