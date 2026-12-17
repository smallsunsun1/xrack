//! Bloom profile payload on top of the common device-local store.
use super::{Candidate, Key, Path, Shape};
use crate::scene3d::xrs_profile;
use std::path::PathBuf;

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn drain() {
    xrs_profile::drain();
}

pub(super) struct Cache(xrs_profile::Cache);

pub(super) struct Hint {
    pub path: Path,
    pub baseline: u64,
    pub shape: Shape,
    pub shape_ns: u64,
}

impl Cache {
    pub fn open(dir: PathBuf, device: &wgpu::Device, tune: bool) -> Option<Self> {
        xrs_profile::Cache::open(dir, device, "bloom", tune, include_str!("../../bloom.wgsl"))
            .map(Self)
    }
    pub fn ready(&mut self) -> bool {
        self.0.ready()
    }
    pub fn hint(&self, key: Key, shader: u64) -> Option<Hint> {
        let [p, baseline, s, shape_ns] = self.0.lookup((key, shader))?;
        Some(Hint {
            path: *Path::ALL.get(usize::try_from(p).ok()?)?,
            baseline,
            shape: *Shape::ALL.get(usize::try_from(s).ok()?)?,
            shape_ns,
        })
    }
    pub fn remember(&mut self, key: Key, shader: u64, hint: Hint) {
        self.0.store(
            (key, shader),
            [
                hint.path.index() as u64,
                hint.baseline,
                hint.shape.index() as u64,
                hint.shape_ns,
            ],
        );
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn corrupt_and_mismatched_hints_are_not_used() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cache.json");
    let k = Key {
        size: [64, 64],
        high: false,
        keep: true,
        per_channel: false,
    };
    let mut cache = Cache(xrs_profile::Cache::load(file.clone()).unwrap());
    cache.remember(
        k,
        42,
        Hint {
            path: Path::Tile,
            baseline: 21,
            shape: Shape::Large,
            shape_ns: 20,
        },
    );
    // The serial queue provides a fence without blocking any renderer.
    drain();
    let mut cache = Cache(xrs_profile::Cache::load(file).unwrap());
    drain();
    assert!(cache.ready());
    assert_eq!(cache.hint(k, 42).unwrap().shape, Shape::Large);
    assert!(cache.hint(k, 43).is_none());
    assert!(cache.hint(Key { high: true, ..k }, 42).is_none());
    cache.0.store((k, 42u64), [u64::MAX, 400, 0, 0]);
    drain();
    assert!(cache.hint(k, 42).is_none());
}
