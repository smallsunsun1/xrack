//! Deliver scene delegate changes after the host commits a scene.

use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    fmt,
    rc::Rc,
};

use crate::ChangeSignal;

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct SceneDelegateEvent {
    pub index: i64,
    pub handle: i64,
    pub added: bool,
}

#[doc(hidden)]
#[derive(Clone)]
pub struct SceneDelegateCommit(Rc<dyn Fn() -> Option<CommitEvent>>);

pub(crate) enum CommitEvent {
    Delivered,
    LoaderUnloaded,
}

impl PartialEq for SceneDelegateCommit {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for SceneDelegateCommit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SceneDelegateCommit")
            .finish_non_exhaustive()
    }
}

impl SceneDelegateCommit {
    /// Schedule delivery from a prepared scene, returning true for each delivered event.
    #[doc(hidden)]
    pub fn delivery(apply: impl Fn() -> bool + 'static) -> Self {
        Self(Rc::new(move || apply().then_some(CommitEvent::Delivered)))
    }

    pub(crate) fn loader_unload(apply: impl Fn() -> bool + 'static) -> Self {
        Self(Rc::new(move || {
            apply().then_some(CommitEvent::LoaderUnloaded)
        }))
    }

    pub(crate) fn deliver_one(&self) -> Option<CommitEvent> {
        (self.0)()
    }
}

#[derive(Clone)]
pub(crate) struct SceneDelegateRow<T> {
    pub index: i64,
    pub handle: i64,
    pub delegate: T,
}

struct Delivery<T> {
    revision: Option<u64>,
    observed: BTreeMap<i64, SceneDelegateRow<T>>,
    pending: VecDeque<(bool, SceneDelegateRow<T>)>,
    removing: Option<SceneDelegateRow<T>>,
    dispatching: bool,
    removal_scope: ChangeSignal,
}

impl<T> Default for Delivery<T> {
    fn default() -> Self {
        Self {
            revision: None,
            observed: BTreeMap::new(),
            pending: VecDeque::new(),
            removing: None,
            dispatching: false,
            removal_scope: ChangeSignal::default(),
        }
    }
}

impl<T: Clone> Delivery<T> {
    fn next(
        &mut self,
        revision: u64,
        current: &[SceneDelegateRow<T>],
    ) -> Option<SceneDelegateEvent> {
        if self.revision.is_some_and(|active| active > revision) || self.dispatching {
            return None;
        }
        if self.revision != Some(revision) {
            let rows: BTreeMap<_, _> = current.iter().map(|row| (row.handle, row)).collect();
            let mut removed = Vec::new();
            for observed in self.observed.values_mut() {
                if let Some(row) = rows.get(&observed.handle) {
                    observed.index = row.index;
                } else {
                    removed.push(observed.clone());
                }
            }
            removed.sort_unstable_by_key(|row| row.index);
            self.pending = removed
                .into_iter()
                .map(|row| (false, row))
                .chain(
                    current
                        .iter()
                        .filter(|row| !self.observed.contains_key(&row.handle))
                        .cloned()
                        .map(|row| (true, row)),
                )
                .collect();
            self.revision = Some(revision);
        }
        let (added, row) = self.pending.pop_front()?;
        self.dispatching = true;
        let event = SceneDelegateEvent {
            index: row.index,
            handle: row.handle,
            added,
        };
        if added {
            self.observed.insert(row.handle, row);
        } else {
            self.observed.remove(&row.handle);
            self.removing = Some(row);
            self.removal_scope.notify();
        }
        Some(event)
    }
}

pub(crate) struct DelegateLifecycle<T> {
    delivery: Rc<RefCell<Delivery<T>>>,
    cached: Option<(u64, SceneDelegateCommit)>,
}

impl<T> Default for DelegateLifecycle<T> {
    fn default() -> Self {
        Self {
            delivery: Rc::default(),
            cached: None,
        }
    }
}

impl<T: Clone + 'static> DelegateLifecycle<T> {
    pub(crate) fn commit(
        &mut self,
        revision: u64,
        snapshot: impl FnOnce() -> Vec<SceneDelegateRow<T>>,
        listener: impl Fn(SceneDelegateEvent, Option<&T>) + 'static,
    ) -> SceneDelegateCommit {
        if let Some((previous, commit)) = &self.cached
            && *previous == revision
        {
            return commit.clone();
        }
        let snapshot = snapshot();
        let delivery = Rc::downgrade(&self.delivery);
        let commit = SceneDelegateCommit::delivery(move || {
            let Some(delivery) = delivery.upgrade() else {
                return false;
            };
            let Some(event) = delivery.borrow_mut().next(revision, &snapshot) else {
                return false;
            };
            // Keep the detached delegate addressable only for this callback.
            struct EndDelivery<'a, T>(&'a RefCell<Delivery<T>>);
            impl<T> Drop for EndDelivery<'_, T> {
                fn drop(&mut self) {
                    let mut delivery = self.0.borrow_mut();
                    delivery.dispatching = false;
                    if delivery.removing.take().is_some() {
                        delivery.removal_scope.notify();
                    }
                }
            }
            let _guard = EndDelivery(&delivery);
            let detached = delivery
                .borrow()
                .removing
                .as_ref()
                .map(|row| row.delegate.clone());
            listener(event, detached.as_ref());
            true
        });
        self.cached = Some((revision, commit.clone()));
        commit
    }
}

impl<T: Clone> DelegateLifecycle<T> {
    pub(crate) fn removing(&self, id: i64) -> Option<T> {
        let delivery = self.delivery.borrow();
        delivery.removal_scope.track();
        delivery
            .removing
            .as_ref()
            .filter(|row| row.handle == id)
            .map(|row| row.delegate.clone())
    }
}
