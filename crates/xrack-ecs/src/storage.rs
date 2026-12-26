use super::{Component, ComponentInfo, Entity};
use std::{any::Any, collections::VecDeque};

pub(crate) const PAGE: usize = 64;
const REMOVALS: usize = 256;

// Only the coordinator updates page summaries. Per-row revisions remain
// authoritative, including on panic and skipped mutable dereferences.
#[derive(Default)]
pub(crate) struct Page(u64);
impl Page {
    pub fn touch(&mut self, revision: u64) {
        self.0 = revision;
    }
    fn newer(&self, since: u64) -> bool {
        self.0 > since
    }
}

// Share the page summary between World::changed and typed query drivers.
// Fully mutable traversals conservatively expose every page. A page hit
// still needs an exact row stamp check.
pub(crate) fn changed_blocks<'a>(
    stamps: &'a [u64],
    (bulk, pages): (u64, &'a [Page]),
    since: u64,
) -> impl Iterator<Item = (usize, &'a [u64])> {
    stamps
        .chunks(PAGE)
        .enumerate()
        .filter(move |(i, _)| bulk > since || pages[*i].newer(since))
        .map(|(i, part)| (i * PAGE, part))
}

pub(crate) trait Erased: Any + Send + Sync {
    fn lend<'a>(
        &'a mut self,
        requests: &[crate::disjoint::Request],
        lanes: &mut [Vec<crate::disjoint::Part<'a>>; 2],
        revision: Option<u64>,
    ) -> &'a mut u64;
    fn entities(&self) -> &[Entity];
    fn pack(
        &mut self,
        groups: &[Vec<Entity>],
        repair: Option<&crate::archetype::Repair<'_>>,
    ) -> usize;
    fn runs(&self) -> &[crate::archetype::Run];
    fn prior_runs(&self) -> &[crate::archetype::Run];
    fn unpack(&mut self);
    fn ticks(&self, kind: crate::query::Change) -> (u64, &[u64]);
    fn change_index(&self) -> (u64, &[Page]);
    fn position(&self, id: Entity) -> Option<usize>;
    fn usage(&self) -> crate::ComponentUsage;
    fn recycle(&mut self);
    fn erase(&mut self, id: Entity, revision: u64);
    fn info(&self, id: Entity) -> Option<ComponentInfo>;
}

// Sparse slot -> packed index. Always compare the complete handle on lookup,
// including the world and generation, even for read-only secondary joins.
pub(crate) struct Column<T> {
    sparse: Vec<usize>,
    slot_aligned: bool,
    pub ids: Vec<Entity>,
    pub data: Vec<T>,
    pub added: Vec<u64>,
    pub changed: Vec<u64>,
    pub pages: Vec<Page>,
    bulk: u64,
    runs: Vec<crate::archetype::Run>,
    runs_valid: bool,
    // Rows above this watermark may have participated in swap removal.
    tail: usize,
    removed: VecDeque<(u64, Entity)>,
    lost_through: u64,
    // High water marks let readers skip unrelated simulation work. Empty
    // columns retain membership so removing the last row stays observable.
    pub membership: u64,
    pub last_write: u64,
}

impl<T> Default for Column<T> {
    fn default() -> Self {
        Self {
            sparse: vec![],
            slot_aligned: true,
            ids: vec![],
            data: vec![],
            added: vec![],
            changed: vec![],
            pages: vec![],
            bulk: 0,
            runs: vec![],
            runs_valid: false,
            tail: usize::MAX,
            removed: VecDeque::new(),
            lost_through: 0,
            membership: 0,
            last_write: 0,
        }
    }
}

