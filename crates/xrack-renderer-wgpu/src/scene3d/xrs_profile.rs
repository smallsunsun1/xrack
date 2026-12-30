//! Device-local performance hints. The cache contains no executable
//! code. Cold reads and atomic replacement run on a serial Tokio blocking pool.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::PathBuf,
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

// Match the renderer's bounded resident workload set. Keep the three
// candidate medians in the same atomic record as the incumbent.
const LIMIT: usize = 64;
const MAX_BYTES: u64 = 16384;
type Record = [u64; 9];
fn record(id: u64, [choice, ns, shape, frame]: [u64; 4], [a, b, c]: [u64; 3]) -> Record {
    let mut row = [id, choice, ns, shape, frame, a, b, c, 0];
    row[8] = hash(&row[..8]);
    row
}

pub(crate) fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn read(path: &std::path::Path) -> Vec<Record> {
    let mut bytes = Vec::new();
    let Ok(file) = std::fs::File::open(path) else {
        return vec![];
    };
    if !file
        .metadata()
        .is_ok_and(|v| v.is_file() && v.len() <= MAX_BYTES)
        || file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
        || bytes.len() as u64 > MAX_BYTES
    {
        return vec![];
    }
    let mut data = serde_json::from_slice::<Vec<Record>>(&bytes).unwrap_or_default();
    data.truncate(LIMIT);
    data
}

fn update(data: &mut Vec<Record>, batch: &[Record]) {
    data.retain(|old| !batch.iter().any(|new| old[0] == new[0]));
    data.truncate(LIMIT - batch.len());
    data.splice(..0, batch.iter().copied());
}

fn save(path: &std::path::Path, batch: &[Record]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("no profile directory"))?;
    std::fs::create_dir_all(dir)?;
    let mut data = read(path);
    update(&mut data, batch);
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file_mut(), &data)?;
    file.persist(path)?;
    Ok(())
}

fn submit(f: impl FnOnce() + Send + 'static) -> Option<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static IO: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
        let pool = IO
            .get_or_init(|| {
                tokio::runtime::Builder::new_current_thread()
                    .thread_name("xrack-profile-cache")
                    .max_blocking_threads(1)
                    .build()
                    .ok()
            })
            .as_ref()?;
        drop(pool.spawn_blocking(f));
        Some(())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = f;
        None
    }
}

// Shared only by renderers on this thread with a matching device profile.
// Never retain a Device, queue or GPU object here.
thread_local! {
    static SESSION: std::cell::RefCell<std::collections::VecDeque<(u64,Record)>> =
        const {std::cell::RefCell::new(std::collections::VecDeque::new())};
}
enum Store {
    Disk(PathBuf),
    Session(u64),
}
struct PendingRead {
    reply: mpsc::Receiver<Vec<Record>>,
    until: Instant,
}

// Three nominal 60 Hz frames. A busy offscreen loop can issue hundreds
// of probes in this time. Polling more often must not invalidate a hint.
const READ_GRACE: Duration = Duration::from_millis(50);

pub(crate) struct Cache {
    target: Store,
    loaded: Option<PendingRead>,
    records: Vec<Record>,
}

impl Cache {
    pub fn open(
        dir: PathBuf,
        device: &wgpu::Device,
        domain: &str,
        tune: bool,
        signature: impl Hash,
    ) -> Option<Self> {
        if dir.as_os_str().is_empty() {
            return None;
        }
        let identity = Self::identity(device, tune, signature);
        Self::load(dir.join(format!("{domain}-{identity:016x}.json")))
    }

    pub fn session(device: &wgpu::Device, signature: impl Hash) -> Self {
        Self {
            target: Store::Session(Self::identity(device, true, signature)),
            loaded: None,
            records: Vec::new(),
        }
    }

    fn identity(device: &wgpu::Device, tune: bool, signature: impl Hash) -> u64 {
        let info = device.adapter_info();
        let limits = device.limits();
        // Increment revision when codegen or the measurement policy changes.
        hash((
            "xrs-profile-v4",
            env!("CARGO_PKG_VERSION"),
            info.name,
            info.vendor,
            info.device,
            info.driver,
            info.driver_info,
            info.backend,
            tune,
            (
                limits.max_compute_workgroup_storage_size,
                limits.max_compute_invocations_per_workgroup,
            ),
            signature,
        ))
    }

