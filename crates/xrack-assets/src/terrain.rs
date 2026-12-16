//! Budgeted world cells. Keep coordinates integral until subtracting the
//! floating origin so distant chunks keep their local detail.
use crate::{AssetPool, AssetUsage};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use xrack_runtime::{SceneScope, SceneToken};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TerrainCell {
    pub x: i64,
    pub z: i64,
    pub lod: u8,
}
impl TerrainCell {
    pub fn relative_to(self, origin: [i64; 2], side: f64) -> [f64; 2] {
        [
            (i128::from(self.x) - i128::from(origin[0])) as f64 * side,
            (i128::from(self.z) - i128::from(origin[1])) as f64 * side,
        ]
    }
}

pub struct TerrainStream<T> {
    cache: AssetPool<TerrainCell, T>,
    pending: BTreeMap<TerrainCell, SceneScope>,
    active: BTreeMap<TerrainCell, (SceneScope, Rc<T>)>,
}
impl<T: Send + 'static> TerrainStream<T> {
    pub fn new(bytes: usize) -> Self {
        Self::with_workers(bytes, 2)
    }
    pub fn with_workers(bytes: usize, workers: usize) -> Self {
        Self {
            pending: BTreeMap::new(),
            cache: AssetPool::new(bytes, workers.max(1)),
            active: BTreeMap::new(),
        }
    }
    pub fn usage(&self) -> AssetUsage {
        self.cache.usage()
    }
    pub fn cells(&self) -> impl Iterator<Item = (TerrainCell, &T)> {
        self.active
            .iter()
            .map(|(k, (_, value))| (*k, value.as_ref()))
    }
    pub fn token(&self, key: TerrainCell) -> Option<SceneToken> {
        self.active.get(&key).map(|(s, _)| s.token())
    }

    pub fn set_runtime(&mut self, runtime: Option<tokio::runtime::Handle>) {
        self.cache.set_runtime(runtime);
    }
    /// Prioritize wanted cells in caller order. Publish only completed cells,
    /// evict canceled tasks on completion, and charge their bytes until then.
    /// Call again on subsequent frames, even with a zero launch budget.
    pub fn update_async(
        &mut self,
        wanted: &[TerrainCell],
        max_loads: usize,
        estimate: impl Fn(TerrainCell) -> usize,
        load: impl Fn(TerrainCell, SceneToken) -> Result<T, String> + Clone + Send + 'static,
    ) -> Result<bool, String> {
        let keep: BTreeSet<_> = wanted.iter().copied().collect();
        let mut changed = self.active.keys().any(|k| !keep.contains(k));
        self.active.retain(|k, _| keep.contains(k));
        self.pending.retain(|k, _| keep.contains(k));
        let errors = self.cache.poll();
        self.pending.retain(|k, _| self.cache.pending(k));
        if !errors.is_empty() {
            return Err(errors
                .into_iter()
                .map(|(cell, msg)| format!("{cell:?}: {msg}"))
                .collect::<Vec<_>>()
                .join(", "));
        }
        let mut launches = max_loads;
        // Pin warm cells before admitting new work to avoid evicting wanted cells.
        for &cell in wanted {
            if !self.active.contains_key(&cell)
                && let Some(value) = self.cache.get(&cell)
            {
                self.active.insert(cell, (SceneScope::new(), value));
                changed = true;
            }
        }
        for &cell in wanted {
            if launches == 0 || !self.cache.worker_available() {
                break;
            }
            if self.active.contains_key(&cell) || self.cache.pending(&cell) {
                continue;
            }
            let scope = SceneScope::new();
            let run = load.clone();
            let bytes = estimate(cell);
            self.cache
                .preload(cell, bytes, scope.token(), move |t| run(cell, t))?;
            self.pending.insert(cell, scope);
            launches -= 1;
        }
        Ok(changed)
    }

    /// Expire removed cells immediately, then load the most important missing
    /// cells in caller order. A failed cell is retryable on the next update.
    pub fn update(
        &mut self,
        wanted: &[TerrainCell],
        max_loads: usize,
        mut load: impl FnMut(TerrainCell) -> Result<(T, usize), String>,
    ) -> Result<bool, String> {
        self.pending.clear();
        self.cache.poll();
        let keep: BTreeSet<_> = wanted.iter().copied().collect();
        let mut changed = self.active.keys().any(|k| !keep.contains(k));
        self.active.retain(|k, _| keep.contains(k));
        let mut remaining = max_loads;
        for &cell in wanted {
            if self.active.contains_key(&cell) {
                continue;
            }
            let value = if let Some(value) = self.cache.get(&cell) {
                value
            } else if remaining > 0 && !self.cache.pending(&cell) {
                let (value, bytes) = load(cell)?;
                remaining -= 1;
                self.cache.insert(cell, bytes, value)?
            } else {
                continue;
            };
            self.active.insert(cell, (SceneScope::new(), value));
            changed = true;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_family = "wasm"))]
    fn async_stream_drops_a_late_cell_and_retries() -> Result<(), String> {
        use std::time::{Duration, Instant};
        let mut stream = TerrainStream::with_workers(4, 1);
        let cell = TerrainCell { x: 0, z: 0, lod: 1 };
        let (tx, rx) = std::sync::mpsc::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let wait = std::sync::Arc::new(std::sync::Mutex::new(wait));
        let caller = std::thread::current().id();
        assert!(!stream.update_async(
            &[cell],
            1,
            |_| 4,
            move |_, token| {
                tx.send((std::thread::current().id(), token)).unwrap();
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap();
                Ok(0)
            }
        )?);
        let (thread, token) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_ne!(caller, thread);
        stream.update_async(&[], 0, |_| 4, |_, _| unreachable!())?;
        assert!(!token.is_alive());
        assert_eq!(stream.usage().loading_bytes, 4);
        finish.send(()).unwrap();
        let start = Instant::now();
        while !stream.update_async(&[cell], 1, |_| 4, |_, _| Ok(1))? {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        assert_eq!(stream.cells().next(), Some((cell, &1)));
        Ok(())
    }
    #[test]
    fn movement_expires_identity_and_does_not_reimport_warm_cells() {
        let a = TerrainCell {
            x: i64::MAX - 1,
            z: -5,
            lod: 0,
        };
        let b = TerrainCell { x: i64::MAX, ..a };
        let c = TerrainCell { lod: 1, ..b };
        assert_eq!(a.relative_to([b.x, b.z], 8.), [-8., 0.]);
        let mut stream = TerrainStream::new(8);
        let load = |cell: TerrainCell| Ok((cell.lod, 4));
        stream.update(&[a, b], 1, load).unwrap();
        assert_eq!(stream.cells().count(), 1);
        let token = stream.token(a).unwrap();
        stream.update(&[b], 1, load).unwrap();
        assert!(!token.is_alive());
        assert!(stream.update(&[a, b], 0, |_| panic!("cache miss")).unwrap());
        assert_eq!(stream.usage().pinned_bytes, 8);
        assert!(stream.update(&[a, b, c], 1, load).is_err());
        stream.update(&[a, c], 1, load).unwrap();
        assert_eq!(stream.usage().evictions, 1);
        assert!(stream.token(b).is_none());
    }
}