impl<T> Column<T> {
    pub(crate) fn runs(&self) -> &[crate::archetype::Run] {
        if self.runs_valid { &self.runs } else { &[] }
    }
    fn place(&mut self, id: Entity, next: usize) {
        let src = self.sparse[id.slot];
        if src == next {
            return;
        }
        self.slot_aligned = false;
        self.ids.swap(src, next);
        self.data.swap(src, next);
        self.added.swap(src, next);
        self.changed.swap(src, next);
        self.sparse[self.ids[src].slot] = src;
        self.sparse[id.slot] = next;
        self.pages[src / PAGE].touch(self.last_write);
        self.pages[next / PAGE].touch(self.last_write);
    }
    pub fn index(&self, id: Entity) -> Option<usize> {
        // A common dense column maps slot to row directly. Keep the
        // generation check and the sparse index for O(1) swap removal.
        let i = if self.slot_aligned {
            id.slot
        } else {
            *self.sparse.get(id.slot)?
        };
        (self.ids.get(i) == Some(&id)).then_some(i)
    }
    pub fn get(&self, id: Entity) -> Option<&T> {
        self.index(id).map(|i| &self.data[i])
    }
    pub fn get_mut(&mut self, id: Entity, revision: u64) -> Option<&mut T> {
        let i = self.index(id)?;
        self.last_write = revision;
        self.changed[i] = revision;
        self.pages[i / PAGE].touch(revision);
        Some(&mut self.data[i])
    }
    pub fn insert(&mut self, id: Entity, value: T, revision: u64) -> Option<T> {
        if let Some(previous) = self.get_mut(id, revision) {
            return Some(std::mem::replace(previous, value));
        }
        if id.slot >= self.sparse.len() {
            self.sparse.resize(id.slot + 1, usize::MAX);
        }
        self.runs_valid = false;
        self.slot_aligned &= id.slot == self.ids.len();
        self.sparse[id.slot] = self.ids.len();
        self.membership = revision;
        self.last_write = revision;
        self.ids.push(id);
        self.data.push(value);
        self.added.push(revision);
        self.changed.push(revision);
        let page = (self.ids.len() - 1) / PAGE;
        if self.pages.len() == page {
            self.pages.push(Page::default());
        }
        self.pages[page].touch(revision);
        None
    }
    pub fn remove(&mut self, id: Entity, revision: u64) -> Option<T> {
        let i = self.index(id)?;
        self.membership = revision;
        self.runs_valid = false;
        self.tail = self.tail.min(self.ids.len() - 1);
        self.sparse[id.slot] = usize::MAX;
        self.ids.swap_remove(i);
        self.added.swap_remove(i);
        self.changed.swap_remove(i);
        if self.removed.len() == REMOVALS
            && let Some((old, _)) = self.removed.pop_front()
        {
            self.lost_through = old;
        }
        self.removed.push_back((revision, id));
        // A swap can move a still-unconsumed write across a page boundary.
        self.pages[i / PAGE].touch(revision);
        self.pages.truncate(self.ids.len().div_ceil(PAGE));
        if let Some(next) = self.ids.get(i) {
            self.slot_aligned = false;
            self.sparse[next.slot] = i;
        }
        Some(self.data.swap_remove(i))
    }
    pub fn removals(&self, since: u64) -> Option<impl Iterator<Item = Entity> + '_> {
        (since >= self.lost_through).then(|| {
            self.removed
                .iter()
                .rev()
                .take_while(move |(r, _)| *r > since)
                .map(|(_, id)| *id)
        })
    }
    // A dense query marks the column once instead of touching a shared
    // page for each mutable dereference. For a sparse lead, mark just the
    // candidate pages before handing out disjoint slices.
    pub fn prepare_write(&mut self, revision: u64, selected: Option<&[usize]>) {
        if let Some(indices) = selected {
            for &i in indices {
                self.pages[i / PAGE].touch(revision);
            }
        } else {
            self.bulk = revision;
        }
    }
    pub fn since(&self, since: u64, added: bool) -> impl Iterator<Item = (Entity, &T)> {
        let stamps = if added { &self.added } else { &self.changed };
        changed_blocks(stamps, (self.bulk, &self.pages), since).flat_map(move |(start, part)| {
            let ids = &self.ids[start..start + part.len()];
            let data = &self.data[start..start + part.len()];
            part.iter()
                .enumerate()
                .filter(move |(_, stamp)| **stamp > since)
                .map(move |(j, _)| (ids[j], &data[j]))
        })
    }
    pub fn iter(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.ids.iter().copied().zip(&self.data)
    }
    pub fn matching_mut<'a, U: 'a>(
        &'a mut self,
        revision: u64,
        mut select: impl FnMut(Entity) -> Option<U> + 'a,
    ) -> impl Iterator<Item = (Entity, &'a mut T, U)> + 'a {
        let last = &mut self.last_write;
        self.bulk = revision;
        self.ids
            .iter()
            .copied()
            .zip(self.data.iter_mut().zip(&mut self.changed))
            .filter_map(move |(id, (item, tick))| {
                let value = select(id)?;
                *tick = revision;
                *last = revision;
                Some((id, item, value))
            })
    }
}

