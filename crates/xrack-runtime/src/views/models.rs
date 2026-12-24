//! Host-side projections use the same row keys as the DSL views.
use crate::{ChangeSignal, Property, RowKey, VecModel};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::atomic::{AtomicU64, Ordering as MemoryOrder},
};

pub trait ModelSource<T> {
    fn model(&self) -> VecModel<T>;
}
impl<T> ModelSource<T> for VecModel<T> {
    fn model(&self) -> VecModel<T> {
        self.clone()
    }
}
impl<T, M: ModelSource<T>> ModelSource<T> for std::rc::Rc<M> {
    fn model(&self) -> VecModel<T> {
        (**self).model()
    }
}

pub struct FilterModel<T>(Property<VecModel<T>>);
impl<T: Clone + 'static> FilterModel<T> {
    pub fn new(
        source: impl ModelSource<T> + 'static,
        include: impl Fn(&T) -> bool + 'static,
    ) -> Self {
        Self(Property::new(Some(Box::new(move || {
            source.model().filtered(&include)
        }))))
    }
}
impl<T> ModelSource<T> for FilterModel<T> {
    fn model(&self) -> VecModel<T> {
        self.0.get(VecModel::default)
    }
}
pub struct SortModel<T>(Property<VecModel<T>>);
impl<T: Clone + 'static> SortModel<T> {
    pub fn new(
        source: impl ModelSource<T> + 'static,
        compare: impl Fn(&T, &T) -> Ordering + 'static,
    ) -> Self {
        Self(Property::new(Some(Box::new(move || {
            source.model().sorted(false, &compare)
        }))))
    }
}
impl<T> ModelSource<T> for SortModel<T> {
    fn model(&self) -> VecModel<T> {
        self.0.get(VecModel::default)
    }
}

