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
    active: BTreeMap<TerrainCell, (SceneScope, Rc<T>)>,
}
impl<T: Send + 'static> TerrainStream<T> {
    pub fn new(bytes: usize) -> Self {
        Self {
            cache: AssetPool::new(bytes, 0),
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

    /// Expire removed cells immediately, then load the most important missing
    /// cells in caller order. A failed cell is retryable on the next update.
    pub fn update(
        &mut self,
        wanted: &[TerrainCell],
        max_loads: usize,
        mut load: impl FnMut(TerrainCell) -> Result<(T, usize), String>,
    ) -> Result<bool, String> {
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
            } else if remaining > 0 {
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
