//! One resident cell owns terrain, navigation, static ECS roots and leases.
use super::*;
use crate::{
    ecs::{Entity, Registry},
    game::{
        navigation::NavGrid,
        partition::{Cell, PersistentId, StreamingSource, WorldPartition, WorldPosition},
        physics::{Body, BodyMode, Colliders},
        terrain::Terrain,
        transform::{GlobalTransform, LocalTransform},
    },
    runtime::{SceneScope, SceneToken, scene3d::Transform3D},
    streaming::{StreamBudget, StreamReport, WorldStream},
};
use std::sync::Arc;

#[derive(Default)]
pub struct CellObject {
    /// Position in cell-local meters. Use a model offset for visual scaling.
    pub local: Transform3D,
    pub model: Option<(Model, RenderStyle)>,
    pub body: Option<Body>,
    pub colliders: Option<Colliders>,
}
#[derive(Default)]
pub struct CellContent {
    pub terrain: Option<Terrain>,
    pub navigation: Option<NavGrid>,
    pub objects: Vec<CellObject>,
    /// Retain owner-thread handles until the final root sleeps.
    pub resources: SceneScope,
}
impl CellContent {
    fn validate(&self) -> Result<(), String> {
        for obj in &self.objects {
            if !obj.local.is_invertible() || obj.colliders.is_some() && obj.body.is_none() {
                return Err("invalid cell geometry or orphan collider".into());
            }
            if let Some(body) = obj.body {
                let Some((_, s)) = crate::game::transform::decompose(obj.local) else {
                    return Err("invalid collider pose".into());
                };
                if body.mode != BodyMode::Fixed
                    || [s.x, s.y, s.z].iter().any(|v| (v - 1.).abs() > 1e-6)
                {
                    return Err("static cell geometry requires a fixed unit-scale body".into());
                }
            }
        }
        Ok(())
    }
}

