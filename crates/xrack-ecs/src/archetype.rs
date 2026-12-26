//! Explicit packing for stable populations. The same component values
//! retain their sparse index for random reads and structural edits.
use super::{Column, Component, Entity, World};
use std::{any::TypeId, collections::HashMap};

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
    pub start: usize,
    pub len: usize,
}

impl World {
    /// Group by exact signatures of the selected dense columns, in order of
    /// first occurrence. Pass the TypeIds of volatile components to leave
    /// them sparse. Packed order may change, entity identity and creation
    /// order never do. Invoke at a loading or other structural boundary.
    pub fn pack_archetypes(&mut self, sparse: &[TypeId]) -> PackingStats {
        let mut signatures = vec![Vec::new(); self.slots.len()];
        let mut stats = PackingStats {
            entities: self.len(),
            ..Default::default()
        };
        for (&key, col) in &self.columns {
            if sparse.contains(&key) {
                stats.sparse_columns += 1;
                continue;
            }
            stats.dense_columns += 1;
            for id in col.entities() {
                signatures[id.slot].push(key);
            }
        }
        let mut lookup = HashMap::new();
        let mut groups: Vec<Vec<Entity>> = Vec::new();
        for id in self.entities() {
            let group = *lookup.entry(&signatures[id.slot]).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[group].push(id);
        }
        stats.archetypes = groups.len();
        // Invalidate all old pairings first so a partial pack cannot expose
        // matching group numbers belonging to two different layouts.
        for col in self.columns.values_mut() {
            col.unpack();
        }
        for (key, col) in &mut self.columns {
            if !sparse.contains(key) {
                col.pack(&groups);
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
    if a.runs.is_empty() || b.runs.is_empty() {
        return None;
    }
    let mut right = b.runs.iter().peekable();
    Some(a.runs.iter().filter_map(move |left| {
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
