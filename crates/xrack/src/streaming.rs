//! Couple asynchronous cell data, owner-thread resources and ECS residency.
//! The active handle can own GPU registrations, navigation data or colliders.
use crate::{
    assets::{AssetPool, AssetUsage},
    ecs::{Registry, World},
    game::partition::{
        Cell, FrameReport, PersistentId, SimulationBudget, StreamingSource, WorldPartition,
    },
    runtime::{SceneScope, SceneToken},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    rc::Rc,
};

#[derive(Clone, Copy, Debug)]
pub struct StreamBudget {
    pub launches: usize,
    pub mounts: usize,
    pub simulation: SimulationBudget,
}
impl Default for StreamBudget {
    fn default() -> Self {
        Self {
            launches: 4,
            mounts: 4,
            simulation: SimulationBudget::default(),
        }
    }
}
#[derive(Debug)]
pub struct StreamReport {
    pub simulation: FrameReport,
    pub blocked: Vec<PersistentId>,
    pub mounted: Vec<Cell>,
    pub released: Vec<Cell>,
    pub waiting_cells: usize,
    pub failures: Vec<(Cell, String)>,
    pub usage: AssetUsage,
}
struct Live<T, H> {
    // Cancel callbacks before dropping the native handle or its CPU data.
    scope: SceneScope,
    handle: H,
    _data: Rc<T>,
}
pub struct WorldStream<T, H> {
    live: BTreeMap<Cell, Live<T, H>>,
    loading: BTreeMap<Cell, SceneScope>,
    cache: AssetPool<Cell, T>,
    group_size: usize,
    prefetch: Vec<Cell>,
    bytes: usize,
}
impl<T: Send + 'static, H> WorldStream<T, H> {
    pub fn new(bytes: usize, workers: usize) -> Self {
        let workers = workers.max(1);
        Self {
            cache: AssetPool::new(bytes, workers),
            group_size: 1,
            prefetch: Vec::new(),
            bytes,
            live: BTreeMap::new(),
            loading: BTreeMap::new(),
        }
    }
    /// Amortize blocking-worker handoffs for small independent payloads.
    /// The global launch/mount limits are always counted in cells.
    pub fn set_group_size(&mut self, size: usize) {
        self.group_size = size.clamp(1, 32);
    }
    /// A priority-ordered, bounded lookahead. Speculative cells never
    /// mount handles, activate ECS rows, or evict the visible working set.
    pub fn set_prefetch(&mut self, cells: &[Cell]) -> io::Result<()> {
        if cells.len() > 128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Too many predicted cells",
            ));
        }
        let mut seen = BTreeSet::new();
        self.prefetch.clear();
        self.prefetch
            .extend(cells.iter().copied().filter(|c| seen.insert(*c)));
        Ok(())
    }
    pub fn get(&self, cell: Cell) -> Option<&H> {
        self.live.get(&cell).map(|v| &v.handle)
    }
    pub fn token(&self, cell: Cell) -> Option<SceneToken> {
        self.live.get(&cell).map(|v| v.scope.token())
    }
    pub fn usage(&self) -> AssetUsage {
        self.cache.usage()
    }
    /// Cancel all scopes and drop owner-thread handles. In-flight loaders
    /// retain their reservations until the final completion is collected.
    pub fn clear(&mut self) {
        self.prefetch.clear();
        self.live.clear();
        self.loading.clear();
        self.cache.poll();
        self.cache.trim();
    }
    pub fn trim(&mut self) {
        self.cache.trim();
    }
    /// Bound future admissions by the space left after render reservations.
    /// Existing leases and running jobs remain charged until released.
    pub fn set_admission_limit(&mut self, bytes: usize) {
        self.bytes = bytes;
        if self
            .cache
            .usage()
            .resident_bytes
            .saturating_add(self.cache.usage().loading_bytes)
            > bytes
        {
            self.cache.trim();
        }
    }
    pub fn cells(&self) -> impl Iterator<Item = (Cell, &H)> {
        self.live.iter().map(|(&cell, live)| (cell, &live.handle))
    }
    /// Advance once before the fixed update. The load callback runs on Tokio.
    /// Mount each result on the calling thread, returning an owning handle.
    /// Budget exhaustion defers work. A failed load never wakes a root.
    pub fn advance(
        &mut self,
        (partition, world, registry): (&mut WorldPartition, &mut World, &Registry),
        (tick, sources): (u64, &[StreamingSource]),
        budget: StreamBudget,
        estimate: impl Fn(Cell) -> usize,
        load: impl Fn(Cell, SceneToken) -> Result<T, String> + Clone + Send + 'static,
        mount: impl FnMut(Cell, &T, SceneToken) -> Result<H, String>,
    ) -> io::Result<StreamReport> {
        self.advance_checked(
            (partition, world, registry),
            (tick, sources),
            budget,
            estimate,
            load,
            mount,
            |_, _, _| true,
        )
    }

    /// Also check the destination's installed navigation and collider data.
    #[allow(clippy::too_many_arguments)]
    pub fn advance_checked(
        &mut self,
        (partition, world, registry): (&mut WorldPartition, &mut World, &Registry),
        (tick, sources): (u64, &[StreamingSource]),
        budget: StreamBudget,
        estimate: impl Fn(Cell) -> usize,
        load: impl Fn(Cell, SceneToken) -> Result<T, String> + Clone + Send + 'static,
        mut mount: impl FnMut(Cell, &T, SceneToken) -> Result<H, String>,
        mut enter: impl FnMut(PersistentId, crate::game::partition::WorldPosition, &H) -> bool,
    ) -> io::Result<StreamReport> {
        if tick <= partition.tick() || budget.simulation.periods.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid partition tick or period",
            ));
        }
        // Validate the plan before consuming motion. Crossings require an
        // already installed destination, including its collider/navigation data.
        let mut plan = partition.plan(sources)?;
        let (moved, blocked) = partition.collect_ready(world, |id, p| {
            self.get(p.cell).is_some_and(|h| enter(id, p, h))
        })?;
        if moved != 0 {
            plan = partition.plan(sources)?;
        }
        let mut released = vec![];
        let mut release = |live: &mut BTreeMap<Cell, Live<T, H>>, p: &WorldPartition| {
            let occupied = p.active_cells().collect::<BTreeSet<_>>();
            live.retain(|cell, _| {
                let keep = plan.tier(*cell).is_some() || occupied.contains(cell);
                if !keep {
                    released.push(*cell);
                }
                keep
            });
        };
        release(&mut self.live, partition);
        self.loading
            .retain(|cell, _| plan.tier(*cell).is_some() || self.prefetch.contains(cell));
        let mut failures = self.cache.poll();
        self.loading.retain(|cell, _| self.cache.pending(cell));
        let mut mounted = vec![];
        let mut candidates = Vec::new();
        for &cell in plan.cells() {
            if self.live.contains_key(&cell) {
                continue;
            }
            if let Some(data) = self.cache.get(&cell) {
                let scope = self.loading.remove(&cell).unwrap_or_default();
                if mounted.len() >= budget.mounts {
                    continue;
                }
                match mount(cell, &data, scope.token()) {
                    Ok(handle) => {
                        self.live.insert(
                            cell,
                            Live {
                                scope,
                                handle,
                                _data: data,
                            },
                        );
                        mounted.push(cell);
                    }
                    Err(e) => failures.push((cell, e)),
                }
            } else if !self.loading.contains_key(&cell) && !failures.iter().any(|(c, _)| *c == cell)
            {
                candidates.push(cell);
            }
        }
        let free = self.cache.available_workers();
        let wanted = free.saturating_mul(self.group_size).min(budget.launches);
        if wanted != 0 {
            let usage = self.cache.usage();
            let mut remaining = self
                .bytes
                .saturating_sub(usage.loading_bytes + usage.pinned_bytes);
            let speculative = !self.prefetch.is_empty()
                && plan.cells().iter().all(|cell| self.live.contains_key(cell));
            if speculative {
                // A speculative task only consumes spare capacity. In
                // particular, a cell loaded but awaiting a mount is protected.
                remaining = self
                    .bytes
                    .saturating_sub(usage.resident_bytes.saturating_add(usage.loading_bytes));
                for &cell in &self.prefetch {
                    if !self.live.contains_key(&cell)
                        && !self.loading.contains_key(&cell)
                        && !failures.iter().any(|(c, _)| *c == cell)
                        && self.cache.get(&cell).is_none()
                    {
                        candidates.push(cell);
                    }
                }
            }
            let mut jobs = vec![];
            for cell in candidates {
                if jobs.len() >= wanted {
                    break;
                }
                if self.cache.pending(&cell) {
                    continue;
                }
                let bytes = estimate(cell);
                if bytes == 0 || bytes > self.bytes {
                    if !speculative {
                        failures.push((cell, "cell exceeds stream budget".into()));
                    }
                    continue;
                }
                if bytes > remaining {
                    continue;
                }
                remaining -= bytes;
                jobs.push((cell, bytes, SceneScope::new()));
            }
            let chunk = jobs.len().div_ceil(free).max(1);
            let mut iter = jobs.into_iter();
            loop {
                let group = iter.by_ref().take(chunk).collect::<Vec<_>>();
                if group.is_empty() {
                    break;
                }
                let input: Vec<_> = group
                    .iter()
                    .map(|(key, bytes, scope)| (*key, *bytes, scope.token()))
                    .collect();
                let run = load.clone();
                match self.cache.preload_group(&input, run) {
                    Ok(()) => {
                        for (cell, _, scope) in group {
                            self.loading.insert(cell, scope);
                        }
                    }
                    Err(e) => {
                        failures.extend(group.into_iter().map(|(cell, _, _)| (cell, e.clone())))
                    }
                }
            }
        }
        let simulation =
            partition.advance(world, registry, tick, &plan, budget.simulation, |cell| {
                self.live.contains_key(&cell)
            })?;
        release(&mut self.live, partition);
        Ok(StreamReport {
            simulation,
            blocked,
            mounted,
            released,
            failures,
            usage: self.cache.usage(),
            waiting_cells: plan
                .cells()
                .iter()
                .filter(|c| !self.live.contains_key(*c))
                .count(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::partition::{Resolution, WorldPosition};
    use std::{thread, time::Duration};
    fn source(x: i64) -> StreamingSource {
        StreamingSource {
            center: [x, 0],
            full: 0,
            reduced: 0,
            background: 0,
            retain: 0,
        }
    }
    #[test]
    fn lookahead_warms_without_mounting_and_is_consumed_on_entry() -> io::Result<()> {
        let mut partition = WorldPartition::new("prefetch");
        let mut world = World::default();
        let registry = Registry::default();
        partition.seal()?;
        let mut stream = WorldStream::<i64, i64>::new(16, 1);
        stream.set_prefetch(&[[1, 0], [1, 0]])?;
        assert!(stream.set_prefetch(&[[9, 9]; 129]).is_err());
        let mut tick = 0;
        let mut update = |stream: &mut WorldStream<i64, i64>, x, launches| {
            tick += 1;
            stream.advance(
                (&mut partition, &mut world, &registry),
                (tick, &[source(x)]),
                StreamBudget {
                    launches,
                    ..Default::default()
                },
                |_| 8,
                |[x, _], _| Ok(x),
                |_, &data, _| Ok(data),
            )
        };
        for _ in 0..200 {
            let r = update(&mut stream, 0, 1)?;
            assert!(r.failures.is_empty());
            if r.usage.resident_bytes == 16 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(stream.usage().resident_bytes, 16);
        assert_eq!(stream.get([0, 0]), Some(&0));
        assert!(stream.token([1, 0]).is_none());
        stream.set_prefetch(&[])?;
        let report = update(&mut stream, 1, 0)?;
        assert_eq!(report.mounted, [[1, 0]]);
        assert_eq!(stream.get([1, 0]), Some(&1));
        assert_eq!(report.waiting_cells, 0);
        Ok(())
    }

    #[test]
    fn residency_follows_mount_and_final_sleep() -> io::Result<()> {
        let mut p = WorldPartition::new("stream");
        let mut world = World::default();
        let registry = Registry::default();
        for i in 1..=2 {
            p.insert(
                PersistentId(i),
                WorldPosition::default(),
                Default::default(),
            )?;
        }
        p.seal()?;
        let mut stream = WorldStream::<u32, u32>::new(4, 1);
        let mut budget = StreamBudget::default();
        budget.simulation.sleep = 1;
        let mut rejected = false;
        let mut advance = |stream: &mut WorldStream<u32, u32>, p: &mut WorldPartition, x| {
            let tick = p.tick() + 1;
            stream.advance(
                (p, &mut world, &registry),
                (tick, &[source(x)]),
                budget,
                |_| 4,
                |[x, _], _| Ok(x as u32),
                |_, &value, token| {
                    assert!(token.is_alive());
                    if !std::mem::replace(&mut rejected, true) {
                        return Err("mount rejected".into());
                    }
                    Ok(value)
                },
            )
        };
        for _ in 0..200 {
            let r = advance(&mut stream, &mut p, 0)?;
            if !r.failures.is_empty() {
                assert_eq!(p.active_len(), 0);
            }
            if p.active_len() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(p.active_len(), 2);
        let original = stream.token([0, 0]).unwrap();
        let r = advance(&mut stream, &mut p, 1)?;
        assert!(r.released.is_empty() && original.is_alive());
        assert_eq!(r.usage.pinned_bytes, 4);
        assert_eq!(p.active_len(), 1);
        let r = advance(&mut stream, &mut p, 1)?;
        assert!(!original.is_alive());
        assert_eq!(r.released, [[0, 0]]);
        assert_eq!(p.resolve(PersistentId(1)), Resolution::Asleep);
        for _ in 0..200 {
            let r = advance(&mut stream, &mut p, 1)?;
            assert!(r.usage.loading_bytes + r.usage.resident_bytes <= 4);
            if r.waiting_cells == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(stream.get([1, 0]), Some(&1));
        Ok(())
    }
    #[test]
    fn canceled_load_cannot_publish_after_a_rapid_return() -> io::Result<()> {
        use std::sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        };
        let mut p = WorldPartition::new("cancel");
        let mut w = World::default();
        let registry = Registry::default();
        let mut stream = WorldStream::<u32, u32>::new(8, 2);
        let attempts = Arc::new(AtomicU32::new(0));
        let mut run = |sources: &[StreamingSource]| {
            let tick = p.tick() + 1;
            let attempts = attempts.clone();
            stream.advance(
                (&mut p, &mut w, &registry),
                (tick, sources),
                StreamBudget::default(),
                |_| 4,
                move |_, token| {
                    let n = attempts.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        for _ in 0..200 {
                            if !token.is_alive() {
                                break;
                            }
                            thread::sleep(Duration::from_millis(2));
                        }
                    }
                    Ok(n)
                },
                |_, &value, _| {
                    assert!(value > 0);
                    Ok(value)
                },
            )
        };
        run(&[source(0)])?;
        for _ in 0..200 {
            if attempts.load(Ordering::SeqCst) > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        run(&[])?;
        for _ in 0..200 {
            if run(&[source(0)])?.waiting_cells == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(stream.get([0, 0]), Some(&1));
        Ok(())
    }
}