    pub(super) fn load(path: PathBuf) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let source = path.clone();
        submit(move || {
            let _ = tx.try_send(read(&source));
        })?;
        Some(Self {
            target: Store::Disk(path),
            loaded: Some(PendingRead {
                reply: rx,
                until: Instant::now() + READ_GRACE,
            }),
            records: vec![],
        })
    }

    // While the read is outstanding, the renderer can submit its legal
    // initial plan immediately. After the deadline a cold trial can start.
    // Keep a late reply for future keys, with newer local measurements first.
    pub fn ready(&mut self) -> bool {
        let Some(pending) = &self.loaded else {
            return true;
        };
        match pending.reply.try_recv() {
            Ok(mut disk) => {
                update(&mut disk, &self.records);
                self.records = disk;
            }
            Err(mpsc::TryRecvError::Empty) => return Instant::now() >= pending.until,
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.loaded = None;
        true
    }

    #[cfg(any(xrg_bindings, test))]
    pub fn lookup(&self, key: impl Hash) -> Option<[u64; 4]> {
        self.lookup_race(key).map(|(winner, _)| winner)
    }

    pub fn lookup_race(&self, key: impl Hash) -> Option<([u64; 4], [u64; 3])> {
        let id = hash(key);
        let row = match &self.target {
            Store::Session(scope) => SESSION.with_borrow(|rows| {
                rows.iter()
                    .find(|(s, r)| s == scope && r[0] == id)
                    .map(|(_, r)| *r)
            }),
            Store::Disk(_) => self.records.iter().find(|r| r[0] == id).copied(),
        }?;
        if hash(&row[..8]) != row[8]
            || row[5..8].iter().any(|&ns| ns > 1_000_000_000)
            || !(1..=1_000_000_000).contains(&row[2])
            || row[4] > 1_000_000_000
        {
            return None;
        }
        Some(([row[1], row[2], row[3], row[4]], [row[5], row[6], row[7]]))
    }

    #[cfg(any(xrg_bindings, test))]
    pub fn store(&mut self, key: impl Hash, data: [u64; 4]) {
        self.store_race(key, data, [0; 3]);
    }

    pub fn store_race(&mut self, key: impl Hash, data: [u64; 4], medians: [u64; 3]) {
        self.store_batch(vec![record(hash(key), data, medians)]);
    }

    // A schedule is an atomic group of standard cache rows. One missing
    // row, invalid duration or mixed generation invalidates the entire hint.
    pub fn store_schedule(&mut self, key: u64, order: u64, median: u64, upper: u64, times: &[u64]) {
        if times.is_empty()
            || times.len() > (LIMIT - 1) * 6
            || !(1..=1_000_000_000).contains(&median)
            || !(median..=1_000_000_000).contains(&upper)
            || times.iter().any(|t| !(1..=1_000_000_000).contains(t))
        {
            return;
        }
        let digest = hash((order, median, upper, times));
        let mut rows = vec![record(
            hash((key, 0usize)),
            [order, median, digest, upper],
            [0; 3],
        )];
        for (i, block) in times.chunks(6).enumerate() {
            let mut ns = [0; 6];
            ns[..block.len()].copy_from_slice(block);
            rows.push(record(
                hash((key, i + 1)),
                [digest, ns[0], ns[1], ns[2]],
                [ns[3], ns[4], ns[5]],
            ));
        }
        self.store_batch(rows);
    }

    pub fn lookup_schedule(&self, key: u64, len: usize) -> Option<(u64, u64, u64, Vec<u64>)> {
        if len == 0 || len > (LIMIT - 1) * 6 {
            return None;
        }
        let ([order, median, digest, upper], _) = self.lookup_race((key, 0usize))?;
        if upper < median {
            return None;
        }
        let mut times = Vec::with_capacity(len);
        for i in 1..=len.div_ceil(6) {
            let ([id, a, b, c], [d, e, f]) = self.lookup_race((key, i))?;
            if id != digest {
                return None;
            }
            times.extend([a, b, c, d, e, f].into_iter().take(len - times.len()));
        }
        (times.iter().all(|t| (1..=1_000_000_000).contains(t))
            && digest == hash((order, median, upper, times.as_slice())))
        .then_some((order, median, upper, times))
    }

    fn store_batch(&mut self, batch: Vec<Record>) {
        let dest = match &self.target {
            Store::Session(scope) => {
                SESSION.with_borrow_mut(|rows| {
                    rows.retain(|(s, r)| s != scope || !batch.iter().any(|v| v[0] == r[0]));
                    rows.truncate(LIMIT - batch.len());
                    for row in batch.into_iter().rev() {
                        rows.push_front((*scope, row));
                    }
                });
                return;
            }
            Store::Disk(dest) => dest.clone(),
        };
        update(&mut self.records, &batch);
        let _ = submit(move || {
            if let Err(error) = save(&dest, &batch) {
                tracing::warn!(%error,"cannot save XRS profile");
            }
        });
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn drain() {
    let (send, recv) = mpsc::channel();
    let submitted = submit(move || {
        let _ = send.send(());
    });
    assert!(submitted.is_some(), "profile I/O worker unavailable");
    assert_eq!(recv.recv_timeout(std::time::Duration::from_secs(5)), Ok(()));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn rdg_schedule_rows_commit_together_and_reject_incomplete_histories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.json");
    let mut cache = Cache::load(path.clone()).unwrap();
    drain();
    assert!(cache.ready());
    let durations: Vec<_> = (1..=81).map(|i| i * 1000).collect();
    cache.store_schedule(7, 11, 40_000, 42_000, &durations);
    let expected = Some((11, 40_000, 42_000, durations.clone()));
    assert_eq!(cache.lookup_schedule(7, 81), expected);
    assert!(cache.lookup_schedule(8, 81).is_none());
    assert!(cache.lookup_schedule(7, 79).is_none());
    drain();
    let mut loaded = Cache::load(path.clone()).unwrap();
    drain();
    assert!(loaded.ready());
    assert_eq!(loaded.lookup_schedule(7, 81), expected);
    loaded.records.pop();
    assert!(loaded.lookup_schedule(7, 81).is_none());
    let previous = cache.records[1];
    cache.store_schedule(7, 12, 40_000, 42_000, &durations);
    cache.records[1] = previous;
    assert!(cache.lookup_schedule(7, 81).is_none());
    cache.store_schedule(7, 12, 40_000, 42_000, &[1; 6 * (LIMIT - 1)]);
    cache.store_schedule(7, 13, 40_000, 42_000, &[1; 6 * LIMIT]);
    cache.store_schedule(7, 14, 40_000, 42_000, &[1, 0]);
    assert_eq!(cache.records.len(), LIMIT);
    drain();
    assert_eq!(read(&path), cache.records);
    assert_eq!(cache.lookup_schedule(7, 6 * (LIMIT - 1)).unwrap().0, 12);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn bad_profile_rows_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.json");
    std::fs::write(&path, b"broken").unwrap();
    assert!(read(&path).is_empty());
    std::fs::write(&path, b"[[1,2,3,4,5,6]]").unwrap();
    assert!(read(&path).is_empty());
    std::fs::write(&path, [0; MAX_BYTES as usize + 1]).unwrap();
    assert!(read(&path).is_empty());
    let mut cache = Cache::load(path.clone()).unwrap();
    for id in 0..LIMIT as i32 + 4 {
        cache.store(id, [1, 400, 0, 0]);
    }
    drain();
    assert_eq!(cache.records.len(), LIMIT);
    cache.records = read(&path);
    assert_eq!(cache.records.len(), LIMIT);
    assert!(cache.lookup(0).is_none());
    let newest = LIMIT as i32 + 3;
    assert_eq!(cache.lookup(newest), Some([1, 400, 0, 0]));
    cache.records[0][1] = u64::MAX;
    assert!(cache.lookup(newest).is_none());
    cache.store(21, [1, 0, 0, 0]);
    assert!(cache.lookup(21).is_none());
    cache.store_race(32, [0, 400, 33, 600], [400, 500, 790]);
    drain();
    cache.records = read(&path);
    assert_eq!(
        cache.lookup_race(32),
        Some(([0, 400, 33, 600], [400, 500, 790]))
    );
    cache.records[0][7] += 1;
    assert_eq!(cache.lookup_race(32), None);
    drain();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn rdg_profile_ready_depends_on_elapsed_time_and_preserves_newer_rows() {
    let pending = || {
        let (tx, reply) = mpsc::sync_channel(1);
        let cache = Cache {
            target: Store::Disk(PathBuf::new()),
            loaded: Some(PendingRead {
                reply,
                until: Instant::now() + Duration::from_secs(60),
            }),
            records: Vec::new(),
        };
        (cache, tx)
    };
    let row = |key: u64, cost: u64| record(hash(key), [0, cost, 0, cost], [cost, 200, 300]);
    let (mut cache, tx) = pending();
    for _ in 0..512 {
        assert!(!cache.ready());
    }
    tx.send(vec![row(1, 100)]).unwrap();
    assert!(cache.ready());
    assert_eq!(cache.lookup(1u64), Some([0, 100, 0, 100]));

    let (mut late, tx) = pending();
    late.loaded.as_mut().unwrap().until = Instant::now();
    assert!(late.ready());
    assert!(late.lookup(1u64).is_none());
    late.records.push(row(1, 90));
    tx.send(vec![row(1, 100), row(2, 110)]).unwrap();
    assert!(late.ready());
    assert_eq!(late.lookup(1u64), Some([0, 90, 0, 90]));
    assert_eq!(late.lookup(2u64), Some([0, 110, 0, 110]));
    assert_eq!(late.records.len(), 2);

    let (mut abandoned, tx) = pending();
    drop(tx);
    assert!(abandoned.ready());
    assert!(abandoned.loaded.is_none());
}