#[derive(Default)]
pub struct SelectionModel {
    keys: BTreeSet<RowKey>,
    changed: ChangeSignal,
}
impl SelectionModel {
    pub fn set(&mut self, key: RowKey, selected: bool) {
        if if selected {
            self.keys.insert(key)
        } else {
            self.keys.remove(&key)
        } {
            self.changed.notify();
        }
    }
    pub fn contains(&self, key: RowKey) -> bool {
        self.changed.track();
        self.keys.contains(&key)
    }
    pub fn indices<T>(&self, view: &VecModel<T>) -> Vec<usize> {
        self.changed.track();
        let mut rows: Vec<_> = self
            .keys
            .iter()
            .filter_map(|key| view.row_index(*key))
            .collect();
        rows.sort_unstable();
        rows
    }
    /// Prune against the source, so filtering a row never clears its selection.
    pub fn reconcile<T>(&mut self, source: &VecModel<T>) {
        let n = self.keys.len();
        self.keys.retain(|k| source.row_index(*k).is_some());
        if n != self.keys.len() {
            self.changed.notify();
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct PageRequest {
    ticket: u64,
    pub offset: usize,
    pub limit: usize,
}

/// Fetch data on any executor and commit the matching request on the UI thread.
pub struct PagedModel<T> {
    rows: VecModel<T>,
    page: NonZeroUsize,
    active: Option<PageRequest>,
    done: bool,
    changed: ChangeSignal,
}
impl<T: Clone> ModelSource<T> for PagedModel<T> {
    fn model(&self) -> VecModel<T> {
        self.rows.read_only()
    }
}
impl<T> PagedModel<T> {
    pub fn new(page: NonZeroUsize) -> Self {
        Self {
            rows: VecModel::default(),
            page,
            active: None,
            done: false,
            changed: ChangeSignal::default(),
        }
    }
    pub fn can_fetch_more(&self) -> bool {
        self.changed.track();
        self.active.is_none() && !self.done
    }
    pub fn fetch_more(&mut self) -> Option<PageRequest> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !self.can_fetch_more() {
            return None;
        }
        let req = PageRequest {
            ticket: NEXT.fetch_add(1, MemoryOrder::Relaxed),
            offset: self.rows.len(),
            limit: self.page.get(),
        };
        self.active = Some(req);
        self.changed.notify();
        Some(req)
    }
    pub fn complete(&mut self, req: PageRequest, items: Vec<T>, has_more: bool) -> bool {
        if self.active != Some(req) || items.len() > req.limit || (items.is_empty() && has_more) {
            return false;
        }
        for item in items {
            self.rows.push(item);
        }
        self.done = !has_more;
        self.active = None;
        self.changed.notify();
        true
    }
    pub fn cancel(&mut self, req: PageRequest) -> bool {
        if self.active != Some(req) {
            return false;
        }
        self.active = None;
        self.changed.notify();
        true
    }
    pub fn reset(&mut self) {
        self.rows = VecModel::default();
        self.done = false;
        self.active = None;
        self.changed.notify();
    }
}

/// Store stable business identifiers on the row type. TreeView consumes the
/// same rows with key and parent-key bindings, without a second copy of the tree.
pub trait TreeModel: ModelSource<Self::Item> {
    type Item: Clone;
    fn children(&self, parent: Option<i64>) -> usize;
    fn child(&self, parent: Option<i64>, index: usize) -> Option<Self::Item>;
    fn can_fetch_more(&self, parent: Option<i64>) -> bool;
    fn fetch_more(&mut self, parent: Option<i64>) -> Option<PageRequest>;
}
type Roles<T> = fn(&T) -> (i64, Option<i64>);
pub struct TreeRowModel<T> {
    rows: VecModel<T>,
    branches: BTreeMap<Option<i64>, PagedModel<usize>>,
    keys: BTreeSet<i64>,
    page: NonZeroUsize,
    roles: Roles<T>,
    changed: ChangeSignal,
}
impl<T: Clone> ModelSource<T> for TreeRowModel<T> {
    fn model(&self) -> VecModel<T> {
        self.rows.read_only()
    }
}
impl<T: Clone> TreeModel for TreeRowModel<T> {
    type Item = T;
    fn children(&self, parent: Option<i64>) -> usize {
        self.changed.track();
        self.branches.get(&parent).map_or(0, |b| b.rows.len())
    }
    fn child(&self, parent: Option<i64>, index: usize) -> Option<T> {
        self.changed.track();
        self.rows.row(self.branches.get(&parent)?.rows.row(index)?)
    }
    fn can_fetch_more(&self, parent: Option<i64>) -> bool {
        self.changed.track();
        parent.is_none_or(|k| self.keys.contains(&k))
            && self
                .branches
                .get(&parent)
                .is_none_or(PagedModel::can_fetch_more)
    }
    fn fetch_more(&mut self, parent: Option<i64>) -> Option<PageRequest> {
        if !self.can_fetch_more(parent) {
            return None;
        }
        let request = self
            .branches
            .entry(parent)
            .or_insert_with(|| PagedModel::new(self.page))
            .fetch_more();
        self.changed.notify();
        request
    }
}
impl<T> TreeRowModel<T> {
    pub fn new(page: NonZeroUsize, roles: Roles<T>) -> Self {
        Self {
            rows: VecModel::default(),
            branches: BTreeMap::new(),
            keys: BTreeSet::new(),
            page,
            roles,
            changed: ChangeSignal::default(),
        }
    }
    pub fn complete(
        &mut self,
        parent: Option<i64>,
        req: PageRequest,
        rows: Vec<T>,
        has_more: bool,
    ) -> bool {
        let Some(branch) = self.branches.get_mut(&parent) else {
            return false;
        };
        if branch.active != Some(req) || rows.len() > req.limit {
            return false;
        }
        let mut incoming = BTreeSet::new();
        for row in &rows {
            let (id, owner) = (self.roles)(row);
            if id < 0 || parent != owner || self.keys.contains(&id) || !incoming.insert(id) {
                return false;
            }
        }
        let start = self.rows.len();
        if !branch.complete(req, (start..start + rows.len()).collect(), has_more) {
            return false;
        }
        self.keys.append(&mut incoming);
        for row in rows {
            self.rows.push(row);
        }
        self.changed.notify();
        true
    }
    pub fn cancel(&mut self, parent: Option<i64>, request: PageRequest) -> bool {
        self.branches
            .get_mut(&parent)
            .is_some_and(|p| p.cancel(request))
    }
    pub fn reset(&mut self) {
        self.branches.clear();
        self.keys.clear();
        self.rows = VecModel::default();
        self.changed.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_survives_sort_and_filter_and_is_removed_with_source() {
        let src = VecModel::from(vec![3, 2, 1]);
        let view = SortModel::new(FilterModel::new(src.clone(), |v| *v > 1), i32::cmp);
        let mut selection = SelectionModel::default();
        selection.set(src.row_key(0).unwrap(), true);
        assert_eq!(selection.indices(&view.model()), [1]);
        src.set_row(0, 0);
        assert!(selection.indices(&view.model()).is_empty());
        src.set_row(0, 2);
        assert_eq!(selection.indices(&view.model()), [0]);
        src.remove(0);
        selection.reconcile(&src);
        assert!(selection.keys.is_empty());
    }
    #[test]
    fn delayed_pages_cannot_land_on_reused_or_unrelated_branches() {
        let mut tree =
            TreeRowModel::new(NonZeroUsize::new(4).unwrap(), |v: &(i64, Option<i64>)| *v);
        let root = tree.fetch_more(None).unwrap();
        assert!(tree.fetch_more(None).is_none());
        assert!(!tree.complete(None, root, vec![(0, None), (0, None)], false));
        assert!(tree.complete(None, root, vec![(7, None), (8, None)], false));
        let req = tree.fetch_more(Some(7)).unwrap();
        assert!(!tree.complete(Some(8), req, vec![(10, Some(8))], false));
        assert!(tree.complete(Some(7), req, vec![(10, Some(7))], false));
        assert_eq!(tree.child(Some(7), 0), Some((10, Some(7))));
        assert!(!tree.can_fetch_more(Some(7)));
        let late = tree.fetch_more(Some(8)).unwrap();
        tree.reset();
        assert!(!tree.complete(Some(8), late, vec![], false));
        assert!(tree.model().is_empty());
    }
}