/// Supply data only. The stream schedules load on Tokio and invokes mount
/// and wake on the game thread. Failed payloads cannot wake a player.
pub trait RegionSource: Send + Sync + 'static {
    type Payload: Send + 'static;
    /// Include decoded and mounted CPU data in the reservation.
    fn bytes(&self, cell: Cell) -> usize;
    fn load(&self, cell: Cell, token: SceneToken) -> Result<Self::Payload, String>;
    fn mount(
        &self,
        cell: Cell,
        data: &Self::Payload,
        token: SceneToken,
    ) -> Result<CellContent, String>;
    /// Stable identity of an immutable, cell-owned placement. It has a
    /// separate ECS component from a simulated partition root.
    fn object_key(&self, _: Cell, _: usize) -> Option<PersistentId> {
        None
    }
    /// Reconstruct transient visual and physics components after restore.
    fn wake(&self, _: &mut World, _: Entity, _: PersistentId, _: &CellContent) {}
    fn can_enter(&self, _: PersistentId, position: WorldPosition, cell: &CellContent) -> bool {
        cell.navigation
            .as_ref()
            .is_none_or(|grid| grid.is_open([position.local[0], position.local[2]], |_| true))
    }
}
pub struct Regions<L: RegionSource> {
    pub partition: WorldPartition,
    pub registry: Registry,
    pub sources: Vec<StreamingSource>,
    pub budget: StreamBudget,
    source: Arc<L>,
    cache: WorldStream<L::Payload, CellContent>,
    static_roots: BTreeMap<Cell, Vec<Entity>>,
    origin: Cell,
    root_revision: Option<crate::ecs::Revision>,
    limit: usize,
    last: Option<StreamReport>,
}
impl<L: RegionSource> Regions<L> {
    pub fn new(
        partition: WorldPartition,
        registry: Registry,
        source: L,
        bytes: usize,
        workers: usize,
    ) -> Self {
        let origin = partition.origin();
        Self {
            partition,
            registry,
            sources: vec![],
            budget: Default::default(),
            source: Arc::new(source),
            cache: WorldStream::new(bytes, workers),
            static_roots: BTreeMap::new(),
            origin,
            root_revision: None,
            limit: bytes,
            last: None,
        }
    }
    pub fn set_load_group_size(&mut self, n: usize) {
        self.cache.set_group_size(n);
    }
    pub(super) fn content_source(&self) -> &L {
        &self.source
    }
    pub(super) fn resident_roots(&self) -> &BTreeMap<Cell, Vec<Entity>> {
        &self.static_roots
    }
    /// Warm the next route cells without making them visible or simulated.
    /// Load ahead of a moving observer using only the stream's spare
    /// capacity. The authoritative sources still control activation.
    pub fn prefetch_ahead(
        &mut self,
        source: StreamingSource,
        direction: [i32; 2],
        steps: u8,
        limit: usize,
    ) -> Result<(), GameError> {
        let cells = source.lookahead(direction, steps, limit).map_err(error)?;
        self.set_prefetch(&cells)
    }
    pub fn set_prefetch(&mut self, cells: &[Cell]) -> Result<(), GameError> {
        self.cache.set_prefetch(cells).map_err(error)
    }
    pub fn cell(&self, key: Cell) -> Option<&CellContent> {
        self.cache.get(key)
    }
    pub fn token(&self, key: Cell) -> Option<SceneToken> {
        self.cache.token(key)
    }
    pub fn report(&self) -> Option<&StreamReport> {
        self.last.as_ref()
    }
    pub fn static_entities(&self, key: Cell) -> &[Entity] {
        self.static_roots.get(&key).map_or(&[], Vec::as_slice)
    }
    pub fn rebase(&mut self, world: &mut World, origin: Cell) -> Result<(), GameError> {
        self.partition
            .collect_ready(world, |id, p| {
                self.cache
                    .get(p.cell)
                    .is_some_and(|h| self.source.can_enter(id, p, h))
            })
            .map_err(error)?;
        self.partition.rebase(world, origin).map_err(error)?;
        self.sync_static(world);
        Ok(())
    }
    fn sync_static(&mut self, world: &mut World) {
        self.static_roots.retain(|&key, entities| {
            if self.cache.get(key).is_some() {
                return true;
            }
            for &id in entities.iter() {
                world.despawn(id);
            }
            false
        });
        let origin = self.partition.origin();
        let check_membership = self
            .root_revision
            .is_some_and(|rev| world.membership_changed::<LocalTransform>(rev));
        for (cell, content) in self.cache.cells() {
            let previous = self.static_roots.get(&cell);
            if self.origin == origin
                && previous.is_some_and(|entities| {
                    !check_membership || entities.iter().all(|id| world.contains(*id))
                })
            {
                continue;
            }
            let delta = WorldPosition {
                cell,
                local: [0.; 3],
            }
            .relative_to(origin);
            let offset = LocalTransform::at(delta[0], delta[1], delta[2]).0;
            let mut entities = Vec::with_capacity(content.objects.len());
            for (i, object) in content.objects.iter().enumerate() {
                let pose = LocalTransform(object.local.then(offset));
                if let Some(&id) = previous.and_then(|v| v.get(i))
                    && world.contains(id)
                {
                    let _ = world.insert(id, pose);
                    world.remove::<GlobalTransform>(id);
                    entities.push(id);
                    continue;
                }
                let id = world.spawn((pose,));
                if let Some(key) = self.source.object_key(cell, i) {
                    let _ = world.insert(id, super::Authored { key, cell });
                }
                if let Some((model, style)) = object.model {
                    let _ = world.insert(id, model);
                    let _ = world.insert(id, style);
                }
                if let Some(body) = object.body {
                    let _ = world.insert(id, body);
                }
                if let Some(shapes) = &object.colliders {
                    let _ = world.insert(id, shapes.clone());
                }
                entities.push(id);
            }
            self.static_roots.insert(cell, entities);
        }
        self.origin = origin;
        self.root_revision = Some(world.revision());
    }
}
fn error(e: std::io::Error) -> GameError {
    GameError::Host(e.to_string())
}
impl<L: RegionSource> WorldStage for Regions<L> {
    fn prepare(
        &mut self,
        world: &mut World,
        time: FixedTime,
        available: u64,
    ) -> Result<(), GameError> {
        if self.partition.tick().checked_add(1) != Some(time.tick) {
            return Err(GameError::Host(
                "stream and simulation ticks diverged".into(),
            ));
        }
        self.cache
            .set_admission_limit(available.min(self.limit as u64) as usize);
        let source = self.source.clone();
        let report = self
            .cache
            .advance_checked(
                (&mut self.partition, world, &self.registry),
                (time.tick, &self.sources),
                self.budget,
                |c| self.source.bytes(c),
                move |c, t| source.load(c, t),
                |cell, data, token| {
                    let content = self.source.mount(cell, data, token)?;
                    content.validate()?;
                    Ok(content)
                },
                |id, p, h| self.source.can_enter(id, p, h),
            )
            .map_err(error)?;
        self.sync_static(world);
        for &entity in &report.simulation.woke {
            if let Some(&id) = world.get::<PersistentId>(entity)
                && let Some(&p) = world.get::<WorldPosition>(entity)
                && let Some(content) = self.cache.get(p.cell)
            {
                self.source.wake(world, entity, id, content);
            }
        }
        self.last = Some(report);
        Ok(())
    }
    fn usage(&self) -> AssetUsage {
        self.cache.usage()
    }
    fn trim(&mut self) {
        self.cache.trim();
    }
    fn streaming(&self) -> StreamMetrics {
        let mut report = StreamMetrics {
            catalog: self.partition.catalog_len(),
            active: self.partition.active_len(),
            cells: self.static_roots.len(),
            ..Default::default()
        };
        if let Some(last) = &self.last {
            report.waiting = last.waiting_cells;
            report.loaded = last.mounted.len();
            report.released = last.released.len();
            report.woke = last.simulation.woke.len();
            report.slept = last.simulation.slept.len();
            report.blocked = last.blocked.len();
            report.failed = last.failures.len();
        }
        report
    }
    fn complete(&mut self, w: &mut World) -> Result<usize, GameError> {
        let (_, blocked) = self
            .partition
            .collect_ready(w, |id, p| {
                self.cache
                    .get(p.cell)
                    .is_some_and(|c| self.source.can_enter(id, p, c))
            })
            .map_err(error)?;
        let n = blocked.len();
        if let Some(last) = &mut self.last {
            last.blocked.extend(blocked);
        }
        Ok(n)
    }
    fn drain(&mut self, world: &mut World) -> Result<(), GameError> {
        self.complete(world)?;
        self.partition
            .suspend(world, &self.registry)
            .map_err(error)?;
        for id in self.static_roots.values().flatten() {
            world.despawn(*id);
        }
        self.static_roots.clear();
        self.cache.clear();
        self.last = None;
        Ok(())
    }
}
