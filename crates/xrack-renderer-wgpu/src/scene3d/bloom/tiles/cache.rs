//! Optional, device-local performance hints. The cache contains no executable
//! code. Cold reads and atomic replacement run on a serial Tokio blocking pool.
use super::{Candidate, Key, Path, Shape};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::PathBuf,
    sync::{OnceLock, mpsc},
};

const LIMIT: usize = 16;
type Record = [u64; 6];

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
        .is_ok_and(|v| v.is_file() && v.len() <= 8192)
        || file.take(8193).read_to_end(&mut bytes).is_err()
        || bytes.len() > 8192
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

pub(super) struct Cache {
    path: PathBuf,
    loaded: Option<mpsc::Receiver<Vec<Record>>>,
    records: Vec<Record>,
    attempts: u8,
}

pub(super) struct Hint {
    pub path: Path,
    pub baseline: u64,
    pub shape: Shape,
    pub shape_ns: u64,
}

impl Cache {
    pub fn open(dir: PathBuf, device: &wgpu::Device, tune: bool) -> Option<Self> {
        if dir.as_os_str().is_empty() {
            return None;
        }
        let info = device.adapter_info();
        let limits = device.limits();
        // Increment revision when codegen or the measurement policy changes.
        let identity = hash((
            "xrs-profile-v1",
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
            include_str!("../../bloom.wgsl"),
        ));
        Self::load(dir.join(format!("bloom-{identity:016x}.json")))
    }

    fn load(path: PathBuf) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let source = path.clone();
        submit(move || {
            let _ = tx.try_send(read(&source));
        })?;
        Some(Self {
            path,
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

    pub fn hint(&self, key: Key, shader: u64) -> Option<Hint> {
        let id = hash((key, shader));
        let row = self.records.iter().find(|r| r[0] == id)?;
        if hash(&row[..5]) != row[5]
            || !(1..=1_000_000_000).contains(&row[2])
            || row[4] > 1_000_000_000
        {
            return None;
        }
        let path = *Path::ALL.get(usize::try_from(row[1]).ok()?)?;
        let shape = *Shape::ALL.get(usize::try_from(row[3]).ok()?)?;
        Some(Hint {
            path,
            baseline: row[2],
            shape,
            shape_ns: row[4],
        })
    }

    pub fn remember(&mut self, key: Key, shader: u64, hint: Hint) {
        let mut row = [
            hash((key, shader)),
            hint.path.index() as u64,
            hint.baseline,
            hint.shape.index() as u64,
            hint.shape_ns,
            0,
        ];
        row[5] = hash(&row[..5]);
        self.records.retain(|r| r[0] != row[0]);
        self.records.insert(0, row);
        self.records.truncate(LIMIT);
        let dest = self.path.clone();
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
    submit(move || send.send(()).unwrap()).unwrap();
    recv.recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn corrupt_and_mismatched_hints_are_not_used() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cache.json");
    std::fs::write(&file, b"bad").unwrap();
    assert!(read(&file).is_empty());
    let k = Key {
        size: [64, 64],
        high: false,
        keep: true,
        per_channel: false,
    };
    let mut cache = Cache::load(file.clone()).unwrap();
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
    cache.records = read(&file);
    assert_eq!(cache.hint(k, 42).unwrap().shape, Shape::Large);
    assert!(cache.hint(k, 43).is_none());
    assert!(cache.hint(Key { high: true, ..k }, 42).is_none());
    cache.records[0][1] = u64::MAX;
    assert!(cache.hint(k, 42).is_none());
}
