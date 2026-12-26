//! Automatic packing at schedule boundaries. The same component values
//! retain their sparse index for random reads and structural edits.
use super::{Column, Component, Entity, World};
use std::{
    any::TypeId,
    collections::{BTreeSet, HashMap},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackingStats {
    pub archetypes: usize,
    pub dense_columns: usize,
    pub sparse_columns: usize,
    pub entities: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run {
    pub group: usize,
    // The logical row occupying the first physical slot. All columns
    // participating in this group share the same rotation.
    pub origin: usize,
    pub start: usize,
    pub len: usize,
}

impl Run {
    pub fn physical(self, row: usize) -> usize {
        self.start
            + if row >= self.origin {
                row - self.origin
            } else {
                self.len - self.origin + row
            }
    }
}
pub(crate) struct Repair<'a> {
    pub edits: &'a BTreeSet<(usize, usize)>,
    pub origins: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct Layout {
    // Auto tracks only requested write columns. Manual mode retains the
    // user's exclusion list even when new component types appear.
    automatic: Option<BTreeSet<TypeId>>,
    sparse: BTreeSet<TypeId>,
    signatures: HashMap<Vec<TypeId>, usize>,
    keys: Vec<Vec<TypeId>>,
    groups: Vec<Vec<Entity>>,
    vacant: Vec<usize>,
    members: Vec<Option<(usize, usize)>>,
    pending: BTreeSet<Entity>,
    dirty: BTreeSet<TypeId>,
}

impl Layout {
    pub(crate) fn index_bytes(&self) -> usize {
        use std::mem::size_of;
        self.groups
            .iter()
            .map(|g| g.capacity() * size_of::<Entity>())
            .sum::<usize>()
            + self.members.capacity() * size_of::<Option<(usize, usize)>>()
            + self.vacant.capacity() * size_of::<usize>()
            + self
                .keys
                .iter()
                .map(|k| k.capacity() * size_of::<TypeId>())
                .sum::<usize>()
            + self
                .signatures
                .keys()
                .map(|k| k.capacity() * size_of::<TypeId>())
                .sum::<usize>()
    }
    // If all component ranges slide by the same amount, rotate the
    // group's logical mapping to keep the overlap at its old addresses.
    // Otherwise preserve the common order and realign only shifted runs.
    fn origins(&self, columns: &HashMap<TypeId, Box<dyn crate::Erased>>) -> Vec<usize> {
        let mut starts = HashMap::<TypeId, usize>::new();
        let mut result = vec![0; self.groups.len()];
        for (group, ids) in self.groups.iter().enumerate() {
            if ids.is_empty() {
                continue;
            }
            let mut previous = 0;
            let mut shift = None;
            let mut aligned = true;
            for &key in &self.keys[group] {
                let start = starts.entry(key).or_default();
                let runs = columns[&key].prior_runs();
                if let Ok(i) = runs.binary_search_by_key(&group, |r| r.group) {
                    let old = runs[i];
                    previous = old.origin;
                    let delta = *start as isize - old.start as isize;
                    if let Some(first) = shift {
                        aligned &= first == delta;
                    } else {
                        shift = Some(delta);
                    }
                } else {
                    aligned = false;
                }
                *start += ids.len();
            }
            let delta = if aligned {
                shift.unwrap_or_default()
            } else {
                0
            };
            result[group] = (previous as isize + delta).rem_euclid(ids.len() as isize) as usize;
        }
        result
    }
    fn dense(&self, key: TypeId) -> bool {
        self.automatic
            .as_ref()
            .map_or_else(|| !self.sparse.contains(&key), |set| set.contains(&key))
    }
    pub(crate) fn edit(&mut self, id: Entity, key: TypeId) {
        if self.dense(key) {
            self.pending.insert(id);
            self.dirty.insert(key);
        }
    }
    fn location(&self, id: Entity) -> Option<(usize, usize)> {
        let (group, index) = self.members.get(id.slot).copied().flatten()?;
        // Different generations of a recycled slot may be pending together.
        (self.groups[group].get(index) == Some(&id)).then_some((group, index))
    }
    pub(crate) fn retire(&mut self, id: Entity) {
        if self.location(id).is_some() {
            self.pending.insert(id);
        }
    }
    fn detach(&mut self, id: Entity) {
        let Some((group, index)) = self.location(id) else {
            return;
        };
        self.members[id.slot] = None;
        self.dirty.extend(self.keys[group].iter().copied());
        let rows = &mut self.groups[group];
        rows.swap_remove(index);
        if let Some(other) = rows.get(index) {
            self.members[other.slot] = Some((group, index));
        }
        if rows.is_empty() {
            self.signatures.remove(&self.keys[group]);
            self.vacant.push(group);
        }
    }
    fn group(&mut self, keys: &[TypeId]) -> usize {
        if let Some(&g) = self.signatures.get(keys) {
            g
        } else {
            let g = self.vacant.pop().unwrap_or_else(|| {
                self.groups.push(Vec::new());
                self.keys.push(Vec::new());
                self.groups.len() - 1
            });
            self.keys[g] = keys.to_vec();
            self.signatures.insert(keys.to_vec(), g);
            g
        }
    }
    fn attach(&mut self, id: Entity, group: usize) {
        let rows = &mut self.groups[group];
        if self.members.len() <= id.slot {
            self.members.resize(id.slot + 1, None);
        }
        self.members[id.slot] = Some((group, rows.len()));
        rows.push(id);
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationStats {
    pub entities: usize,
    pub columns: usize,
    /// Candidate positions checked during physical alignment.
    pub inspected_rows: usize,
    pub archetypes: usize,
}

impl World {
    /// Explicitly group by component signature at a loading boundary.
    /// Subsequent structural changes migrate at schedule boundaries.
    pub fn pack_archetypes(&mut self, sparse: &[TypeId]) -> PackingStats {
        self.build_layout(Layout {
            sparse: sparse.iter().copied().collect(),
            ..Default::default()
        })
    }
    fn build_layout(&mut self, mut layout: Layout) -> PackingStats {
        let mut columns: Vec<_> = self
            .columns
            .keys()
            .filter(|&&key| layout.dense(key))
            .copied()
            .collect();
        columns.sort_unstable();
        let mut stats = PackingStats {
            entities: self.len(),
            dense_columns: columns.len(),
            sparse_columns: self.columns.len() - columns.len(),
            ..Default::default()
        };
        layout.members.resize(self.slots.len(), None);
        if columns.len() <= 64 {
            // A mask avoids allocating a Vec of component IDs per entity.
            let mut masks = vec![0u64; self.slots.len()];
            for (i, ty) in columns.iter().enumerate() {
                for id in self.columns[ty].entities() {
                    masks[id.slot] |= 1 << i;
                }
            }
            let mut cache = HashMap::new();
            let mut last = (0, 0);
            for id in self.entities() {
                let mask = masks[id.slot];
                if mask == 0 {
                    continue;
                }
                if mask != last.0 {
                    let group = *cache.entry(mask).or_insert_with(|| {
                        let keys: Vec<_> = columns
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| mask & (1 << i) != 0)
                            .map(|(_, t)| *t)
                            .collect();
                        layout.group(&keys)
                    });
                    last = (mask, group);
                }
                layout.attach(id, last.1);
            }
        } else {
            let mut signatures = vec![Vec::new(); self.slots.len()];
            for ty in columns {
                for id in self.columns[&ty].entities() {
                    signatures[id.slot].push(ty);
                }
            }
            for id in self.entities() {
                let keys = &signatures[id.slot];
                if !keys.is_empty() {
                    let group = layout.group(keys);
                    layout.attach(id, group);
                }
            }
        }
        stats.archetypes = layout.signatures.len();
        for col in self.columns.values_mut() {
            col.unpack();
        }
        for (&ty, col) in &mut self.columns {
            if layout.dense(ty) {
                col.pack(&layout.groups, None);
            }
        }
        self.layout = Some(Box::new(layout));
        stats
    }

    /// Opt out for simulations that depend on a particular packed order.
    /// The creation-order iterator is independent of this setting.
    pub fn set_auto_packing(&mut self, enabled: bool) {
        self.auto_packing = enabled;
        if !enabled {
            self.layout = None;
            for column in self.columns.values_mut() {
                column.unpack();
            }
        }
    }
    pub(crate) fn prepare_columns(
        &mut self,
        access: &[crate::query::Access],
        strategy: Option<crate::BatchingStrategy>,
    ) {
        if !self.auto_packing || access.len() < 2 || access.iter().any(|a| a.change.is_some()) {
            return;
        }
        if let Some(strategy) = strategy {
            let Some(lead) = self.columns.get(&access[0].id) else {
                return;
            };
            if !strategy.worth_splitting(lead.entities().len()) {
                return;
            }
        }
        if let Some(existing) = self.layout.as_ref() {
            let Some(active) = &existing.automatic else {
                return;
            };
            if access.iter().all(|a| active.contains(&a.id)) {
                return;
            }
        }
        let mut active = self
            .layout
            .as_ref()
            .and_then(|l| l.automatic.clone())
            .unwrap_or_default();
        active.extend(access.iter().map(|a| a.id));
        self.build_layout(Layout {
            automatic: Some(active),
            ..Default::default()
        });
    }

    /// Coalesce structural edits. Recompute only touched signatures,
    /// then realign the affected dense columns once per publication.
    pub fn flush_archetypes(&mut self) -> MigrationStats {
        let Some(layout) = self.layout.as_mut() else {
            return MigrationStats::default();
        };
        let mut stats = MigrationStats {
            archetypes: layout.signatures.len(),
            ..Default::default()
        };
        if layout.pending.is_empty() {
            return stats;
        }
        let mut keys = Vec::new();
        let mut edits = BTreeSet::new();
        for id in std::mem::take(&mut layout.pending) {
            keys.clear();
            for (&ty, col) in &self.columns {
                if layout.dense(ty) && col.position(id).is_some() {
                    keys.push(ty);
                }
            }
            keys.sort_unstable();
            if let Some((group, row)) = layout.location(id) {
                edits.insert((group, row));
                if layout.keys[group] == keys {
                    continue;
                }
                layout.detach(id);
            }
            if !keys.is_empty() {
                layout.dirty.extend(keys.iter().copied());
                let group = layout.group(&keys);
                // A vacated group number can be reused before publication.
                // An append may fill a hole inside its previous extent.
                edits.insert((group, layout.groups[group].len()));
                layout.attach(id, group);
            }
            stats.entities += 1;
        }
        let repair = Repair {
            edits: &edits,
            origins: layout.origins(&self.columns),
        };
        stats.columns = layout.dirty.len();
        stats.archetypes = layout.signatures.len();
        for id in &layout.dirty {
            if let Some(col) = self.columns.get_mut(id) {
                col.unpack();
            }
        }
        for id in std::mem::take(&mut layout.dirty) {
            if let Some(col) = self.columns.get_mut(&id) {
                stats.inspected_rows += col.pack(&layout.groups, Some(&repair));
            }
        }
        stats
    }

    /// Contiguous, matching ranges. An edit in either participating
    /// column falls back to the sparse join until the next pack.
    pub fn dense_pairs<A: Component, B: Component>(
        &self,
    ) -> Option<impl Iterator<Item = (&[Entity], &[A], &[B])>> {
        let a = self.column::<A>()?;
        let b = self.column::<B>()?;
        let runs = overlap(a, b)?;
        Some(
            runs.map(move |(i, j, len)| {
                (&a.ids[i..i + len], &a.data[i..i + len], &b.data[j..j + len])
            }),
        )
    }
}

pub(crate) fn overlap<'a, A, B>(
    a: &'a Column<A>,
    b: &'a Column<B>,
) -> Option<impl Iterator<Item = (usize, usize, usize)> + 'a> {
    if a.runs().is_empty() || b.runs().is_empty() {
        return None;
    }
    let mut right = b.runs().iter().peekable();
    Some(a.runs().iter().filter_map(move |left| {
        while right.peek().is_some_and(|r| r.group < left.group) {
            right.next();
        }
        let r = right.peek()?;
        if r.group != left.group {
            return None;
        }
        debug_assert_eq!(r.len, left.len);
        Some((left.start, r.start, left.len))
    }))
}
