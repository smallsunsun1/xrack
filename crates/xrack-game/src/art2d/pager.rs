//! The loader never mutates a live map. A complete, verified window is
//! committed at a frame boundary. The request interface also works on Wasm.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fetch {
    pub generation: u64,
    pub region: Region,
    pub file: String,
}
#[derive(Default)]
pub struct Pager {
    generation: u64,
    names: BTreeMap<Region, String>,
    desired: BTreeSet<Region>,
    pending: BTreeSet<Region>,
    staged: BTreeMap<Region, Vec<u8>>,
    edits: BTreeMap<Region, Vec<u8>>,
    scheduled: bool,
}
impl Pager {
    pub fn new(index: &WorldIndex) -> Result<Self> {
        index.world()?;
        Ok(Self {
            names: index.chunks.iter().cloned().collect(),
            ..Self::default()
        })
    }
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn changes(&self) -> &BTreeMap<Region, Vec<u8>> {
        &self.edits
    }
    pub fn desired(&self) -> &BTreeSet<Region> {
        &self.desired
    }
    pub fn plan(
        &mut self,
        map: &WorldMap,
        regions: impl IntoIterator<Item = Region>,
    ) -> Result<Vec<Fetch>> {
        let mut desired = BTreeSet::new();
        for k in regions {
            require(k.valid(), "Requested region outside world")?;
            desired.insert(k);
            require(
                desired.len() <= 8192,
                "Streaming window exceeds 8192 regions",
            )?;
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("Streaming generation overflow")?;
        self.staged.retain(|k, _| desired.contains(k));
        let mut requests = vec![];
        self.pending.clear();
        for &region in &desired {
            if !self.staged.contains_key(&region)
                && !self.edits.contains_key(&region)
                && !map.resident(region)
                && let Some(file) = self.names.get(&region)
            {
                self.pending.insert(region);
                requests.push(Fetch {
                    generation,
                    region,
                    file: file.clone(),
                });
            }
        }
        self.desired = desired;
        self.generation = generation;
        self.scheduled = true;
        Ok(requests)
    }
    /// Prefer the current view. Preload a halo in the direction of travel
    /// without requiring sparse empty cells to occupy memory.
    pub fn prefetch(
        &mut self,
        index: &WorldIndex,
        map: &WorldMap,
        bounds: [Point; 2],
        ahead: Point,
        margin: u32,
        capacity: usize,
    ) -> Result<Vec<Fetch>> {
        require(
            valid(ahead) && margin <= 16 && (1..=8192).contains(&capacity),
            "Invalid prefetch settings",
        )?;
        let center = mul(add(bounds[0], bounds[1]), 0.5);
        let needed = index.window(center, bounds)?;
        let dirty = map.regions().collect::<BTreeSet<_>>();
        let known = |k: &Region| {
            self.names.contains_key(k) || self.edits.contains_key(k) || dirty.contains(k)
        };
        let mut target = needed.into_iter().filter(&known).collect::<BTreeSet<_>>();
        require(
            target.len() <= capacity,
            "Viewport exceeds the chunk budget",
        )?;
        let dest = add(center, ahead);
        let span = mul(map.layout.size, margin as f32 * CHUNK as f32);
        let extended = [
            sub(add(bounds[0], ahead), span),
            add(add(bounds[1], ahead), span),
        ];
        let mut forecast = index
            .window(dest, extended)?
            .into_iter()
            .filter(|k| known(k) && !target.contains(k))
            .collect::<Vec<_>>();
        forecast.sort_by(|a, b| {
            let score = |k: Region| {
                let d = sub(map.layout.center(k.cell(CHUNK_CELLS / 2 + 16)), dest);
                dot(d, d)
            };
            score(*a).total_cmp(&score(*b))
        });
        target.extend(forecast.into_iter().take(capacity - target.len()));
        self.plan(map, target)
    }
    /// Late I/O from a cancelled generation cannot resurrect a stale region.
    pub fn accept(&mut self, request: &Fetch, bytes: Vec<u8>) -> Result<bool> {
        if request.generation != self.generation || !self.pending.contains(&request.region) {
            return Ok(false);
        }
        require(
            bytes.len() <= 262144
                && self.names.get(&request.region) == Some(&request.file)
                && crate::asset_id::matches(&request.file, &bytes),
            "Invalid streamed region checksum",
        )?;
        self.pending.remove(&request.region);
        self.staged.insert(request.region, bytes);
        Ok(true)
    }
    pub fn commit(&mut self, map: &mut WorldMap) -> Result<bool> {
        if !self.scheduled || !self.pending.is_empty() {
            return Ok(false);
        }
        let window = self.desired.clone();
        if let Err(e) = map.stream(window, self) {
            self.staged.clear();
            self.scheduled = false;
            return Err(e);
        }
        self.staged.clear();
        self.scheduled = false;
        Ok(true)
    }
}
impl ChunkStore for Pager {
    fn load(&mut self, k: Region) -> Result<Option<Vec<u8>>> {
        if let Some(data) = self.edits.get(&k).or_else(|| self.staged.get(&k)) {
            return Ok(Some(data.clone()));
        }
        require(!self.names.contains_key(&k), "Region not prefetched")?;
        Ok(None)
    }
    fn save(&mut self, k: Region, data: &[u8]) -> Result<()> {
        if self
            .names
            .get(&k)
            .is_some_and(|name| crate::asset_id::matches(name, data))
        {
            self.edits.remove(&k);
        } else {
            self.edits.insert(k, data.to_vec());
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use self::native::RegionIo;
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    };
    type Reply = (Fetch, Result<Vec<u8>>);
    /// Bounded decode queue. Dropping the receiver releases blocked senders.
    pub struct RegionIo {
        generation: Arc<AtomicU64>,
        jobs: Vec<mpsc::Sender<Vec<Fetch>>>,
        replies: mpsc::Receiver<Reply>,
    }
    impl RegionIo {
        pub fn new(read: impl Fn(&str) -> Result<Vec<u8>> + Send + Sync + 'static) -> Result<Self> {
            let (tx, replies) = mpsc::sync_channel(16);
            let read = Arc::new(read);
            let generation = Arc::new(AtomicU64::new(0));
            let mut jobs = vec![];
            for i in 0..2 {
                let (start, work) = mpsc::channel::<Vec<Fetch>>();
                let send = tx.clone();
                let read = read.clone();
                let latest = generation.clone();
                std::thread::Builder::new()
                    .name(format!("xrack-region-{i}"))
                    .spawn(move || {
                        while let Ok(group) = work.recv() {
                            for ticket in group {
                                if ticket.generation != latest.load(Ordering::Acquire) {
                                    break;
                                }
                                let bytes = read(&ticket.file);
                                if send.send((ticket, bytes)).is_err() {
                                    return;
                                }
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?;
                jobs.push(start);
            }
            Ok(Self {
                generation,
                jobs,
                replies,
            })
        }
        pub fn submit(&self, pager: &Pager, requests: Vec<Fetch>) -> Result<()> {
            let mut work = [vec![], vec![]];
            for (i, item) in requests.into_iter().enumerate() {
                require(
                    item.generation == pager.generation(),
                    "Request batch is obsolete",
                )?;
                work[i % 2].push(item);
            }
            self.generation.store(pager.generation(), Ordering::Release);
            for (sender, jobs) in self.jobs.iter().zip(work) {
                if !jobs.is_empty() {
                    sender.send(jobs).map_err(|_| "Map worker stopped")?;
                }
            }
            Ok(())
        }
        pub fn poll(&self, pager: &mut Pager, map: &mut WorldMap) -> Result<bool> {
            for (ticket, data) in self.replies.try_iter() {
                if ticket.generation == pager.generation() {
                    pager.accept(&ticket, data?)?;
                }
            }
            pager.commit(map)
        }
    }
}