impl<T: Component> Erased for Column<T> {
    fn lend<'a>(
        &'a mut self,
        requests: &[crate::disjoint::Request],
        lanes: &mut [Vec<crate::disjoint::Part<'a>>; 2],
        revision: Option<u64>,
    ) -> &'a mut u64 {
        crate::disjoint::lend(self, requests, lanes, revision)
    }
    fn change_index(&self) -> (u64, &[Page]) {
        (self.bulk, &self.pages)
    }
    fn ticks(&self, kind: crate::query::Change) -> (u64, &[u64]) {
        match kind {
            crate::query::Change::Written => (self.last_write, &self.changed),
            crate::query::Change::Added => (self.membership, &self.added),
        }
    }
    fn runs(&self) -> &[crate::archetype::Run] {
        self.runs()
    }
    fn prior_runs(&self) -> &[crate::archetype::Run] {
        &self.runs
    }
    fn unpack(&mut self) {
        self.runs_valid = false;
    }
    fn pack(
        &mut self,
        groups: &[Vec<Entity>],
        repair: Option<&crate::archetype::Repair<'_>>,
    ) -> usize {
        let old = std::mem::take(&mut self.runs);
        self.runs.reserve(old.len());
        let mut start = 0;
        let mut inspected = 0;
        for (group, ids) in groups.iter().enumerate() {
            if ids.is_empty() || self.index(ids[0]).is_none() {
                continue;
            }
            let run = crate::archetype::Run {
                group,
                start,
                len: ids.len(),
                origin: repair.map_or(0, |plan| plan.origins[group]),
            };
            self.runs.push(run);
            if let Some(plan) = repair
                && let Ok(idx) = old.binary_search_by_key(&group, |r| r.group)
            {
                let before = old[idx];
                // Both cyclic mappings are linear between these boundaries.
                // A stable interval only needs its explicit holes repaired.
                let mut cuts = [
                    0,
                    run.origin,
                    before.origin.min(run.len),
                    before.len.min(run.len),
                    run.len,
                ];
                cuts.sort_unstable();
                for segment in cuts.windows(2) {
                    let (lo, hi) = (segment[0], segment[1]);
                    if lo == hi {
                        continue;
                    }
                    let at = run.physical(lo);
                    let stable = if lo < before.len && before.physical(lo) == at {
                        (hi - lo).min(self.tail.saturating_sub(at))
                    } else {
                        0
                    };
                    let from = plan.edits.partition_point(|&p| p < (group, lo));
                    let to = plan.edits.partition_point(|&p| p < (group, lo + stable));
                    for &(_, row) in &plan.edits[from..to] {
                        self.place(ids[row], at + (row - lo));
                        inspected += 1;
                    }
                    for (n, &id) in ids[lo + stable..hi].iter().enumerate() {
                        self.place(id, at + stable + n);
                    }
                    inspected += hi - lo - stable;
                }
            } else {
                for (i, &id) in ids.iter().enumerate() {
                    self.place(id, run.physical(i));
                }
                inspected += ids.len();
            }
            debug_assert!(
                self.ids[start..start + ids.len()]
                    .iter()
                    .eq(ids[run.origin..].iter().chain(&ids[..run.origin]))
            );
            start += ids.len();
        }
        debug_assert_eq!(start, self.ids.len());
        if repair.is_none() {
            self.slot_aligned = self.ids.iter().enumerate().all(|(i, id)| id.slot == i);
        }
        self.tail = usize::MAX;
        self.runs_valid = true;
        inspected
    }
    fn entities(&self) -> &[Entity] {
        &self.ids
    }
    fn position(&self, id: Entity) -> Option<usize> {
        self.index(id)
    }
    fn usage(&self) -> crate::ComponentUsage {
        use std::mem::size_of;
        crate::ComponentUsage {
            name: std::any::type_name::<T>(),
            rows: self.data.len(),
            live_bytes: self.data.len() * size_of::<T>(),
            reserved_bytes: self.data.capacity().saturating_mul(size_of::<T>()),
            index_bytes: self.sparse.capacity() * size_of::<usize>()
                + self.ids.capacity() * size_of::<Entity>()
                + self.pages.capacity() * size_of::<Page>()
                + self.runs.capacity() * size_of::<crate::archetype::Run>()
                + self.removed.capacity() * size_of::<(u64, Entity)>()
                + (self.added.capacity() + self.changed.capacity()) * size_of::<u64>(),
            last_write: self.last_write,
        }
    }
    fn recycle(&mut self) {
        self.data.clear();
        self.ids.clear();
        self.sparse.clear();
        self.slot_aligned = true;
        self.added.clear();
        self.changed.clear();
        self.pages.clear();
        self.bulk = 0;
        self.runs.clear();
        self.runs_valid = false;
        self.tail = usize::MAX;
        self.removed.clear();
        self.lost_through = 0;
        self.membership = 0;
        self.last_write = 0;
    }
    fn erase(&mut self, id: Entity, revision: u64) {
        self.remove(id, revision);
    }
    fn info(&self, id: Entity) -> Option<ComponentInfo> {
        self.index(id).map(|_| ComponentInfo::of::<T>())
    }
}
