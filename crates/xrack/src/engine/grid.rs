//! Frame-budgeted static-world streaming. Region simulation and physics
//! stay on the owner thread. Workers only decode cell-local visual data.
use super::*;
use crate::{
    assets::AssetPool,
    game::{
        content::{Object, Snapshot, hlod::Hlod},
        partition::{Cell, CellPlan, SimulationTier, StreamingSource, WorldPosition},
    },
    runtime::{
        Quaternion3D, SceneScope,
        scene3d::{Point3D, Transform3D, Vector3D},
    },
};
use std::{mem::size_of, sync::Arc};

type Key = (Cell, SimulationTier);
type Appearance = dyn Fn(&Object, SimulationTier) -> Result<RenderStyle, String> + Send + Sync;

#[derive(Clone, Copy, Debug)]
pub struct GridBudget {
    pub cache_bytes: usize,
    pub workers: usize,
    pub max_cells: usize,
    pub max_launches: usize,
    pub max_commits: usize,
    /// Includes outgoing rows, which can require moving an unrelated tail.
    pub max_rows: usize,
    /// Soft CPU deadline. A single admitted cell is committed atomically.
    pub work: Duration,
    pub target: Duration,
    /// Chebyshev distance in cells. Zero disables automatic rebasing.
    pub rebase_at: u64,
}
impl Default for GridBudget {
    fn default() -> Self {
        Self {
            cache_bytes: 64 << 20,
            workers: 4,
            max_cells: 512,
            max_launches: 8,
            max_commits: 8,
            max_rows: 8192,
            work: Duration::from_millis(3),
            target: Duration::from_micros(16667),
            rebase_at: 16,
        }
    }
}
#[derive(Default, Clone, Debug)]
pub struct GridReport {
    pub origin: Cell,
    pub shift: [f64; 3],
    pub launched: usize,
    pub prefetched: usize,
    pub read_bytes: usize,
    pub cancelled: usize,
    pub committed: usize,
    pub released: usize,
    pub deferred: usize,
    pub rows: usize,
    pub cost_limit: usize,
    pub detail: [usize; 3],
    pub instances: usize,
    pub shards_added: usize,
    pub shards_released: usize,
    pub elapsed: Duration,
    pub failures: Vec<(Cell, String)>,
}

