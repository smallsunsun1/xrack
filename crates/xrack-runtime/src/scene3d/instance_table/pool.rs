//! A dense, bounded table with stable logical handles. Publishing never
//! changes old snapshots held by picking, rendering or a sibling viewport.
use super::{
    Arc, Color, HashMap, InstancePlacement, InstanceSource, InstanceTable3D, InstanceTableRow,
    OnceLock, Range, RowKey, SourceRows,
};
use crate::model::next_model_id;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceHandle3D(RowKey);

#[derive(Debug)]
pub(super) struct Revision {
    pub(super) lineage: u64,
    pub(super) previous: u64,
    pub(super) ranges: Vec<Range<usize>>,
}

// Keep page payloads small enough for an isolated transform edit. Bounds
// travel with each page so validating a moving parent never scans all rows.
const PAGE: usize = 32;
type Bounds = [[f32; 3]; 2];
const EMPTY: Bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
fn include(bounds: &mut Bounds, point: [f32; 3]) {
    for (axis, value) in point.into_iter().enumerate() {
        bounds[0][axis] = bounds[0][axis].min(value);
        bounds[1][axis] = bounds[1][axis].max(value);
    }
}
pub(super) fn extrema<'a>(rows: impl Iterator<Item = &'a InstancePlacement>) -> Bounds {
    let mut bounds = EMPTY;
    for row in rows {
        include(&mut bounds, row.transform.origin.into());
    }
    bounds
}
#[derive(Debug)]
struct Page {
    values: Box<[(RowKey, InstancePlacement)]>,
    bounds: Bounds,
}

#[derive(Debug)]
pub(in crate::scene3d) struct Pages {
    pages: Vec<Arc<Page>>,
    pub(super) len: usize,
    pub(super) bounds: Bounds,
}
impl Pages {
    pub(super) fn row(&self, i: usize) -> Option<&(RowKey, InstancePlacement)> {
        self.pages.get(i / PAGE)?.values.get(i % PAGE)
    }
    pub(super) fn placement(&self, i: usize) -> &InstancePlacement {
        &self.pages[i / PAGE].values[i % PAGE].1
    }
    fn publish(pool: &InstancePool3D, dirty: &[Range<usize>]) -> Arc<Self> {
        let len = pool.rows.len();
        let mut pages = Vec::with_capacity(len.div_ceil(PAGE));
        let mut bounds = EMPTY;
        let mut changes = dirty.iter().peekable();
        for start in (0..len).step_by(PAGE) {
            let end = (start + PAGE).min(len);
            while changes.next_if(|range| range.end <= start).is_some() {}
            let changed = changes.peek().is_some_and(|range| range.start < end);
            let page = if !changed
                && let Some(InstanceSource::Paged(previous)) = &pool.snapshot.source
                && let Some(page) = previous.pages.get(start / PAGE)
                && page.values.len() == end - start
            {
                page.clone()
            } else {
                Arc::new(Page {
                    values: pool.keys[start..end]
                        .iter()
                        .copied()
                        .zip(pool.rows[start..end].iter().copied())
                        .collect(),
                    bounds: extrema(pool.rows[start..end].iter()),
                })
            };
            include(&mut bounds, page.bounds[0]);
            include(&mut bounds, page.bounds[1]);
            pages.push(page);
        }
        Arc::new(Self { pages, len, bounds })
    }
}

/// Dynamic rigid transforms. Handles survive compaction and are never recycled.
pub struct InstancePool3D {
    lineage: u64,
    next: u64,
    rows: Vec<InstancePlacement>,
    keys: Vec<RowKey>,
    slots: HashMap<RowKey, usize>,
    dirty: std::collections::BTreeSet<usize>,
    snapshot: InstanceTable3D,
}

impl Default for InstancePool3D {
    fn default() -> Self {
        Self {
            lineage: next_model_id(),
            next: 0,
            rows: Vec::new(),
            keys: Vec::new(),
            slots: HashMap::new(),
            dirty: Default::default(),
            snapshot: Default::default(),
        }
    }
}

impl InstancePool3D {
    // Material state and winding must remain identical across recycled slots.
    fn pose(row: InstanceTableRow) -> Option<InstancePlacement> {
        if row.color != Color(0xffffffff)
            || row.data != [0.; 4]
            || [row.scale.x, row.scale.y, row.scale.z]
                .iter()
                .any(|v| *v <= 0.)
        {
            return None;
        }
        row.placement()
    }

    /// Validate without publishing or consuming a handle. Batch producers
    /// preflight every input before changing any of their pools.
    pub fn accepts(row: InstanceTableRow) -> bool {
        Self::pose(row).is_some()
    }

    /// Capacity after distinct live handles are removed, then new rows added.
    pub fn can_resize(&self, removed: usize, added: usize) -> bool {
        self.rows
            .len()
            .checked_sub(removed)
            .and_then(|n| n.checked_add(added))
            .is_some_and(|n| n <= crate::scene3d::MAX_MESH_INSTANCES)
            && self.next.checked_add(added as u64).is_some()
    }

    /// Accepts positive scales, white tint and zero custom data. Invalid poses
    /// and insertions beyond MAX_MESH_INSTANCES leave the table unchanged.
    pub fn insert(&mut self, row: InstanceTableRow) -> Option<InstanceHandle3D> {
        let index = self.rows.len();
        if index >= crate::scene3d::MAX_MESH_INSTANCES {
            return None;
        }
        let placement = Self::pose(row)?;
        let key = RowKey {
            model: self.lineage,
            row: self.next,
            scope: 0,
        };
        self.next = self.next.checked_add(1)?;
        self.keys.push(key);
        self.rows.push(placement);
        self.slots.insert(key, index);
        self.dirty.insert(index);
        Some(InstanceHandle3D(key))
    }

