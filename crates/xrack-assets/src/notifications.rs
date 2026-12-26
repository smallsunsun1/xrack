//! One bounded history per server, only while someone is listening.
use crate::AssetHandle;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
};

const HISTORY: usize = 256;

#[derive(Debug)]
pub enum AssetEvent<T> {
    /// Published into the CPU cache. A handle does not pin decoded bytes.
    Ready(AssetHandle<T>),
    /// All imports in a requested dependency closure now have leases.
    ReadyWithDependencies(AssetHandle<T>),
    /// The last renderer lease for this revision was dropped.
    GpuReleased(AssetHandle<T>),
    /// All tracked queue callbacks have completed or have been abandoned.
    /// Physical memory reclamation is controlled by the driver.
    GpuRetired {
        handle: AssetHandle<T>,
        residency: u64,
        outcome: crate::GpuOutcome,
    },
    /// The new revision must be loaded. Old strong leases remain usable.
    Invalidated(AssetHandle<T>),
    Failed(AssetHandle<T>, String),
    /// This subscriber fell behind. Reconcile the keys it is interested in.
    Resync,
}
impl<T> Clone for AssetEvent<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Ready(h) => Self::Ready(h.clone()),
            Self::ReadyWithDependencies(h) => Self::ReadyWithDependencies(h.clone()),
            Self::GpuReleased(h) => Self::GpuReleased(h.clone()),
            Self::GpuRetired {
                handle,
                residency,
                outcome,
            } => Self::GpuRetired {
                handle: handle.clone(),
                residency: *residency,
                outcome: *outcome,
            },
            Self::Invalidated(h) => Self::Invalidated(h.clone()),
            Self::Failed(h, err) => Self::Failed(h.clone(), err.clone()),
            Self::Resync => Self::Resync,
        }
    }
}
struct History<T> {
    next: u64,
    items: VecDeque<AssetEvent<T>>,
}

pub struct AssetEvents<T> {
    history: Rc<RefCell<History<T>>>,
    next: u64,
}
impl<T> Iterator for AssetEvents<T> {
    type Item = AssetEvent<T>;
    fn next(&mut self) -> Option<Self::Item> {
        let history = self.history.borrow();
        let first = history.next - history.items.len() as u64;
        if self.next < first {
            self.next = history.next;
            return Some(AssetEvent::Resync);
        }
        let event = history.items.get((self.next - first) as usize)?.clone();
        self.next += 1;
        Some(event)
    }
}

type Listener<T> = Weak<RefCell<History<T>>>;
pub(crate) struct Publisher<T>(Rc<RefCell<Listener<T>>>);
impl<T> Clone for Publisher<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> Default for Publisher<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}
impl<T> Publisher<T> {
    pub fn subscribe(&mut self) -> AssetEvents<T> {
        let current = self.0.borrow().upgrade();
        let history = current.unwrap_or_else(|| {
            let history = Rc::new(RefCell::new(History {
                next: 0,
                items: VecDeque::new(),
            }));
            self.0.replace(Rc::downgrade(&history));
            history
        });
        let next = history.borrow().next;
        AssetEvents { history, next }
    }
    pub fn send(&self, make: impl FnOnce() -> AssetEvent<T>) {
        let Some(history) = self.0.borrow().upgrade() else {
            return;
        };
        let mut history = history.borrow_mut();
        if history.items.len() == HISTORY {
            history.items.pop_front();
        }
        history.items.push_back(make());
        history.next += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetDatabase, AssetServer, AssetStatus};
    use std::{io, path::Path};

    #[test]
    fn readers_advance_independently_and_reconcile_lagged_imports() -> io::Result<()> {
        struct Mesh;
        let mut db = AssetDatabase::default();
        db.register("mesh", "mesh".into(), ["image".into()].into())?;
        let mut server = AssetServer::new(db, 128, 1);
        let k = server.key("mesh").unwrap();
        let mut fast = server.subscribe();
        let mut slow = server.subscribe();
        assert!(
            server
                .load_now(&k, |_| Err(io::Error::other("missing image")))
                .is_err()
        );
        assert!(
            matches!(fast.next(),Some(AssetEvent::Failed(h,err)) if h.key()=="mesh" && err=="missing image")
        );
        let lease = server.load_now(&k, |_| Ok((Mesh, 1)))?;
        let mut late = server.subscribe();
        let Some(AssetEvent::Ready(handle)) = fast.next() else {
            panic!()
        };
        let hit = server.load_now(&k, |_| panic!("cache hit"))?;
        assert!(Rc::ptr_eq(&lease, &hit));
        assert!(fast.next().is_none() && late.next().is_none());
        assert!(matches!(slow.next(), Some(AssetEvent::Failed(_, _))));
        assert!(matches!(slow.next(), Some(AssetEvent::Ready(_))));
        for _ in 0..=HISTORY {
            assert_eq!(
                server.invalidate_many([Path::new("image"), Path::new("mesh")])?,
                1
            );
            assert!(
                matches!(fast.next(),Some(AssetEvent::Invalidated(h)) if h.revision()==server.resolve(&k).unwrap().revision())
            );
        }
        assert_eq!(server.status(&handle), AssetStatus::Stale);
        assert!(matches!(late.next(), Some(AssetEvent::Resync)));
        assert!(late.next().is_none());
        server.load_now(&k, |_| Ok((Mesh, 1)))?;
        assert!(matches!(late.next(), Some(AssetEvent::Ready(_))));
        Ok(())
    }

    #[test]
    #[cfg(not(target_family = "wasm"))]
    fn stale_import_cannot_publish_to_a_new_revision() -> Result<(), Box<dyn std::error::Error>> {
        use std::time::{Duration, Instant};
        let mut db = AssetDatabase::default();
        db.register("tile", "tile".into(), Default::default())?;
        let scope = xrack_runtime::SceneScope::new();
        let mut server = AssetServer::new(db, 64, 1);
        let mut reader = server.subscribe();
        for attempt in 0..3 {
            let handle = server.request("tile", 4, scope.token(), move |_, _| {
                if attempt == 1 {
                    Err("tile import".to_owned())
                } else {
                    Ok(7u32)
                }
            })?;
            if attempt == 0 {
                server.invalidate(Path::new("tile"))?;
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while server.usage().loading_bytes > 0 {
                server.poll();
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            match attempt {
                0 => assert!(
                    matches!(reader.next(),Some(AssetEvent::Invalidated(h)) if h.revision()==2)
                ),
                1 => assert!(
                    matches!(reader.next(),Some(AssetEvent::Failed(_,m)) if m=="tile import")
                ),
                _ => {
                    assert!(
                        matches!(reader.next(),Some(AssetEvent::Ready(h)) if h.revision()==handle.revision())
                    );
                    assert_eq!(server.status(&handle), AssetStatus::Ready);
                }
            }
            assert!(reader.next().is_none());
        }
        Ok(())
    }
}
