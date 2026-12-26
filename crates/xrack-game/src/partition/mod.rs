//! Streaming policy, local coordinates and fixed-step scheduling. A
//! partition owns independent ECS roots. Visibility and residency are separate.
use crate::transform::LocalTransform;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{Component, ComponentData, Entity, Registry, World};
use xrack_runtime::scene3d::Transform3D;
mod archive;
#[cfg(not(target_arch = "wasm32"))]
pub use archive::queue::{JournalQueue, PendingSave, SaveResult};
mod interest;
#[cfg(not(target_arch = "wasm32"))]
pub mod scenery;
pub use interest::{InterestBudget, InterestSet};
#[cfg(test)]
mod tests;

pub const CELL_METERS: f64 = 128.;
pub type Cell = [i64; 2];
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct PersistentId(pub u64);
impl PersistentId {
    /// Use the immutable source namespace, never the current cell.
    pub fn authored(namespace: u32, object: u32) -> Self {
        Self((u64::from(namespace) << 32) | u64::from(object))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct WorldPosition {
    pub cell: Cell,
    /// Meters in X,Y,Z order. Only X and Z are partitioned.
    pub local: [f64; 3],
}
impl WorldPosition {
    /// Subtract integer origins *before* converting to floats.
    pub fn relative_to(self, origin: Cell) -> [f64; 3] {
        let d = |i: usize| (i128::from(self.cell[i]) - i128::from(origin[i])) as f64 * CELL_METERS;
        [self.local[0] + d(0), self.local[1], self.local[2] + d(1)]
    }
    pub fn new(mut cell: Cell, mut local: [f64; 3]) -> io::Result<Self> {
        if !local.iter().all(|v| v.is_finite()) {
            return Err(invalid("nonfinite position"));
        }
        for (i, j) in [(0, 0), (1, 2)] {
            let delta = (local[j] / CELL_METERS).floor();
            if delta.abs() >= (1u64 << 52) as f64 {
                return Err(invalid("use a nearer origin"));
            }
            cell[i] = cell[i]
                .checked_add(delta as i64)
                .ok_or_else(|| invalid("cell overflow"))?;
            local[j] -= delta * CELL_METERS;
            if local[j] >= CELL_METERS {
                local[j] = 0.;
                cell[i] = cell[i]
                    .checked_add(1)
                    .ok_or_else(|| invalid("cell overflow"))?;
            }
        }
        Ok(Self { cell, local })
    }
    pub fn translated(self, meters: [f64; 3]) -> io::Result<Self> {
        Self::new(
            self.cell,
            std::array::from_fn(|i| self.local[i] + meters[i]),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SimulationTier {
    Full,
    Reduced,
    Background,
}
#[derive(Clone, Copy, Debug)]
pub struct StreamingSource {
    pub center: Cell,
    pub full: u8,
    pub reduced: u8,
    pub background: u8,
    pub retain: u8,
}
impl StreamingSource {
    /// Predict the cells beyond the current leading edge. Distances are
    /// cell counts, not elapsed seconds. Speculative cells never wake roots.
    pub fn lookahead(&self, direction: [i32; 2], steps: u8, limit: usize) -> io::Result<Vec<Cell>> {
        if steps > 32
            || limit > 128
            || self.full > self.reduced
            || self.reduced > self.background
            || self.background > self.retain
            || self.retain > 32
        {
            return Err(invalid("invalid streaming prediction"));
        }
        let mut result = Vec::new();
        if direction == [0, 0] || limit == 0 {
            return Ok(result);
        }
        let magnitude = direction[0].unsigned_abs().max(direction[1].unsigned_abs()) as f64;
        let radius = i64::from(self.background);
        let mut prior = self.center;
        for step in 1..=steps {
            let center = std::array::from_fn(|i| {
                self.center[i].saturating_add(
                    (f64::from(direction[i]) * f64::from(step) / magnitude).round() as i64,
                )
            });
            let mut edge = Vec::new();
            for x in center[0].saturating_sub(radius)..=center[0].saturating_add(radius) {
                for z in center[1].saturating_sub(radius)..=center[1].saturating_add(radius) {
                    let cell = [x, z];
                    if distance(cell, prior) > self.background.into() {
                        edge.push((x.abs_diff(center[0]) + z.abs_diff(center[1]), cell));
                    }
                }
            }
            edge.sort_unstable();
            result.extend(edge.into_iter().take(limit - result.len()).map(|(_, c)| c));
            if result.len() == limit {
                break;
            }
            prior = center;
        }
        Ok(result)
    }
    pub fn near(center: Cell) -> Self {
        Self {
            center,
            full: 1,
            reduced: 2,
            background: 3,
            retain: 4,
        }
    }
}
fn distance(a: Cell, b: Cell) -> u64 {
    a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1]))
}
/// Combine independent observers. The ordered list can drive
/// TerrainStream::update_async, including cells awaiting their colliders.
#[derive(Default)]
pub struct CellPlan {
    wanted: BTreeMap<Cell, (SimulationTier, u64)>,
    ordered: Vec<Cell>,
}
impl CellPlan {
    pub fn build(
        sources: &[StreamingSource],
        resident: impl IntoIterator<Item = Cell>,
    ) -> io::Result<Self> {
        if sources.len() > 128 {
            return Err(invalid("too many streaming sources"));
        }
        let mut result = Self::default();
        for &s in sources {
            if s.full > s.reduced
                || s.reduced > s.background
                || s.background > s.retain
                || s.retain > 32
            {
                return Err(invalid("invalid streaming radii"));
            }
            let r = i64::from(s.background);
            for x in s.center[0].saturating_sub(r)..=s.center[0].saturating_add(r) {
                for z in s.center[1].saturating_sub(r)..=s.center[1].saturating_add(r) {
                    let cell = [x, z];
                    let d = distance(cell, s.center);
                    let tier = if d <= u64::from(s.full) {
                        SimulationTier::Full
                    } else if d <= u64::from(s.reduced) {
                        SimulationTier::Reduced
                    } else {
                        SimulationTier::Background
                    };
                    result
                        .wanted
                        .entry(cell)
                        .and_modify(|p| *p = (*p).min((tier, d)))
                        .or_insert((tier, d));
                }
            }
        }
        for cell in resident {
            if sources
                .iter()
                .any(|s| distance(cell, s.center) <= u64::from(s.retain))
            {
                result
                    .wanted
                    .entry(cell)
                    .or_insert((SimulationTier::Background, u64::MAX));
            }
        }
        result.ordered.extend(result.wanted.keys().copied());
        result.ordered.sort_by_key(|c| (result.wanted[c], *c));
        Ok(result)
    }
    pub fn cells(&self) -> &[Cell] {
        &self.ordered
    }
    pub fn tier(&self, cell: Cell) -> Option<SimulationTier> {
        self.wanted.get(&cell).map(|p| p.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SimulationBudget {
    pub wake: usize,
    pub sleep: usize,
    pub updates: usize,
    pub periods: [u32; 3],
}
impl Default for SimulationBudget {
    fn default() -> Self {
        Self {
            wake: 128,
            sleep: 128,
            updates: 2048,
            periods: [1, 4, 30],
        }
    }
}

/// Read on the current tick only. Elapsed ticks include deferred or sleeping time.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimStep {
    pub tier: SimulationTier,
    pub tick: u64,
    pub elapsed: u64,
}
#[derive(Clone, Debug, Default)]
pub struct FrameReport {
    pub woke: Vec<Entity>,
    pub slept: Vec<PersistentId>,
    pub deferred: usize,
    pub waiting: usize,
    pub active: [usize; 3],
    pub updated: usize,
    /// Actors selected this tick, ordered by deadline, tier and stable ID.
    pub steps: Vec<(PersistentId, Entity, SimStep)>,
    pub due_by_tier: [usize; 3],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Active(Entity),
    Asleep,
    Deleted,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    position: WorldPosition,
    basis: [u64; 9],
    velocity: Option<[u64; 6]>,
    data: ComponentData,
    last: u64,
}
impl Record {
    fn transform(&self, origin: Cell) -> LocalTransform {
        let [x, y, z] = self.position.relative_to(origin);
        let mut m = [0.; 12];
        m[..9].copy_from_slice(&self.basis.map(f64::from_bits));
        m[9..].copy_from_slice(&[x, y, z]);
        LocalTransform(Transform3D::from_coefficients(m))
    }
}
/// The catalog stays resident. Only active actors own ECS handles.
/// Store mutable persistent gameplay fields in registered components.
pub struct WorldPartition {
    source: String,
    collected: Option<xrack_ecs::Revision>,
    resources: ComponentData,
    rows: BTreeMap<PersistentId, Record>,
    cells: BTreeMap<Cell, BTreeSet<PersistentId>>,
    live: BTreeMap<PersistentId, Entity>,
    deleted: BTreeSet<PersistentId>,
    dirty: BTreeSet<PersistentId>,
    pinned: BTreeSet<PersistentId>,
    origin: Cell,
    tick: u64,
}
impl WorldPartition {
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            collected: None,
            resources: Default::default(),
            rows: Default::default(),
            cells: Default::default(),
            live: Default::default(),
            deleted: Default::default(),
            dirty: Default::default(),
            pinned: Default::default(),
            origin: [0; 2],
            tick: 0,
        }
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn origin(&self) -> Cell {
        self.origin
    }
    /// Number of catalogued roots, including sleeping cells.
    pub fn catalog_len(&self) -> usize {
        self.rows.len()
    }
    pub fn active_len(&self) -> usize {
        self.live.len()
    }
    /// Visit occupied cells without scanning the sleeping actor catalog.
    /// Multiple independent roots can share a cell.
    pub fn active_cells(&self) -> impl Iterator<Item = Cell> + '_ {
        self.live.keys().map(|id| self.rows[id].position.cell)
    }
    pub fn actors(&self) -> impl Iterator<Item = (PersistentId, WorldPosition)> + '_ {
        self.rows.iter().map(|(&k, r)| (k, r.position))
    }
    pub fn position(&self, id: PersistentId) -> Option<WorldPosition> {
        self.rows.get(&id).map(|r| r.position)
    }
    pub fn resolve(&self, id: PersistentId) -> Resolution {
        if let Some(&e) = self.live.get(&id) {
            Resolution::Active(e)
        } else if self.rows.contains_key(&id) {
            Resolution::Asleep
        } else if self.deleted.contains(&id) {
            Resolution::Deleted
        } else {
            Resolution::Unknown
        }
    }
    pub fn pin(&mut self, id: PersistentId, keep: bool) -> bool {
        if !self.rows.contains_key(&id) {
            return false;
        }
        if keep {
            self.pinned.insert(id);
        } else {
            self.pinned.remove(&id);
        }
        true
    }
    fn unlink(&mut self, cell: Cell, id: PersistentId) {
        if let Some(set) = self.cells.get_mut(&cell) {
            set.remove(&id);
            if set.is_empty() {
                self.cells.remove(&cell);
            }
        }
    }
    fn put(&mut self, id: PersistentId, row: Record) {
        let cell = row.position.cell;
        if let Some(old) = self.rows.insert(id, row)
            && old.position.cell != cell
        {
            self.unlink(old.position.cell, id);
        }
        self.cells.entry(cell).or_default().insert(id);
    }
    pub fn insert(
        &mut self,
        id: PersistentId,
        position: WorldPosition,
        data: ComponentData,
    ) -> io::Result<()> {
        if self.resolve(id) != Resolution::Unknown || id.0 == 0 {
            return Err(invalid("duplicate, retired or zero ID"));
        }
        let position = WorldPosition::new(position.cell, position.local)?;
        let basis = std::array::from_fn(|i| Transform3D::IDENTITY.coefficients()[i].to_bits());
        self.put(
            id,
            Record {
                position,
                basis,
                velocity: None,
                data,
                last: self.tick,
            },
        );
        self.dirty.insert(id);
        Ok(())
    }
    /// Commit the immutable authored baseline before runtime spawns.
    pub fn seal(&mut self) -> io::Result<()> {
        if self.tick != 0 || !self.deleted.is_empty() || self.source.is_empty() {
            return Err(invalid("invalid baseline"));
        }
        self.dirty.clear();
        Ok(())
    }
    pub fn delete(&mut self, w: &mut World, id: PersistentId) -> io::Result<()> {
        let cell = self
            .position(id)
            .ok_or_else(|| invalid("unknown actor"))?
            .cell;
        if let Some(&e) = self.live.get(&id) {
            Self::check(w, e, id)?;
            self.live.remove(&id);
            w.despawn(e);
        }
        self.rows.remove(&id);
        self.unlink(cell, id);
        self.pinned.remove(&id);
        self.dirty.insert(id);
        self.deleted.insert(id);
        Ok(())
    }
    fn check(w: &World, e: Entity, id: PersistentId) -> io::Result<()> {
        if w.get::<PersistentId>(e) != Some(&id)
            || w.parent(e).is_some()
            || !w.children(e).is_empty()
        {
            return Err(invalid("partition requires an independent live root"));
        }
        Ok(())
    }
    pub fn plan(&self, sources: &[StreamingSource]) -> io::Result<CellPlan> {
        let mut sources = sources.to_vec();
        let pins: BTreeSet<_> = self
            .pinned
            .iter()
            .map(|id| self.rows[id].position.cell)
            .collect();
        for center in pins {
            sources.push(StreamingSource {
                center,
                full: 0,
                reduced: 0,
                background: 0,
                retain: 0,
            });
        }
        CellPlan::build(
            &sources,
            self.live.keys().map(|id| self.rows[id].position.cell),
        )
    }

    /// Read back authoritative root transforms before changing the local frame.
    pub fn collect(&mut self, w: &mut World) -> io::Result<usize> {
        self.collect_ready(w, |_, _| true).map(|(moved, _)| moved)
    }

    /// Commit movements only after destination physics/navigation is ready.
    /// A blocked actor remains at its last published pose and its input may
    /// retry next tick. For swept motion the host can check the whole route
    /// from the published position to the candidate in the predicate.
    pub fn collect_ready(
        &mut self,
        w: &mut World,
        mut can_enter: impl FnMut(PersistentId, WorldPosition) -> bool,
    ) -> io::Result<(usize, Vec<PersistentId>)> {
        let mut changes = Vec::new();
        let mut blocked = Vec::new();
        // Keep validation on structural changes. Otherwise inspect only
        // roots written since the previous successful publication.
        let moved = self
            .collected
            .filter(|&rev| {
                !w.has_parent_links()
                    && !w.component_changed::<PersistentId>(rev)
                    && !w.membership_changed::<LocalTransform>(rev)
            })
            .map(|rev| {
                let mut list = Vec::new();
                for (e, _) in w.changed::<LocalTransform>(rev) {
                    if let Some(&id) = w.get::<PersistentId>(e)
                        && self.live.get(&id) == Some(&e)
                    {
                        list.push((id, e));
                    }
                }
                list.sort_unstable();
                list
            });
        let candidates = moved.iter().flatten().copied().chain(
            self.live
                .iter()
                .take(if moved.is_none() { usize::MAX } else { 0 })
                .map(|(&id, &e)| (id, e)),
        );
        for (id, e) in candidates {
            Self::check(w, e, id)?;
            let row = &self.rows[&id];
            let t = w
                .get::<LocalTransform>(e)
                .ok_or_else(|| invalid("missing root transform"))?
                .0;
            if t == row.transform(self.origin).0 {
                continue;
            }
            let p = t.origin();
            let position = WorldPosition::new(self.origin, [p.x, p.y, p.z])?;
            let coeff = t.coefficients();
            if !coeff.iter().all(|v| v.is_finite()) {
                return Err(invalid("invalid basis"));
            }
            if position.cell != row.position.cell && !can_enter(id, position) {
                blocked.push(id);
                continue;
            }
            changes.push((
                id,
                e,
                row.position.cell,
                position,
                std::array::from_fn(|i| coeff[i].to_bits()),
            ));
        }
        for &(id, e, from, p, basis) in &changes {
            if from != p.cell {
                self.unlink(from, id);
                self.cells.entry(p.cell).or_default().insert(id);
            }
            if let Some(row) = self.rows.get_mut(&id) {
                row.position = p;
                row.basis = basis;
            }
            let _ = w.insert(e, p);
            self.dirty.insert(id);
        }
        for &id in &blocked {
            let e = self.live[&id];
            let _ = w.insert(e, self.rows[&id].transform(self.origin));
            if let Some(v) = w.get_mut::<crate::physics::Velocity>(e) {
                *v = Default::default();
            }
        }
        self.collected = Some(w.revision());
        Ok((changes.len(), blocked))
    }
    pub fn rebase(&mut self, w: &mut World, origin: Cell) -> io::Result<()> {
        self.collect(w)?;
        self.origin = origin;
        for (&id, &e) in &self.live {
            let _ = w.insert(e, self.rows[&id].transform(origin));
            w.remove::<crate::transform::GlobalTransform>(e);
        }
        Ok(())
    }
    fn capture(&self, w: &World, reg: &Registry, id: PersistentId) -> io::Result<Record> {
        let mut row = self.rows[&id].clone();
        row.velocity = w.get::<crate::physics::Velocity>(self.live[&id]).map(|v| {
            [
                v.linear.x,
                v.linear.y,
                v.linear.z,
                v.angular.x,
                v.angular.y,
                v.angular.z,
            ]
            .map(f64::to_bits)
        });
        if row
            .velocity
            .is_some_and(|v| v.iter().any(|&n| !f64::from_bits(n).is_finite()))
        {
            return Err(invalid("nonfinite actor velocity"));
        }
        row.data = reg
            .capture_checked(w, self.live[&id])
            .map_err(io::Error::other)?;
        Ok(row)
    }

    /// Capture every active root before retiring any of them. Persistent
    /// IDs, authored records, pin requests and simulation time survive.
    pub fn suspend(&mut self, w: &mut World, reg: &Registry) -> io::Result<usize> {
        let mut rows = Vec::with_capacity(self.live.len());
        for (&id, &entity) in &self.live {
            Self::check(w, entity, id)?;
            rows.push((id, entity, self.capture(w, reg, id)?));
        }
        let count = rows.len();
        for (id, entity, row) in rows {
            self.rows.insert(id, row);
            self.dirty.insert(id);
            self.live.remove(&id);
            w.despawn(entity);
        }
        Ok(count)
    }
    /// Call once before each fixed step, after collect and plan. Only return
    /// true from ready when the cell's authoritative dependencies are usable.
    pub fn advance(
        &mut self,
        w: &mut World,
        reg: &Registry,
        tick: u64,
        plan: &CellPlan,
        budget: SimulationBudget,
        ready: impl Fn(Cell) -> bool,
    ) -> io::Result<FrameReport> {
        if tick <= self.tick || budget.periods.contains(&0) {
            return Err(invalid("invalid tick or update rate"));
        }
        let mut result = FrameReport::default();
        let mut retiring = Vec::new();
        for (&id, &e) in &self.live {
            Self::check(w, e, id)?;
            if plan.tier(self.rows[&id].position.cell).is_none() && !self.pinned.contains(&id) {
                if retiring.len() < budget.sleep {
                    retiring.push((id, e, self.capture(w, reg, id)?));
                } else {
                    result.deferred += 1
                }
            }
        }
        let mut waking = Vec::new();
        for &cell in plan.cells() {
            let Some(ids) = self.cells.get(&cell) else {
                continue;
            };
            let available = ready(cell);
            for &id in ids {
                if self.live.contains_key(&id) {
                    continue;
                }
                if !available {
                    result.waiting += 1;
                    continue;
                }
                if waking.len() >= budget.wake {
                    result.deferred += 1;
                    continue;
                }
                let row = &self.rows[&id];
                let e = w.spawn((id, row.position, row.transform(self.origin)));
                if let Some(v) = row.velocity {
                    use xrack_runtime::Vector3D;
                    let [x, y, z, a, b, c] = v.map(f64::from_bits);
                    let _ = w.insert(
                        e,
                        crate::physics::Velocity {
                            linear: Vector3D::new(x, y, z),
                            angular: Vector3D::new(a, b, c),
                        },
                    );
                }
                waking.push((id, e));
            }
        }
        if let Err(err) = reg.apply_batch(w, waking.iter().map(|(id, e)| (*e, &self.rows[id].data)))
        {
            for (_, e) in waking {
                w.despawn(e);
            }
            return Err(io::Error::other(err));
        }
        for (id, e, row) in retiring {
            self.rows.insert(id, row);
            self.dirty.insert(id);
            self.live.remove(&id);
            w.despawn(e);
            result.slept.push(id);
        }
        for (id, e) in waking {
            self.live.insert(id, e);
            result.woke.push(e);
        }
        self.tick = tick;
        let mut due = Vec::new();
        for (&id, &e) in &self.live {
            let row = &self.rows[&id];
            let Some(tier) = plan.tier(row.position.cell) else {
                continue;
            };
            let elapsed = tick - row.last;
            result.active[tier as usize] += 1;
            let period = u64::from(budget.periods[tier as usize]);
            if elapsed >= period {
                // Oldest deadline first. IDs make equal deadlines deterministic.
                result.due_by_tier[tier as usize] += 1;
                due.push((row.last + period, tier, id, e, elapsed));
            }
        }
        result.deferred += due.len().saturating_sub(budget.updates);
        if due.len() > budget.updates {
            due.select_nth_unstable(budget.updates);
            due.truncate(budget.updates);
        }
        due.sort_unstable();
        result.steps.reserve(due.len());
        for (_, tier, id, e, elapsed) in due {
            if let Some(row) = self.rows.get_mut(&id) {
                row.last = tick;
            }
            let step = SimStep {
                tier,
                tick,
                elapsed,
            };
            let _ = w.insert(e, step);
            result.steps.push((id, e, step));
            result.updated += 1;
        }
        Ok(result)
    }
}
