//! Device-local performance hints. The cache contains no executable
//! code. Cold reads and atomic replacement run on a serial Tokio blocking pool.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::PathBuf,
    sync::{OnceLock, mpsc},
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

fn hash(value: impl Hash) -> u64 {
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

fn save(path: &std::path::Path, record: Record) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("no profile directory"))?;
    std::fs::create_dir_all(dir)?;
    let mut data = read(path);
    data.retain(|v| v[0] != record[0]);
    data.insert(0, record);
    data.truncate(LIMIT);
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
pub(super) struct Cache {
    target: Store,
    loaded: Option<mpsc::Receiver<Vec<Record>>>,
    records: Vec<Record>,
    attempts: u8,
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
            attempts: 0,
        }
    }

    fn identity(device: &wgpu::Device, tune: bool, signature: impl Hash) -> u64 {
        let info = device.adapter_info();
        let limits = device.limits();
        // Increment revision when codegen or the measurement policy changes.
        hash((
            "xrs-profile-v2",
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
            loaded: Some(rx),
            records: vec![],
            attempts: 0,
        })
    }

    // Do not block rendering while storage is busy. After three attempts
    // simply calibrate and ignore a late read.
    pub fn ready(&mut self) -> bool {
        if let Some(rx) = &self.loaded {
            match rx.try_recv() {
                Ok(records) => self.records = records,
                Err(mpsc::TryRecvError::Empty) if self.attempts < 3 => {
                    self.attempts += 1;
                    return false;
                }
                Err(_) => {}
            }
            self.loaded = None;
        }
        true
    }

    #[cfg(any(xrg_experiment, test))]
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

    #[cfg(any(xrg_experiment, test))]
    pub fn store(&mut self, key: impl Hash, data: [u64; 4]) {
        self.store_race(key, data, [0; 3]);
    }

    pub fn store_race(&mut self, key: impl Hash, data: [u64; 4], medians: [u64; 3]) {
        let row = record(hash(key), data, medians);
        let dest = match &self.target {
            Store::Session(scope) => {
                SESSION.with_borrow_mut(|rows| {
                    rows.retain(|(s, r)| s != scope || r[0] != row[0]);
                    rows.truncate(63);
                    rows.push_front((*scope, row));
                });
                return;
            }
            Store::Disk(dest) => dest.clone(),
        };
        self.records.retain(|r| r[0] != row[0]);
        self.records.insert(0, row);
        self.records.truncate(LIMIT);
        let _ = submit(move || {
            if let Err(error) = save(&dest, row) {
                tracing::warn!(%error,"cannot save XRS profile");
            }
        });
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn drain() {
    let (send, recv) = mpsc::channel();
    let submitted = submit(move || {
        let _ = send.send(());
    });
    assert!(submitted.is_some(), "profile I/O worker unavailable");
    assert_eq!(recv.recv_timeout(std::time::Duration::from_secs(5)), Ok(()));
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
