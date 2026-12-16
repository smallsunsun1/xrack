//! Scene-local leases over a shared, byte-budgeted CPU cache.
use std::{
    collections::VecDeque,
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use xrack_runtime::SceneToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetUsage {
    pub resident_bytes: usize,
    pub loading_bytes: usize,
    pub pinned_bytes: usize,
    pub evictions: u64,
}

#[derive(Debug)]
pub enum Preload<T> {
    Ready(Rc<T>),
    Pending,
}

enum Entry<T> {
    Ready(Rc<T>),
    Loading(SceneToken, Receiver<Result<T, String>>),
}

struct Item<K, T> {
    key: K,
    bytes: usize,
    entry: Entry<T>,
}

impl<K, T> Item<K, T> {
    fn idle(&self) -> bool {
        matches!(&self.entry, Entry::Ready(value) if Rc::strong_count(value) == 1)
    }
}

/// A small working set for a scene's expensive shared assets. Charges are
/// supplied by the caller in bytes, including in-flight work. GPU allocations
/// are owned separately by the renderer. Keep the returned Rc while in use.
pub struct AssetPool<K, T> {
    entries: VecDeque<Item<K, T>>,
    budget: usize,
    max_workers: usize,
    evictions: u64,
    runtime: Option<tokio::runtime::Handle>,
}

impl<K: Eq, T: Send + 'static> AssetPool<K, T> {
    pub fn new(budget: usize, max_workers: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            budget,
            max_workers,
            evictions: 0,
            runtime: None,
        }
    }

    /// Use the game's Tokio handle, or inherit an entered runtime. A
    /// standalone synchronous host shares a lazy blocking pool.
    pub fn set_runtime(&mut self, handle: Option<tokio::runtime::Handle>) {
        self.runtime = handle;
    }
    pub fn usage(&self) -> AssetUsage {
        let mut usage = AssetUsage {
            resident_bytes: 0,
            pinned_bytes: 0,
            loading_bytes: 0,
            evictions: self.evictions,
        };
        for item in &self.entries {
            match &item.entry {
                Entry::Ready(_) => {
                    usage.resident_bytes += item.bytes;
                    if !item.idle() {
                        usage.pinned_bytes += item.bytes;
                    }
                }
                Entry::Loading(..) => usage.loading_bytes += item.bytes,
            }
        }
        usage
    }

    pub fn pending(&self, key: &K) -> bool {
        self.entries
            .iter()
            .any(|item| &item.key == key && matches!(item.entry, Entry::Loading(..)))
    }
    pub fn worker_available(&self) -> bool {
        self.entries
            .iter()
            .filter(|item| matches!(item.entry, Entry::Loading(..)))
            .count()
            < self.max_workers
    }
    pub fn get(&mut self, key: &K) -> Option<Rc<T>> {
        let index = self.entries.iter().position(|item| &item.key == key)?;
        let Entry::Ready(value) = &self.entries[index].entry else {
            return None;
        };
        let lease = Rc::clone(value);
        let item = self.entries.remove(index)?;
        self.entries.push_back(item);
        Some(lease)
    }

    /// Evict idle entries only. On a failed admission the current set remains intact.
    fn reserve(&mut self, bytes: usize) -> Result<(), String> {
        let usage = self.usage();
        if bytes == 0 || bytes > self.budget - usage.loading_bytes - usage.pinned_bytes {
            return Err("asset does not fit the available byte budget".into());
        }
        let mut needed =
            (usage.resident_bytes + usage.loading_bytes).saturating_sub(self.budget - bytes);
        self.entries.retain(|item| {
            if needed > 0 && item.idle() {
                needed = needed.saturating_sub(item.bytes);
                self.evictions += 1;
                return false;
            }
            true
        });
        Ok(())
    }

    pub fn trim(&mut self) {
        self.entries.retain(|item| !item.idle());
    }

    /// Admit an already prepared asset under the same budget as worker loads.
    /// Existing leases retain their identity. In-flight requests cannot be replaced.
    pub fn insert(&mut self, key: K, bytes: usize, value: T) -> Result<Rc<T>, String> {
        if let Some(lease) = self.get(&key) {
            return Ok(lease);
        }
        if self.entries.iter().any(|item| item.key == key) {
            return Err("asset is still loading".into());
        }
        self.reserve(bytes)?;
        let value = Rc::new(value);
        self.entries.push_back(Item {
            key,
            bytes,
            entry: Entry::Ready(value.clone()),
        });
        Ok(value)
    }

    /// Coalesce requests for the same key. A canceled request retains its
    /// reservation until its worker exits. A subsequent request can then retry.
    pub fn preload(
        &mut self,
        key: K,
        bytes: usize,
        owner: SceneToken,
        load: impl FnOnce(SceneToken) -> Result<T, String> + Send + 'static,
    ) -> Result<Preload<T>, String> {
        if !owner.is_alive() {
            return Err("scene is no longer active".into());
        }
        if let Some(lease) = self.get(&key) {
            return Ok(Preload::Ready(lease));
        }
        if self.entries.iter().any(|item| item.key == key) {
            return Ok(Preload::Pending);
        }
        if !self.worker_available() {
            return Err("asset worker limit reached".into());
        }
        self.reserve(bytes)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let token = owner.clone();
        let run = move || {
            if token.is_alive() {
                let result = load(token.clone());
                if token.is_alive() {
                    let _ = tx.send(result);
                }
            }
        };
        #[cfg(not(target_family = "wasm"))]
        {
            static SHARED: std::sync::OnceLock<Option<tokio::runtime::Runtime>> =
                std::sync::OnceLock::new();
            let handle = self
                .runtime
                .clone()
                .or_else(|| tokio::runtime::Handle::try_current().ok())
                .or_else(|| {
                    SHARED
                        .get_or_init(|| {
                            tokio::runtime::Builder::new_current_thread()
                                .thread_name("xrack-asset")
                                .thread_keep_alive(std::time::Duration::from_secs(120))
                                .max_blocking_threads(
                                    std::thread::available_parallelism().map_or(1, usize::from),
                                )
                                .build()
                                .ok()
                        })
                        .as_ref()
                        .map(|r| r.handle().clone())
                })
                .ok_or_else(|| "asset runtime unavailable".to_string())?;
            drop(handle.spawn_blocking(run));
        }
        #[cfg(target_family = "wasm")]
        run();
        self.entries.push_back(Item {
            key,
            bytes,
            entry: Entry::Loading(owner, rx),
        });
        Ok(Preload::Pending)
    }

    /// Publish completed assets only on the caller's thread. Expired jobs are
    /// discarded silently and never reattach to a replacement scene.
    pub fn poll(&mut self) -> Vec<(K, String)> {
        let mut errors = Vec::new();
        for _ in 0..self.entries.len() {
            let Some(mut item) = self.entries.pop_front() else {
                break;
            };
            if let Entry::Loading(owner, rx) = &item.entry {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => {}
                    _ if !owner.is_alive() => continue,
                    Ok(Ok(asset)) => item.entry = Entry::Ready(Rc::new(asset)),
                    Ok(Err(error)) => {
                        errors.push((item.key, error));
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => {
                        errors.push((item.key, "asset worker stopped".to_owned()));
                        continue;
                    }
                }
            }
            self.entries.push_back(item);
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use xrack_runtime::SceneScope;

    fn finish(pool: &mut AssetPool<u8, u8>) -> Vec<(u8, String)> {
        let start = Instant::now();
        let mut errors = Vec::new();
        while pool.usage().loading_bytes > 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            errors.extend(pool.poll());
            std::thread::yield_now();
        }
        errors
    }

    #[test]
    fn pinned_assets_survive_eviction_and_failed_admission_is_atomic() {
        let mut scene = SceneScope::new();
        let mut pool = AssetPool::new(8, 2);
        for key in [1, 2] {
            pool.preload(key, 4, scene.token(), move |_| Ok(key))
                .unwrap();
        }
        assert!(finish(&mut pool).is_empty());
        let lease = pool.get(&1).unwrap();
        let Preload::Ready(second) = pool.preload(1, 4, scene.token(), |_| panic!()).unwrap()
        else {
            panic!()
        };
        assert!(Rc::ptr_eq(&lease, &second));
        drop(second);
        scene.retain(lease);
        assert!(pool.preload(3, 5, scene.token(), |_| Ok(3)).is_err());
        assert_eq!(pool.usage().evictions, 0);
        pool.preload(3, 4, scene.token(), |_| Ok(3)).unwrap();
        assert!(finish(&mut pool).is_empty());
        assert!(pool.get(&2).is_none());
        assert_eq!(pool.usage().pinned_bytes, 4);
        scene.clear();
        pool.trim();
        assert_eq!(pool.usage().resident_bytes, 0);
    }

    #[test]
    fn an_expired_scene_cannot_publish_into_a_reused_slot() {
        let mut scene = SceneScope::new();
        let mut pool = AssetPool::new(8, 1);
        let (tx, rx) = mpsc::channel();
        pool.preload(1, 4, scene.token(), move |_| {
            let _ = rx.recv();
            Ok(2)
        })
        .unwrap();
        assert!(matches!(
            pool.preload(1, 4, scene.token(), |_| panic!()),
            Ok(Preload::Pending)
        ));
        assert!(pool.preload(2, 1, scene.token(), |_| Ok(3)).is_err());
        scene.clear();
        let _ = tx.send(());
        assert!(finish(&mut pool).is_empty());
        assert!(pool.get(&1).is_none());
        pool.preload(1, 4, scene.token(), |_| Err("invalid mesh".into()))
            .unwrap();
        assert_eq!(finish(&mut pool), vec![(1, "invalid mesh".to_string())]);
        assert_eq!(pool.usage().loading_bytes, 0);
    }
}