    pub fn index(&self, handle: InstanceHandle3D) -> Option<usize> {
        self.slots.get(&handle.0).copied()
    }
    pub fn handle(&self, index: usize) -> Option<InstanceHandle3D> {
        self.keys.get(index).copied().map(InstanceHandle3D)
    }
    /// Returns false for a stale handle or unsupported pose.
    pub fn update(&mut self, handle: InstanceHandle3D, row: InstanceTableRow) -> bool {
        let Some(index) = self.index(handle) else {
            return false;
        };
        let Some(placement) = Self::pose(row) else {
            return false;
        };
        if self.rows[index] != placement {
            self.rows[index] = placement;
            self.dirty.insert(index);
        }
        true
    }
    /// Move the last row into the removed slot. Drawing indices are transient.
    pub fn remove(&mut self, handle: InstanceHandle3D) -> bool {
        let Some(index) = self.slots.remove(&handle.0) else {
            return false;
        };
        self.keys.swap_remove(index);
        self.rows.swap_remove(index);
        if index < self.keys.len() {
            self.slots.insert(self.keys[index], index);
            self.dirty.insert(index);
        }
        self.dirty.remove(&self.keys.len());
        true
    }
    /// Publish once per batch. Only the previous revision ID is retained.
    pub fn snapshot(&mut self) -> InstanceTable3D {
        if self.snapshot.is_loaded()
            && self.rows.len() == self.snapshot.len()
            && self.dirty.is_empty()
        {
            return self.snapshot.clone();
        }
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for i in std::mem::take(&mut self.dirty) {
            if let Some(r) = ranges.last_mut()
                && r.end == i
            {
                r.end += 1;
            } else {
                ranges.push(i..i + 1);
            }
        }
        let pages = Pages::publish(self, &ranges);
        let mut next = InstanceTable3D::new(InstanceSource::Paged(pages.clone()));
        next.revision = Some(Arc::new(Revision {
            lineage: self.lineage,
            previous: self.snapshot.id,
            ranges,
        }));
        next.source_rows = Some(Arc::new(SourceRows {
            keys: super::Keys::Pages(pages),
            indices: OnceLock::new(),
        }));
        self.snapshot = next.clone();
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ListModel;
    #[test]
    fn pages_survive_middle_edits_tail_compaction_and_slices() {
        fn pages(table: &InstanceTable3D) -> &Pages {
            let Some(InstanceSource::Paged(pages)) = &table.source else {
                panic!()
            };
            pages
        }
        let mut pool = InstancePool3D::default();
        for _ in 0..PAGE * 3 + 1 {
            pool.insert(Default::default()).unwrap();
        }
        let a = pool.snapshot();
        let handle = pool.handle(PAGE + 1).unwrap();
        let pose = InstanceTableRow {
            position: crate::Point3D::new(7., 0., 0.),
            ..Default::default()
        };
        assert!(pool.update(handle, pose));
        let b = pool.snapshot();
        for i in 0..4 {
            assert_eq!(
                Arc::ptr_eq(&pages(&a).pages[i], &pages(&b).pages[i]),
                i != 1
            );
        }
        assert_eq!(pages(&a).bounds[1][0], 0.);
        assert_eq!(pages(&b).bounds[1][0], 7.);
        let window = b.slice(PAGE as i64 - 1, 4);
        assert_eq!(window.index_of_key(handle.0), Some(2));
        assert_eq!(window.row_key(2), handle.0);
        assert!(pool.remove(handle));
        let c = pool.snapshot();
        assert_eq!(pages(&c).pages.len(), 3);
        assert_eq!(pages(&c).bounds[1][0], 0.);
        assert_eq!(c.row_key(PAGE + 1), a.row_key(PAGE * 3));
        assert_eq!(window.row_key(2), handle.0);
        assert!(pool.remove(pool.handle(PAGE * 3 - 1).unwrap()));
        let d = pool.snapshot();
        assert_eq!(pages(&d).pages[2].values.len(), PAGE - 1);
        assert!(pages(&d).row(PAGE * 3 - 1).is_none());
    }
    #[test]
    fn swap_keeps_keys_and_does_not_revive_old_handles() {
        let mut pool = InstancePool3D::default();
        let mut fresh = || pool.insert(InstanceTableRow::default()).unwrap();
        let [a, b, c, d] = [fresh(), fresh(), fresh(), fresh()];
        let before = pool.snapshot();
        assert!(pool.remove(b));
        assert_eq!(pool.index(d), Some(1));
        assert!(!pool.remove(b));
        assert!(!pool.update(b, InstanceTableRow::default()));
        assert!(!InstancePool3D::default().remove(a));
        assert!(pool.update(
            c,
            InstanceTableRow {
                position: crate::Point3D::new(1., 0., 0.),
                ..Default::default()
            }
        ));
        let after = pool.snapshot();
        let change = after.revision.as_ref().unwrap();
        assert_eq!(change.previous, before.id);
        assert_eq!(change.ranges.len(), 1);
        assert_eq!(change.ranges[0], 1..3);
        assert_eq!(before.row_key(3), after.row_key(1));
        assert_eq!(before.index_of_key(b.0), Some(1));
        assert_eq!(after.index_of_key(b.0), None);
        assert_eq!(after.id, pool.snapshot().id);
        assert!(pool.remove(c));
        let other = pool.insert(InstanceTableRow::default()).unwrap();
        assert_ne!(c, other);
        assert!(!pool.update(
            other,
            InstanceTableRow {
                color: Color(0),
                ..Default::default()
            }
        ));
        assert_eq!(pool.handle(2), Some(other));
    }
}