pub struct WorldGrid {
    snapshot: Arc<Snapshot>,
    hlod: Option<Arc<Hlod>>,
    appearance: Arc<Appearance>,
    origin: Cell,
    budget: GridBudget,
    allowance: usize,
    preview: BTreeMap<Key, bool>,
    owner: Option<crate::ecs::Revision>,
    cache: AssetPool<Key, PreparedPage>,
    requested: BTreeMap<Key, SceneScope>,
    resident: BTreeMap<Cell, (SimulationTier, StaticPage)>,
    schema: Option<RenderSchema>,
}
impl WorldGrid {
    /// The catalog must contain only static scenery. The first source
    /// controls origin selection, all sources contribute to detail and demand.
    pub fn new(
        snapshot: Arc<Snapshot>,
        hlod: Option<Hlod>,
        origin: Cell,
        budget: GridBudget,
        appearance: impl Fn(&Object, SimulationTier) -> Result<RenderStyle, String>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, String> {
        if budget.work.is_zero()
            || budget.target.is_zero()
            || [
                budget.cache_bytes,
                budget.workers,
                budget.max_cells,
                budget.max_commits,
                budget.max_launches,
                budget.max_rows,
            ]
            .contains(&0)
        {
            return Err("invalid grid budget".into());
        }
        if hlod.as_ref().is_some_and(|h| !h.matches(&snapshot)) {
            return Err("stale HLOD input".into());
        }
        Ok(Self {
            snapshot,
            hlod: hlod.map(Arc::new),
            appearance: Arc::new(appearance),
            origin,
            budget,
            allowance: budget.max_rows,
            preview: BTreeMap::new(),
            owner: None,
            cache: AssetPool::new(budget.cache_bytes, budget.workers),
            requested: BTreeMap::new(),
            resident: BTreeMap::new(),
            schema: None,
        })
    }
    /// Hint the next source union. Only spare workers prepare these cells.
    /// A prediction never mounts scenery, changes physics or moves the origin.
    /// Pass an empty slice to withdraw it. Repeated hints do not retry an
    /// evicted prediction until it is needed or leaves the predicted set.
    pub fn predict(&mut self, sources: &[StreamingSource]) -> Result<(), String> {
        let plan = CellPlan::build(sources, []).map_err(|e| e.to_string())?;
        let mut next = BTreeMap::new();
        for &cell in plan.cells() {
            if self.snapshot.entry(cell).is_none() {
                continue;
            }
            let Some(t) = plan.tier(cell) else {
                continue;
            };
            let key = (
                cell,
                if self.hlod.is_none() {
                    SimulationTier::Full
                } else {
                    t
                },
            );
            next.insert(key, self.preview.get(&key).copied().unwrap_or(false));
        }
        if next.len() > self.budget.max_cells {
            return Err("forecast exceeds cell limit".into());
        }
        self.preview = next;
        Ok(())
    }
    pub fn origin(&self) -> Cell {
        self.origin
    }
    pub fn usage(&self) -> AssetUsage {
        self.cache.usage()
    }
    pub fn cells(&self) -> impl Iterator<Item = (Cell, SimulationTier, &StaticPage)> {
        self.resident
            .iter()
            .map(|(&cell, (tier, p))| (cell, *tier, p))
    }
    fn cost(&self, key: Key) -> Result<(usize, usize), String> {
        if let Some(cost) = self.hlod.as_ref().and_then(|h| h.cost(key.0, key.1)) {
            return Ok(cost);
        }
        let e = self.snapshot.entry(key.0).ok_or("missing grid cell")?;
        Ok((e.payload.bytes as usize, e.objects.len()))
    }
    fn load(
        &mut self,
        key: Key,
        schema: &RenderSchema,
        report: &mut GridReport,
    ) -> Result<(), String> {
        let (bytes, count) = self.cost(key)?;
        let reserve = bytes.saturating_add(count.saturating_mul(
            size_of::<StaticPlacement>() * 2
                + size_of::<Object>()
                + size_of::<crate::renderer::gpu_world::Actor>(),
        ));
        if reserve > self.budget.cache_bytes || count > self.budget.max_rows {
            return Err("split oversized grid cell".into());
        }
        let used = self.cache.usage();
        if used
            .loading_bytes
            .saturating_add(used.pinned_bytes)
            .saturating_add(reserve)
            > self.budget.cache_bytes
        {
            return Ok(());
        }
        let snapshot = self.snapshot.clone();
        let hlod = self.hlod.clone();
        let schema = schema.clone();
        let appearance = self.appearance.clone();
        let scope = SceneScope::new();
        self.cache
            .preload(key, reserve, scope.token(), move |token| {
                let (cell, tier) = key;
                let rows = if let Some(h) = hlod {
                    h.read(&snapshot, cell, tier)
                } else {
                    snapshot.read(cell)
                }
                .map_err(|e| e.to_string())?;
                let mut page = Vec::with_capacity(rows.len());
                for row in rows {
                    if !token.is_alive() {
                        return Err("retired cell".into());
                    }
                    let [x, y, z] = row.position;
                    let s = row.scale;
                    let mut style = appearance(&row, tier)?;
                    style.layers = row.layers;
                    if tier != SimulationTier::Full {
                        style.pickable = false;
                    }
                    page.push(StaticPlacement {
                        source: Authored { key: row.id, cell },
                        model: Model {
                            prefab: row.asset,
                            transform: Transform3D::from_trs(
                                Point3D::new(x, y, z),
                                Quaternion3D::from_axis_angle(Vector3D::new(0., 1., 0.), row.yaw),
                                Vector3D::new(s, s, s),
                            ),
                        },
                        style,
                    });
                }
                schema.prepare_page(page)
            })?;
        self.requested.insert(key, scope);
        report.launched += 1;
        report.read_bytes += bytes;
        Ok(())
    }
    /// Drive once per rendered frame, immediately after extraction. Pass
    /// the preceding end-to-end frame interval, or None for fixed limits.
    /// The return value includes the offset to apply to external camera data.
    pub fn update<H: GameHost>(
        &mut self,
        rt: &mut GameRuntime<H>,
        sources: &[StreamingSource],
        previous: Option<Duration>,
    ) -> Result<GridReport, String> {
        if rt.closed {
            return Err("runtime already shut down".into());
        }
        let revision = rt.app.world.revision();
        if self.owner.is_some_and(|r| !r.same_world(revision)) {
            return Err("grid belongs to another ECS world".into());
        }
        let started = Instant::now();
        let budget = self.budget;
        let plan =
            CellPlan::build(sources, self.resident.keys().copied()).map_err(|e| e.to_string())?;
        let desired = plan
            .cells()
            .iter()
            .filter(|&&c| self.snapshot.entry(c).is_some())
            .copied()
            .collect::<Vec<_>>();
        if desired.len() > budget.max_cells {
            return Err("grid source union exceeds resident cell limit".into());
        }
        let tier = |c: Cell| {
            plan.tier(c).map(|t| {
                if self.hlod.is_none() {
                    SimulationTier::Full
                } else {
                    t
                }
            })
        };
        let schema = rt.render.schema();
        if self.schema.as_ref().is_some_and(|s| *s != schema) {
            return Err("drain the grid before changing render projection rules".into());
        }
        let mut limits = rt.limits();
        limits.cpu_bytes = limits
            .cpu_bytes
            .checked_sub(budget.cache_bytes as u64)
            .ok_or("grid cache exceeds CPU budget")?;
        limits.check(rt.render.reservation())?;
        if self.schema.is_none() {
            self.schema = Some(schema.clone());
            self.owner = Some(revision);
        }
        if let Some(dt) = previous {
            if dt > budget.target.saturating_add(budget.target / 12) {
                self.allowance = (self.allowance / 2).max(1);
            } else if dt < budget.target {
                self.allowance = self
                    .allowance
                    .saturating_add((budget.max_rows / 8).max(1))
                    .min(budget.max_rows);
            }
        } else {
            self.allowance = budget.max_rows;
        }
        let mut report = GridReport {
            cost_limit: self.allowance,
            origin: self.origin,
            ..Default::default()
        };
        let before = self.requested.len();
        self.requested
            .retain(|&(cell, t), _| tier(cell) == Some(t) || self.preview.contains_key(&(cell, t)));
        report.cancelled = before - self.requested.len();
        for (key, err) in self.cache.poll() {
            if self.requested.remove(&key).is_some() && tier(key.0) == Some(key.1) {
                report.failures.push((key.0, err));
            }
        }
        self.requested.retain(|k, _| self.cache.pending(k));
        if let Some(first) = sources.first()
            && budget.rebase_at > 0
            && (0..2).any(|i| self.origin[i].abs_diff(first.center[i]) >= budget.rebase_at)
        {
            report.shift = rt
                .render
                .shift_cells(&mut rt.app.world, self.origin, first.center)?;
            self.origin = first.center;
            report.origin = self.origin;
        }
        let mut queue: Vec<_> = self
            .resident
            .keys()
            .filter(|&&cell| tier(cell).is_none())
            .map(|&c| (c, None))
            .collect();
        for cell in desired {
            let requested = tier(cell);
            if self.resident.get(&cell).map(|v| v.0) != requested {
                queue.push((cell, requested));
            }
        }
        report.deferred = queue.len();
        let mut uploads = vec![];
        let mut loads = vec![];
        for (cell, target) in queue {
            let old = self
                .resident
                .get(&cell)
                .map_or(0, |(_, p)| p.members().len());
            if let Some(t) = target {
                let key = (cell, t);
                if let Some(page) = self.cache.get(&key) {
                    let cost = old + page.len();
                    uploads.push((cell, Some((t, page)), cost));
                } else if !self.cache.pending(&key) {
                    loads.push(key);
                }
            } else {
                uploads.push((cell, None, old));
            }
        }
        // Launch before releasing the ready leases so a tight cache cannot
        // evict a page just selected for this frame.
        for key in loads {
            if report.launched >= budget.max_launches || !self.cache.worker_available() {
                break;
            }
            if report.failures.iter().any(|(cell, _)| *cell == key.0) {
                continue;
            }
            self.load(key, &schema, &mut report)?;
        }
        if report.deferred == 0 && !self.preview.is_empty() {
            let spare = self
                .cache
                .available_workers()
                .saturating_sub(1)
                .min(budget.max_launches);
            let hints = self
                .preview
                .iter()
                .filter(|(_, tried)| !**tried)
                .map(|(&k, _)| k)
                .collect::<Vec<_>>();
            for key in hints {
                if report.launched >= spare {
                    break;
                }
                if self.resident.get(&key.0).map(|p| p.0) == Some(key.1) {
                    continue;
                }
                if self.cache.pending(&key) || self.cache.get(&key).is_some() {
                    self.preview.insert(key, true);
                    continue;
                }
                let before = report.launched;
                self.load(key, &schema, &mut report)?;
                if report.launched != before {
                    self.preview.insert(key, true);
                    report.prefetched += 1;
                }
            }
        }
        for (cell, target, cost) in uploads {
            // Allow one indivisible cell to exceed the soft adaptive target,
            // never the configured hard limit. Otherwise starvation is possible.
            if cost > budget.max_rows {
                return Err("grid transition exceeds hard row budget".into());
            }
            if report.committed >= budget.max_commits
                || (report.committed > 0
                    && (report.rows + cost > self.allowance || started.elapsed() >= budget.work))
            {
                break;
            }
            if target.is_some()
                && !self.resident.contains_key(&cell)
                && self.resident.len() >= budget.max_cells
            {
                break;
            }
            let delta = WorldPosition {
                cell,
                local: [0.; 3],
            }
            .relative_to(self.origin);
            let mut empty = StaticPage::default();
            let old = self.resident.get_mut(&cell).map_or(&mut empty, |(_, p)| p);
            let next = target.as_ref().map(|(_, p)| p.translated(delta));
            let stats = rt
                .render
                .replace_page(&mut rt.app.world, old, next, limits)?;
            report.shards_added += stats.allocated;
            report.shards_released += stats.released;
            if let Some((t, _)) = target {
                if let Some(v) = self.resident.get_mut(&cell) {
                    v.0 = t;
                } else {
                    self.resident.insert(cell, (t, empty));
                }
            } else {
                self.resident.remove(&cell);
                report.released += 1;
            }
            report.rows += cost;
            report.committed += 1;
            report.deferred -= 1;
        }
        for (_, tier, page) in self.cells() {
            report.detail[tier as usize] += 1;
            report.instances += page.members().len();
        }
        if sources.is_empty()
            && self.resident.is_empty()
            && self.preview.is_empty()
            && self.cache.usage().loading_bytes == 0
        {
            self.cache.trim();
            self.owner = None;
            self.schema = None;
        }
        report.elapsed = started.elapsed();
        Ok(report)
    }
}
