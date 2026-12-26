//! Automatic packing at schedule boundaries. The same component values
//! retain their sparse index for random reads and structural edits.
use super::{Column, Component, Entity, World};
use std::{
    any::TypeId,
    collections::{BTreeSet, HashMap},
    sync::Arc,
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
// Component values stay in their typed columns. A table owns one
// signature and the common entity order of those columns.
#[derive(Default)]
struct Table {
    keys: Arc<[TypeId]>,
    ids: Vec<Entity>,
    links: Links,
    origin: usize,
    // Scratch for the current repair, reset only on visited tables.
    shift: Option<isize>,
    visits: usize,
}

#[derive(Clone, Copy)]
struct Edit {
    id: Entity,
    // None invalidates all earlier writes to the retired generation.
    component: Option<(TypeId, bool)>,
}
// A single insertion or removal toggles exactly one key in a signature.
// Keep only recent neighbors. The reverse edge is useful when effects expire.
const NEIGHBORS: usize = 8;
struct Edge {
    key: TypeId,
    target: usize,
    generation: u64,
}
#[derive(Default)]
struct Links {
    generation: u64,
    dirty: bool,
    edges: Vec<Edge>,
}
impl Links {
    fn remember(&mut self, edge: Edge) {
        if let Some(saved) = self.edges.iter_mut().find(|e| e.key == edge.key) {
            *saved = edge;
            return;
        }
        if self.edges.len() == NEIGHBORS {
            self.edges.remove(0);
        }
        self.edges.push(edge);
    }
}

const VACANT: (usize, usize) = (usize::MAX, 0);

#[derive(Default)]
pub(crate) struct Layout {
    // Auto tracks columns used by queries. Manual mode retains the
    // user's exclusion list even when new component types appear.
    automatic: Option<BTreeSet<TypeId>>,
    sparse: BTreeSet<TypeId>,
    signatures: HashMap<Arc<[TypeId]>, usize>,
    tables: Vec<Table>,
    // Per-column table numbers in physical order. A recycled number
    // is removed from every old key before it is inserted for a new key.
    by_column: HashMap<TypeId, Vec<usize>>,
    visited: Vec<usize>,
    vacant: Vec<usize>,
    members: Vec<(usize, usize)>,
    pending: Vec<Edit>,
    holes: Vec<(usize, usize)>,
    dirty: BTreeSet<TypeId>,
}

impl Layout {
    pub(crate) fn index_bytes(&self) -> usize {
        use std::mem::size_of;
        self.tables.capacity() * size_of::<Table>()
            + self
                .tables
                .iter()
                .map(|t| {
                    t.ids.capacity() * size_of::<Entity>()
                        + std::mem::size_of_val(&*t.keys)
                        + t.links.edges.capacity() * size_of::<Edge>()
                })
                .sum::<usize>()
            + (self.members.capacity() + self.holes.capacity()) * size_of::<(usize, usize)>()
            + self.pending.capacity() * size_of::<Edit>()
            + (self.vacant.capacity() + self.visited.capacity()) * size_of::<usize>()
            + self
                .by_column
                .values()
                .map(|groups| groups.capacity() * size_of::<usize>())
                .sum::<usize>()
            + self.by_column.capacity() * size_of::<(TypeId, Vec<usize>)>()
            + self.signatures.capacity() * size_of::<(Arc<[TypeId]>, usize)>()
    }
    pub(crate) fn ranges(&self, key: TypeId) -> impl Iterator<Item = (usize, &[Entity], usize)> {
        self.by_column.get(&key).into_iter().flatten().map(|&g| {
            let t = &self.tables[g];
            (g, t.ids.as_slice(), t.origin)
        })
    }

    // Merge sorted new group IDs with each dirty column's previous runs.
    // An untouched column requires a zero shift. Rotate only when every
    // participating column moved by the very same distance.
    fn align(&mut self, columns: &HashMap<TypeId, Box<dyn crate::Erased>>) -> usize {
        let mut inspected = 0;
        for key in &self.dirty {
            let Some(groups) = self.by_column.get(key) else {
                continue;
            };
            let mut old = columns[key].prior_runs().iter().peekable();
            let mut start = 0usize;
            for &g in groups {
                while old.peek().is_some_and(|r| r.group < g) {
                    old.next();
                }
                let delta = old
                    .next_if(|r| r.group == g)
                    .map(|r| start as isize - r.start as isize);
                let t = &mut self.tables[g];
                if t.visits == 0 {
                    self.visited.push(g);
                    t.shift = delta;
                } else if t.shift != delta {
                    t.shift = None;
                }
                t.visits += 1;
                start += t.ids.len();
            }
            inspected += groups.len();
        }
        for g in self.visited.drain(..) {
            let t = &mut self.tables[g];
            let delta = if t.visits == t.keys.len() {
                t.shift.unwrap_or_default()
            } else {
                0
            };
            t.origin = (t.origin as isize + delta).rem_euclid(t.ids.len() as isize) as usize;
            t.visits = 0;
            t.links.dirty = false;
        }
        inspected
    }

    // Distinct columns borrow the same immutable group order. Do all
    // structural work before dispatch and join before publishing any runs.
    fn pack_columns(&self, mut jobs: Vec<&mut dyn crate::Erased>, parallel: bool) {
        #[cfg(target_family = "wasm")]
        let _ = parallel;
        #[cfg(not(target_family = "wasm"))]
        if parallel
            && jobs
                .iter()
                .filter(|job| job.entities().len() >= 65536)
                .nth(1)
                .is_some()
            && let Some(pool) = crate::batch::pool()
        {
            let permit = crate::budget::claim((jobs.len() - 1).min(pool.current_num_threads()));
            if permit.helpers > 0 {
                jobs.sort_unstable_by_key(|c| std::cmp::Reverse(c.entities().len()));
                let mut lanes: Vec<_> = (0..=permit.helpers).map(|_| Vec::new()).collect();
                for (i, col) in jobs.into_iter().enumerate() {
                    lanes[i % (permit.helpers + 1)].push(col);
                }
                let (caller, workers) = lanes.split_first_mut().unwrap_or_else(|| unreachable!());
                let run = |lane: &mut Vec<&mut dyn crate::Erased>| {
                    for col in lane {
                        col.pack(self, None);
                    }
                };
                pool.in_place_scope(|scope| {
                    for lane in workers {
                        let budget = &permit.budget;
                        let run = &run;
                        scope.spawn(move |_| budget.run(|| run(lane)));
                    }
                    run(caller);
                });
                return;
            }
        }
        for col in &mut jobs {
            col.pack(self, None);
        }
    }

    fn dense(&self, key: TypeId) -> bool {
        self.automatic
            .as_ref()
            .map_or_else(|| !self.sparse.contains(&key), |set| set.contains(&key))
    }
    pub(crate) fn edit(&mut self, id: Entity, key: TypeId, added: bool) {
        if self.dense(key) {
            self.pending.push(Edit {
                id,
                component: Some((key, added)),
            });
            self.dirty.insert(key);
        }
    }
    fn location(&self, id: Entity) -> Option<(usize, usize)> {
        let &(group, index) = self.members.get(id.slot)?;
        // Different generations of a recycled slot may be pending together.
        (self.tables.get(group)?.ids.get(index) == Some(&id)).then_some((group, index))
    }
    pub(crate) fn retire(&mut self, id: Entity) {
        if self.location(id).is_some() || !self.pending.is_empty() {
            self.pending.push(Edit {
                id,
                component: None,
            });
        }
    }
    fn touch_group(&mut self, group: usize) {
        if !self.tables[group].links.dirty {
            self.tables[group].links.dirty = true;
            self.dirty.extend(self.tables[group].keys.iter().copied());
        }
    }
    fn destination(&self, from: usize, key: TypeId) -> Option<usize> {
        let edge = self.tables[from]
            .links
            .edges
            .iter()
            .rev()
            .find(|e| e.key == key)?;
        (self.tables[edge.target].links.generation == edge.generation).then_some(edge.target)
    }
    fn connect(&mut self, from: usize, to: usize, key: TypeId) {
        for (source, target) in [(from, to), (to, from)] {
            let generation = self.tables[target].links.generation;
            self.tables[source].links.remember(Edge {
                key,
                target,
                generation,
            });
        }
    }
    fn detach(&mut self, id: Entity, group: usize, index: usize) {
        self.members[id.slot] = VACANT;
        self.touch_group(group);
        let rows = &mut self.tables[group].ids;
        rows.swap_remove(index);
        if let Some(other) = rows.get(index) {
            self.members[other.slot] = (group, index);
        }
        if rows.is_empty() {
            self.signatures.remove(&self.tables[group].keys);
            for key in self.tables[group].keys.iter() {
                if let Some(groups) = self.by_column.get_mut(key) {
                    let index = groups
                        .binary_search(&group)
                        .unwrap_or_else(|_| unreachable!("registered table"));
                    groups.remove(index);
                    if groups.is_empty() {
                        self.by_column.remove(key);
                    }
                }
            }
            // Invalidate incoming edges lazily, even if this slot is reused
            // in this very flush. Outgoing edges belong to the old signature.
            let links = &mut self.tables[group].links;
            links.edges.clear();
            links.generation += 1;
            links.dirty = false;
            self.vacant.push(group);
        }
    }
    fn group(&mut self, keys: &[TypeId]) -> usize {
        if let Some(&g) = self.signatures.get(keys) {
            g
        } else {
            let g = self.vacant.pop().unwrap_or_else(|| {
                self.tables.push(Table::default());
                self.tables.len() - 1
            });
            let table = &mut self.tables[g];
            table.keys = Arc::from(keys);
            table.origin = 0;
            self.signatures.insert(Arc::clone(&table.keys), g);
            for &key in keys {
                let groups = self.by_column.entry(key).or_default();
                let at = groups.partition_point(|&id| id < g);
                groups.insert(at, g);
            }
            g
        }
    }
    fn attach(&mut self, id: Entity, group: usize) {
        let rows = &mut self.tables[group].ids;
        if self.members.len() <= id.slot {
            self.members.resize(id.slot + 1, VACANT);
        }
        self.members[id.slot] = (group, rows.len());
        rows.push(id);
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationStats {
    pub entities: usize,
    pub columns: usize,
    /// Candidate positions checked during physical alignment.
    pub inspected_rows: usize,
    /// Live column/table intersections examined to repair the layout.
    pub inspected_runs: usize,
    /// Single-component changes resolved by a live cached neighbor.
    pub transition_hits: usize,
    /// Single-component changes that needed a signature lookup or removal.
    pub transition_misses: usize,
    pub archetypes: usize,
}

pub(crate) type LayoutRequest<'a> = (
    &'a [crate::query::Access],
    Option<crate::BatchingStrategy>,
    Option<&'a crate::filter::Pattern>,
);

impl World {
    /// Explicitly group by component signature at a loading boundary.
    /// Subsequent structural changes migrate at schedule boundaries.
    pub fn pack_archetypes(&mut self, sparse: &[TypeId]) -> PackingStats {
        self.build_layout(
            Layout {
                sparse: sparse.iter().copied().collect(),
                ..Default::default()
            },
            false,
        )
    }
    fn build_layout(&mut self, mut layout: Layout, parallel: bool) -> PackingStats {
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
        layout.members.resize(self.slots.len(), VACANT);
        if columns.len() <= 64 {
            // A mask avoids allocating a Vec of component IDs per entity.
            let mut common = 0u64;
            let mut ordered = None;
            for (i, ty) in columns.iter().enumerate() {
                let ids = self.columns[ty].entities();
                if ids.len() == self.len() {
                    common |= 1u64 << i;
                    // Generations increase on every spawn, including slot
                    // reuse. A covering, sorted column is creation order.
                    if ordered.is_none() && ids.is_sorted_by_key(|id| id.generation) {
                        ordered = Some(ids);
                    }
                }
            }
            let mut masks = vec![common; self.slots.len()];
            for (i, ty) in columns.iter().enumerate() {
                let bit = 1u64 << i;
                if common & bit == 0 {
                    for id in self.columns[ty].entities() {
                        masks[id.slot] |= bit;
                    }
                }
            }
            // Most games have a small number of simultaneously requested
            // columns. Directly map common masks, including alternating tags.
            let mut small = if columns.len() <= 12 {
                vec![usize::MAX; 1 << columns.len()]
            } else {
                Vec::new()
            };
            let mut large = HashMap::new();
            let mut keys = Vec::new();
            let attach = |id: Entity| {
                let mask = masks[id.slot];
                if mask == 0 {
                    return;
                }
                let index = if small.is_empty() {
                    large.entry(mask).or_insert(usize::MAX)
                } else {
                    &mut small[mask as usize]
                };
                if *index == usize::MAX {
                    keys.clear();
                    let mut bits = mask;
                    while bits != 0 {
                        keys.push(columns[bits.trailing_zeros() as usize]);
                        bits &= bits - 1;
                    }
                    *index = layout.group(&keys);
                }
                layout.attach(id, *index);
            };
            if let Some(ids) = ordered {
                ids.iter().copied().for_each(attach);
            } else {
                self.entities().for_each(attach);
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
        let jobs = self
            .columns
            .iter_mut()
            .filter(|(ty, _)| layout.dense(**ty))
            .map(|(_, col)| col.as_mut())
            .collect();
        layout.pack_columns(jobs, parallel);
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
        self.prepare_wave(false, std::iter::once((access, strategy, None)));
    }

    /// All eligible queries in a wave contribute to a single layout build.
    pub(crate) fn prepare_wave<'a>(
        &mut self,
        parallel: bool,
        requests: impl Iterator<Item = LayoutRequest<'a>>,
    ) {
        if !self.auto_packing {
            return;
        }
        let existing = match &self.layout {
            Some(layout) => match &layout.automatic {
                Some(keys) => Some(keys),
                None => return,
            },
            None => None,
        };
        let mut next = None;
        for (access, strategy, extra) in requests {
            if access.is_empty()
                || (access.len() < 2 && extra.is_none())
                || access.iter().any(|a| a.change.is_some())
            {
                continue;
            }
            if let Some(strategy) = strategy
                && !self
                    .columns
                    .get(&access[0].id)
                    .is_some_and(|col| strategy.worth_splitting(col.entities().len()))
            {
                continue;
            }
            let mut request = |key| {
                if !existing.is_some_and(|e| e.contains(&key)) {
                    next.get_or_insert_with(|| existing.cloned().unwrap_or_default())
                        .insert(key);
                }
            };
            for a in access {
                request(a.id);
            }
            if let Some(extra) = extra {
                for &(key, _) in extra.0.iter().flatten() {
                    request(key);
                }
            }
        }
        if let Some(active) = next {
            self.build_layout(
                Layout {
                    automatic: Some(active),
                    ..Default::default()
                },
                parallel,
            );
        }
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
        let mut pending = std::mem::take(&mut layout.pending);
        if !pending.is_sorted_by_key(|e| e.id) {
            // Preserve insert/remove order for the same entity.
            pending.sort_by_key(|e| e.id);
        }
        let mut keys = Vec::new();
        let mut edits = std::mem::take(&mut layout.holes);
        for changes in pending.chunk_by(|a, b| a.id == b.id) {
            let id = changes[0].id;
            let previous = layout.location(id);
            if let Some((group, row)) = previous {
                edits.push((group, row));
            }
            let single = match (previous, changes) {
                (
                    Some((from, _)),
                    [
                        Edit {
                            component: Some((key, _)),
                            ..
                        },
                    ],
                ) => Some((from, *key)),
                _ => None,
            };
            let cached = single.and_then(|(from, key)| layout.destination(from, key));
            if cached.is_some() {
                stats.transition_hits += 1;
            } else {
                stats.transition_misses += usize::from(single.is_some());
                keys.clear();
                if let Some((group, _)) = previous {
                    keys.extend_from_slice(&layout.tables[group].keys);
                }
                // Coalesced edits may cancel. Never cache intermediate signatures.
                for edit in changes {
                    let Some((key, added)) = edit.component else {
                        keys.clear();
                        break;
                    };
                    match (keys.binary_search(&key), added) {
                        (Err(at), true) => keys.insert(at, key),
                        (Ok(at), false) => {
                            keys.remove(at);
                        }
                        _ => {}
                    }
                }
                if previous.is_some_and(|(g, _)| layout.tables[g].keys.as_ref() == keys)
                    || (previous.is_none() && keys.is_empty())
                {
                    continue;
                }
            }
            if let Some((from, row)) = previous {
                layout.detach(id, from, row);
            }
            if let Some(group) = cached.or_else(|| (!keys.is_empty()).then(|| layout.group(&keys)))
            {
                if cached.is_none()
                    && let Some((from, key)) = single
                    && !layout.tables[from].ids.is_empty()
                {
                    layout.connect(from, group, key);
                }
                layout.touch_group(group);
                edits.push((group, layout.tables[group].ids.len()));
                layout.attach(id, group);
            }
            stats.entities += 1;
        }

        pending.clear();
        // Retain scratch space for steady ticks, without pinning the memory
        // from a level-sized spawn or despawn burst.
        if pending.capacity() <= 8192 {
            layout.pending = pending;
        }
        edits.sort_unstable();
        edits.dedup();
        stats.inspected_runs = layout.align(&self.columns);
        stats.columns = layout.dirty.len();
        stats.archetypes = layout.signatures.len();
        for id in &layout.dirty {
            if let Some(col) = self.columns.get_mut(id) {
                col.unpack();
            }
        }
        for id in std::mem::take(&mut layout.dirty) {
            if let Some(col) = self.columns.get_mut(&id) {
                stats.inspected_rows += col.pack(layout, Some(&edits));
            }
        }
        edits.clear();
        if edits.capacity() <= 8192 {
            layout.holes = edits;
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

#[cfg(all(test, feature = "derive"))]
mod tests {
    use crate::*;
    #[derive(Component, Debug)]
    struct Position(usize);
    #[derive(Component, Debug)]
    struct Speed(usize);
    #[derive(Component, Debug)]
    struct Other;
    #[derive(Debug)]
    struct Bit<const N: usize>;
    impl<const N: usize> Component for Bit<N> {}

    #[test]
    fn local_repair_skips_unrelated_tables_and_indexes_recycled_groups() {
        let mut world = World::new();
        for mask in 0..256 {
            let id = world.spawn((Other,));
            macro_rules! markers {($($n:literal),*)=>{$(if mask&(1<<$n)!=0{world.insert(id,Bit::<$n>).unwrap();})*}}
            markers!(0, 1, 2, 3, 4, 5, 6, 7);
        }
        let a = world.spawn((Position(1),));
        let b = world.spawn((Position(2), Speed(5)));
        let c = world.spawn((Position(3),));
        assert_eq!(world.pack_archetypes(&[]).archetypes, 258);
        world.insert(a, Speed(8)).unwrap();
        let stats = world.flush_archetypes();
        assert_eq!((stats.columns, stats.inspected_runs), (2, 3));
        world.remove::<Speed>(a);
        world.remove::<Speed>(b);
        let removed = world.flush_archetypes();
        assert_eq!((removed.archetypes, removed.inspected_runs), (257, 1));
        world.insert(c, Bit::<9>).unwrap();
        world.flush_archetypes();
        world.insert(a, Speed(10)).unwrap();
        let again = world.flush_archetypes();
        assert_eq!(again.inspected_runs, 4);
        assert_eq!(
            world.for_each_read::<(Read<Position>, Read<Speed>)>(|id, (p, s)| {
                assert_eq!((id, p.0, s.0), (a, 1, 10));
            }),
            Ok(1)
        );
        assert_eq!(world.query::<Other>().count(), 256);
        assert_eq!(world.query::<Bit<9>>().count(), 1);
    }

    #[test]
    fn parallel_prewarm_matches_creation_order_after_reuse_and_reverse_insertion() {
        let mut w = World::new();
        let mut ids: Vec<_> = (0..65539).map(|i| w.spawn((Position(i),))).collect();
        assert!(w.despawn(ids.remove(1)));
        ids.push(w.spawn((Position(65539),)));
        for &id in ids.iter().rev() {
            let i = w.get::<Position>(id).unwrap().0;
            w.insert(id, Speed(i * 2)).unwrap();
            if i.is_multiple_of(3) {
                w.insert(id, Other).unwrap();
            }
        }
        type Moving = (Read<Position>, Read<Speed>, Optional<Other>);
        let before = w.revision();
        let mut s = Schedule::new();
        s.set_execution(Execution::Parallel);
        s.each::<Moving>("move", &[], |_, _, _| {
            panic!("prepare must not invoke callbacks")
        });
        s.prepare(&mut w).unwrap();
        if !cfg!(target_family = "wasm") {
            assert_eq!(w.query_plan::<Moving>().unwrap().dense_runs, Some(2));
        }
        assert_eq!(w.revision(), before);
        let verify = |w: &World| {
            let mut actual = Vec::new();
            w.for_each_read::<Moving>(|id, (p, v, t)| {
                assert_eq!(p.0 * 2, v.0);
                assert_eq!(t.is_some(), p.0.is_multiple_of(3));
                actual.push(id);
            })
            .unwrap();
            actual
        };
        let first = verify(&w);
        w.pack_archetypes(&[]);
        if !cfg!(target_family = "wasm") {
            assert_eq!(verify(&w), first);
        }
        assert!(w.entities().eq(ids));
        assert_eq!(w.changed::<Position>(before).count(), 0);
    }

    #[test]
    fn packed_windows_preserve_lazy_mutation_and_stamps_when_unwinding() {
        let mut w = World::new();
        for i in 0..131 {
            let id = w.spawn((Position(i), Speed(i)));
            if i % 2 == 0 {
                w.insert(id, Other).unwrap();
            }
        }
        w.pack_archetypes(&[]);
        let before = w.revision();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            w.for_each::<(Write<Speed>, Write<Position>, Optional<Other>)>(
                |_, (mut s, mut p, o)| {
                    if o.is_some() {
                        s.0 += 1;
                    }
                    if p.0 == 3 {
                        p.0 += 1;
                        panic!("stop here");
                    }
                },
            )
            .unwrap();
        }));
        assert!(done.is_err());
        assert_eq!(w.changed::<Speed>(before).count(), 66);
        assert_eq!(w.changed::<Position>(before).count(), 1);
    }
}
