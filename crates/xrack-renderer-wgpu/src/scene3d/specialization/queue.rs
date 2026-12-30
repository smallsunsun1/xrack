//! The same whole-frame decision and cache rules as scene specialization.
//! Callback workloads have to opt into reuse with their own stable identity.
use super::{
    controller::signature,
    race::{Outcome, Race, Sample},
};
use crate::scene3d::xrs_profile::Cache;
use std::hash::Hash;

pub(crate) struct QueueTrial {
    race: Race,
    cache: Option<Cache>,
    key: Option<u64>,
    checked: bool,
    restored: bool,
}
impl QueueTrial {
    pub fn new() -> Self {
        Self {
            race: Race::new(7, 0),
            cache: None,
            key: None,
            checked: false,
            restored: false,
        }
    }

    pub fn select(&mut self, d: &wgpu::Device, program: u64, workload: impl Hash) -> bool {
        let key = signature((program, workload));
        if self.key == Some(key) {
            return false;
        }
        self.cache.get_or_insert_with(|| {
            let identity = (
                "rdg-queue-v1",
                std::env::var("XRACK_XRG_PROFILE_TAG").unwrap_or_default(),
            );
            std::env::var_os("XRACK_XRG_PROFILE_CACHE")
                .and_then(|dir| Cache::open(dir.into(), d, "queues", true, &identity))
                .unwrap_or_else(|| Cache::session(d, &identity))
        });
        self.activate(key);
        true
    }

    fn activate(&mut self, key: u64) {
        self.race = Race::new(7, 0);
        self.key = Some(key);
        self.checked = false;
        self.restored = false;
    }

    pub fn winner(&self) -> usize {
        self.race.incumbent
    }
    pub fn restored(&self) -> bool {
        self.restored && self.settled()
    }
    pub fn medians(&self) -> [u64; 3] {
        self.race.recorded()
    }
    pub fn key(&self) -> Option<u64> {
        self.key
    }
    pub fn feedback(&self, program: u64, size: [u32; 2], supported: bool) -> super::Feedback {
        let key = self.key.unwrap_or(program);
        let time = self.race.baseline.map(|s| s.frame);
        super::Feedback {
            family: "RDG queue",
            workload: key,
            size,
            program: ["Serial", "Overlap", "GraphicsFirst"][self.winner()],
            kernel_ns: None,
            frame_ns: time,
            settled: !supported || self.settled(),
            warming: self.cache.is_some() && !self.checked,
            deferred: 0,
            restored: self.restored(),
            switches: self.race.changes,
            vetoes: self.race.vetoes,
            retests: self.race.retests,
            accepted: self.race.valid,
            avoided: self.race.saved,
            rejected: self.race.invalid,
        }
    }

    pub fn next(&mut self) -> Option<usize> {
        if !self.checked
            && let (Some(key), Some(cache)) = (self.key, &mut self.cache)
        {
            if !cache.ready() {
                return None;
            }
            self.checked = true;
            if let Some(([choice, ns, 0, frame], medians)) = cache.lookup_race(key)
                && frame == ns
                && let Ok(choice) = usize::try_from(choice)
            {
                self.restored = self.race.restore_profile(
                    choice,
                    Sample {
                        kernel: ns,
                        frame,
                        shape: 0,
                    },
                    medians,
                );
            }
        }
        let next = self.race.next();
        if !self.race.settled() {
            self.restored = false;
        }
        next
    }
    pub fn settled(&self) -> bool {
        self.race.settled() && self.race.baseline.is_some()
    }
    pub fn complete(&mut self, elapsed: Option<u64>) {
        let outcome = match elapsed {
            Some(ns) => self.race.accept_frame(Sample {
                kernel: ns,
                frame: ns,
                shape: 0,
            }),
            None => self.race.invalid_sample(),
        };
        if matches!(outcome, Outcome::Backoff | Outcome::Drift) {
            self.restored = false;
        }
        if matches!(outcome, Outcome::Changed | Outcome::Held)
            && self.race.settled()
            && let (Some(key), Some(cache), Some(best)) =
                (self.key, &mut self.cache, self.race.baseline)
        {
            cache.store_race(
                key,
                [self.race.incumbent as u64, best.kernel, 0, best.frame],
                self.race.recorded(),
            );
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn rdg_queue_profiles_validate_all_candidates_and_retest_drift()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::scene3d::xrs_profile::drain;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("queues.json");
    let create = || {
        let mut race = QueueTrial::new();
        race.cache = Cache::load(path.clone());
        drain();
        race
    };
    let mut a = create();
    a.activate(71);
    for _ in 0..40 {
        if let Some(arm) = a.next() {
            a.complete(Some([100_000, 40_000, 65_000][arm]));
        }
        if a.settled() {
            break;
        }
    }
    assert!(a.settled());
    assert_eq!(a.winner(), 1);
    assert_eq!(a.medians(), [100_000, 40_000, 65_000]);
    drain();
    let mut b = create();
    b.activate(71);
    assert_eq!(b.next(), None);
    assert!(b.restored() && b.race.valid == 0);
    assert_eq!(b.medians(), a.medians());
    for _ in 0..64 {
        if b.next().is_some() {
            b.complete(Some(160_000));
        }
        if !b.settled() {
            break;
        }
    }
    assert!(!b.restored() && !b.settled());
    b.activate(72);
    assert_eq!(b.next(), Some(0));
    assert!(!b.restored());
    let store = b.cache.as_mut().ok_or("missing test cache")?;
    store.store_race(73u64, [2, 11, 0, 11], [40, 0, 11]);
    store.store_race(74u64, [3, 11, 0, 11], [40, 30, 11]);
    store.store_race(75u64, [2, 11, 0, 17], [40, 30, 11]);
    store.store_race(76u64, [1, 32, 0, 32], [40, 30, 11]);
    drain();
    for key in 73..=76 {
        b.activate(key);
        assert_eq!(b.next(), Some(0));
        assert!(!b.restored());
    }
    Ok(())
}
