//! Owner-thread projection from ECS generations to independent GPU batches.
use super::*;
use crate::{
    ecs::{Entity, Revision},
    game::{
        AnimationState, Instance3D,
        transform::{GlobalTransform, decompose},
    },
    renderer::gpu_world::{
        Actor, BatchLimits, Frame, GpuWorld, Instance, Statistics, WorldHit, WorldPick,
        WorldReservation,
    },
    runtime::{
        ViewRay3D,
        scene3d::{Hit3D, SceneModel, ray_hit_model},
    },
};
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    task::Poll,
};

/// The prefab field is a render asset key. With GlobalTransform, transform
/// is the mesh offset in object space. Without one it is the world pose.
pub type Model = Instance3D<u32>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub first: u32,
    pub samples: u32,
    pub fps: f32,
    pub phase: f32,
}
impl Default for Clip {
    fn default() -> Self {
        Self {
            first: 0,
            samples: 1,
            fps: 0.,
            phase: 0.,
        }
    }
}
/// Optional instance data. Visibility controls the render projection only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderStyle {
    pub visible: bool,
    pub pickable: bool,
    pub layers: u64,
    pub radius: f32,
    pub tint: [f32; 3],
    pub binding: Instance,
    pub clip: Clip,
}
impl Default for RenderStyle {
    fn default() -> Self {
        Self {
            visible: true,
            pickable: true,
            layers: u64::MAX,
            radius: 1.,
            tint: [1.; 3],
            binding: Instance::default(),
            clip: Clip::default(),
        }
    }
}
impl crate::ecs::Component for RenderStyle {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderSlot {
    pub asset: u32,
    pub batch: usize,
    pub row: usize,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Extraction {
    /// Pose rows sampled from a validated translation interval on this frame.
    pub translated: usize,
    pub visible: usize,
    pub inserted: usize,
    pub removed: usize,
    pub updated: usize,
    pub inspected: usize,
    pub batches: usize,
    pub allocated: usize,
    pub released: usize,
    pub reconciled: bool,
}
#[derive(Clone, Copy, PartialEq)]
struct Row {
    id: Entity,
    actor: Actor,
    binding: Instance,
    pickable: bool,
    layers: u64,
}
struct Publication {
    key: u32,
    index: usize,
    span: Range<usize>,
    frame: Frame,
    bindings: Vec<Instance>,
}
struct BatchState {
    gpu: GpuWorld,
    rows: Vec<Row>,
}
#[derive(Clone, Default, PartialEq)]
struct ProjectionRules {
    minimum_radius: f32,
    clips: BTreeMap<&'static str, Clip>,
}
struct Asset {
    rules: ProjectionRules,
    factory: Box<dyn Fn(usize) -> Result<GpuWorld, String>>,
    batches: Vec<BatchState>,
    lighting: Frame,
    light_group: Option<String>,
}

/// Sendable copy of the settings that affect ECS to instance conversion.
#[derive(Clone, PartialEq)]
pub struct RenderSchema {
    mask: Option<u64>,
    rules: BTreeMap<u32, ProjectionRules>,
}
/// A complete, validated-at-publication projection. No renderer handles.
pub struct PreparedProjection {
    schema: RenderSchema,
    revision: Revision,
    time: FixedTime,
    alpha: f64,
    rows: BTreeMap<u32, StagedRows>,
    locations: HashMap<Entity, RenderSlot>,
    moving: BTreeSet<Entity>,
    stats: Extraction,
}
struct StagedRows {
    rows: Vec<Row>,
    actors: Vec<Actor>,
    bindings: Vec<Instance>,
}
impl RenderSchema {
    /// May run on a loading worker while the current world keeps rendering.
    pub fn prepare(
        self,
        w: &World,
        time: FixedTime,
        alpha: f64,
    ) -> Result<PreparedProjection, String> {
        if !(0.0..=1.0).contains(&alpha) {
            return Err("invalid render interpolation".into());
        }
        let mut rows: BTreeMap<u32, Vec<Row>> = BTreeMap::new();
        let mut moving = BTreeSet::new();
        let mut stats = Extraction {
            reconciled: true,
            ..Default::default()
        };
        for (id, _) in w.query::<Model>() {
            stats.inspected += 1;
            if let Some((key, row, interpolate)) =
                project(self.mask, |k| self.rules.get(&k), w, id, time, alpha)?
            {
                rows.entry(key).or_default().push(row);
                if interpolate.is_some() {
                    moving.insert(id);
                }
            }
        }

        // A single resident batch per asset is common. Prepare its upload
        // and slot index here. Publication adjusts only overflow batches
        // once actual device capacities are known.
        let mut locations = HashMap::with_capacity(stats.inspected);
        let rows = rows
            .into_iter()
            .map(|(asset, mut rows)| {
                rows.sort_unstable_by_key(|r| r.id);
                let (actors, bindings) = rows
                    .iter()
                    .enumerate()
                    .map(|(row, r)| {
                        locations.insert(
                            r.id,
                            RenderSlot {
                                asset,
                                batch: 0,
                                row,
                            },
                        );
                        (r.actor, r.binding)
                    })
                    .unzip();
                (
                    asset,
                    StagedRows {
                        rows,
                        actors,
                        bindings,
                    },
                )
            })
            .collect();
        Ok(PreparedProjection {
            schema: self,
            revision: w.revision(),
            time,
            alpha,
            rows,
            locations,
            moving,
            stats,
        })
    }
}
fn sample_seconds(time: FixedTime, alpha: f64) -> f32 {
    ((time.tick.saturating_sub(1) as f64 + if time.tick == 0 { 0. } else { alpha })
        * time.delta.as_secs_f64()) as f32
}
mod pages;
pub use pages::{PreparedPage, StaticPage, StaticPlacement};
fn actor_from_pose(
    pose: crate::runtime::scene3d::Transform3D,
    style: RenderStyle,
    clip: Clip,
    asset: &ProjectionRules,
    source: impl std::fmt::Debug,
) -> Result<Actor, String> {
    let (rotation, scale) =
        decompose(pose).ok_or_else(|| format!("singular or sheared GPU instance {source:?}"))?;
    if scale.x <= 0.
        || (scale.x - scale.y).abs() > scale.x * 1e-6
        || (scale.z - scale.y).abs() > scale.y * 1e-6
    {
        return Err(format!(
            "GPU instance {source:?} requires positive uniform scale"
        ));
    }
    let p = pose.origin();
    Ok(Actor {
        position: [p.x as f32, p.y as f32, p.z as f32],
        orientation: rotation.components().map(|v| v as f32),
        scale: scale.x as f32,
        radius: if style.radius.is_finite() && style.radius > 0. {
            style.radius.max(asset.minimum_radius)
        } else {
            style.radius
        },
        tint: style.tint,
        first: clip.first,
        samples: clip.samples,
        fps: clip.fps,
        phase: clip.phase,
    })
}
#[derive(Clone, Copy)]
enum Movement {
    Translation {
        interval: [[f64; 3]; 2],
        axes: [crate::runtime::scene3d::Vector3D; 3],
    },
    Transform,
}
impl Movement {
    fn axes(g: &GlobalTransform) -> [crate::runtime::scene3d::Vector3D; 3] {
        [
            g.current.basis_x(),
            g.current.basis_y(),
            g.current.basis_z(),
        ]
    }
    // A fixed step can replace or teleport an entire pose. Reuse the
    // orientation only for an exact match of all three world basis vectors.
    fn refresh(self, world: &World, id: Entity, tick: u64) -> Option<Self> {
        let Self::Translation { axes, .. } = self else {
            return None;
        };
        let g = world.get::<GlobalTransform>(id)?;
        if !g.interpolates(tick) || Self::axes(g) != axes {
            return None;
        }
        Some(Self::Translation {
            interval: g.translation_interval(tick)?,
            axes,
        })
    }
}
#[derive(Default)]
struct MotionCache {
    key: Option<(Revision, FixedTime, u64)>,
    rows: Vec<(RenderSlot, Movement)>,
}
fn project<'a>(
    mask: Option<u64>,
    lookup: impl FnOnce(u32) -> Option<&'a ProjectionRules>,
    w: &World,
    id: Entity,
    time: FixedTime,
    alpha: f64,
) -> Result<Option<(u32, Row, Option<Movement>)>, String> {
    let Some(model) = w.get::<Model>(id) else {
        return Ok(None);
    };
    let style = w.get::<RenderStyle>(id).copied().unwrap_or_default();
    if !style.visible || style.layers & mask.unwrap_or(u64::MAX) == 0 {
        return Ok(None);
    }
    let key = model.prefab;
    let asset = lookup(key).ok_or_else(|| format!("missing render asset {key}"))?;
    let global = w.get::<GlobalTransform>(id);
    let pose = global.map_or(model.transform, |g| {
        model.transform.then(g.sample(time.tick, alpha))
    });
    let mut clip = style.clip;
    if let Some(animation) = w.get::<AnimationState>(id) {
        if !asset.clips.is_empty() {
            clip = *asset
                .clips
                .get(animation.clip)
                .ok_or_else(|| format!("unregistered clip {}", animation.clip))?;
        }
        // An explicit ECS clock (including paused frames) takes precedence.
        clip.phase += animation.seconds(time.delta) as f32 * clip.fps;
        clip.fps = 0.;
    }
    let actor = actor_from_pose(pose, style, clip, asset, id)?;
    Ok(Some((
        key,
        Row {
            id,
            actor,
            binding: style.binding,
            pickable: style.pickable,
            layers: style.layers,
        },
        global
            .filter(|g| g.interpolates(time.tick) && alpha < 1.)
            .map(|g| {
                let offset = model.transform.origin();
                if offset.x == 0.
                    && offset.y == 0.
                    && offset.z == 0.
                    && let Some(interval) = g.translation_interval(time.tick)
                {
                    Movement::Translation {
                        interval,
                        axes: Movement::axes(g),
                    }
                } else {
                    Movement::Transform
                }
            }),
    )))
}
pub(super) mod parallel;
mod tails;
pub(super) struct Delta {
    tails: BTreeMap<u32, tails::Tail>,
    edits: Vec<(RenderSlot, Row, Option<Movement>)>,
    inspected: usize,
    translated: usize,
}
struct DeltaInput<'a> {
    locations: &'a HashMap<Entity, RenderSlot>,
    interpolating: &'a BTreeSet<Entity>,
    layer_mask: Option<u64>,
}
impl DeltaInput<'_> {
    fn gather<'a>(
        &self,
        w: &World,
        time: FixedTime,
        alpha: f64,
        cursor: Revision,
        sample_changed: bool,
        lookup: impl Fn(u32) -> Option<&'a ProjectionRules>,
    ) -> Result<Option<Delta>, String> {
        let mut dirty = Vec::new();
        if sample_changed {
            dirty.extend(self.interpolating.iter().copied());
        }
        macro_rules! track {
            ($t:ty) => {
                if w.component_changed::<$t>(cursor) {
                    dirty.extend(w.changed::<$t>(cursor).map(|(id, _)| id));
                    if w.membership_changed::<$t>(cursor)
                        && let Some(gone) = w.removed_since::<$t>(cursor)
                    {
                        dirty.extend(gone);
                    }
                }
            };
        }
        track!(GlobalTransform);
        track!(Model);
        track!(RenderStyle);
        track!(AnimationState);
        dirty.sort_unstable();
        dirty.dedup();
        let inspected = dirty.len();
        let mut edits = Vec::with_capacity(inspected);
        let mut tails = BTreeMap::<u32, tails::Tail>::new();
        for &id in &dirty {
            let row = project(self.layer_mask, &lookup, w, id, time, alpha)?;
            match (row, self.locations.get(&id).copied()) {
                (None, None) => {}
                (Some((key, r, moving)), Some(slot)) if key == slot.asset => {
                    edits.push((slot, r, moving));
                }
                (Some((key, row, moving)), None) if inspected <= tails::MAX_PATCH => {
                    tails.entry(key).or_default().added.push((row, moving));
                }
                (None, Some(slot)) if inspected <= tails::MAX_PATCH => {
                    tails
                        .entry(slot.asset)
                        .or_default()
                        .removed
                        .push((slot, id));
                }
                _ => return Ok(None),
            }
        }
        edits.sort_unstable_by_key(|(slot, _, _)| (slot.asset, slot.batch, slot.row));

        Ok(Some(Delta {
            tails,
            edits,
            inspected,
            translated: 0,
        }))
    }
}

#[derive(Default)]
pub struct RenderWorld {
    assets: BTreeMap<u32, Asset>,
    leases: BTreeMap<u32, crate::assets::GpuLease>,
    locations: HashMap<Entity, RenderSlot>,
    cursor: Option<Revision>,
    layer_mask: Option<u64>,
    interpolating: BTreeSet<Entity>,
    motion: MotionCache,
    last_sample: Option<(FixedTime, f64)>,
    generation: u64,
    memory: WorldReservation,
    device_limits: Option<BatchLimits>,
    lod_scale: Option<f32>,
}
impl RenderWorld {
    fn create_shard(&self, asset: &Asset, index: usize) -> Result<GpuWorld, String> {
        let gpu = (asset.factory)(index)?;
        if let Some(limits) = self.device_limits {
            gpu.fit_capacity(limits)?;
        }
        if let Some(scale) = self.lod_scale {
            gpu.set_lod_scale(scale)?;
        }
        gpu.set_native_shadows(true)?;
        if let Some(group) = &asset.light_group {
            gpu.set_light_group(Some(group))?;
        }
        Ok(gpu)
    }
    /// Set before headless extraction if those batches will later reach a GPU.
    pub fn configure_device(&mut self, renderer: &Renderer) {
        self.device_limits = Some(BatchLimits::from_device(&renderer.device));
    }
    /// The factory runs once per resident shard. Each registration needs
    /// a distinct name. Empty shards are dropped after successful publication.
    pub fn register(
        &mut self,
        key: u32,
        factory: impl Fn(usize) -> Result<GpuWorld, String> + 'static,
    ) -> Result<(), String> {
        if self.assets.contains_key(&key) {
            return Err(format!("render asset {key} already registered"));
        }
        self.assets.insert(
            key,
            Asset {
                rules: ProjectionRules::default(),
                factory: Box::new(factory),
                batches: vec![],
                light_group: None,
                lighting: Frame {
                    ambient: [1.; 3],
                    ..Default::default()
                },
            },
        );
        self.cursor = None;
        Ok(())
    }
    pub(super) fn minimum_radius(&mut self, key: u32, radius: f32) {
        if let Some(asset) = self.assets.get_mut(&key) {
            asset.rules.minimum_radius = radius;
        }
    }
    /// Tie a revision's residency token to its render registration. Clearing
    /// the render world or retiring the asset releases its token.
    pub fn keep_resident(
        &mut self,
        key: u32,
        token: crate::assets::GpuLease,
    ) -> Result<(), String> {
        if !self.assets.contains_key(&key) {
            return Err("unknown render asset".into());
        }
        let std::collections::btree_map::Entry::Vacant(slot) = self.leases.entry(key) else {
            return Err("asset already has a residency token".into());
        };
        slot.insert(token);
        Ok(())
    }
    /// Register a single callback for all active, leased draw batches.
    /// Custom submitters call this after handing the last command buffer
    /// of the frame to this queue. GameRuntime::frame does it automatically.
    pub fn track_submission(&self, renderer: &Renderer) -> usize {
        if self.leases.is_empty() {
            return 0;
        }
        let receipts: Vec<_> = self
            .leases
            .iter()
            .filter(|(id, _)| self.assets.get(id).is_some_and(|a| !a.batches.is_empty()))
            .map(|(_, lease)| lease.track_submission())
            .collect();
        let count = receipts.len();
        if count != 0 {
            renderer.queue.on_submitted_work_done(move || {
                for receipt in receipts {
                    receipt.complete();
                }
            });
        }
        count
    }

    pub fn unregister(&mut self, key: u32) -> Result<(), String> {
        let asset = self.assets.get(&key).ok_or("unknown render asset")?;
        if !asset.batches.is_empty() {
            return Err("asset still has live instances".into());
        }
        self.assets.remove(&key);
        self.leases.remove(&key);
        Ok(())
    }
    /// Configure shared occupancy before the asset has any live shards.
    pub fn set_light_group(&mut self, key: u32, group: Option<&str>) -> Result<(), String> {
        let asset = self.assets.get_mut(&key).ok_or("unknown render asset")?;
        if !asset.batches.is_empty() || group.is_some_and(|g| g.trim().is_empty()) {
            return Err("expected an idle asset and a nonempty light group".into());
        }
        asset.light_group = group.map(str::to_owned);
        Ok(())
    }
    pub fn set_lighting(&mut self, key: u32, frame: Frame) -> Result<(), String> {
        if !frame.actors.is_empty() {
            return Err("lighting frame must not contain instance data".into());
        }
        let asset = self.assets.get_mut(&key).ok_or("unknown render asset")?;
        for batch in &asset.batches {
            batch.gpu.validate_submission(&frame, &[])?;
        }
        asset.lighting = frame;
        self.cursor = None;
        Ok(())
    }
    pub fn clip(&mut self, key: u32, name: &'static str, clip: Clip) -> Result<(), String> {
        if clip.samples == 0 || !clip.phase.is_finite() || !clip.fps.is_finite() {
            return Err("invalid animation clip".into());
        }
        self.assets
            .get_mut(&key)
            .ok_or("unknown render asset")?
            .rules
            .clips
            .insert(name, clip);
        self.cursor = None;
        Ok(())
    }
    pub fn set_lod_scale(&mut self, scale: f32) -> Result<(), String> {
        if !(0.125..=8.).contains(&scale) {
            return Err("invalid projected LOD scale".into());
        }
        for (_, _, batch) in self.batches() {
            batch.set_lod_scale(scale)?;
        }
        self.lod_scale = Some(scale);
        Ok(())
    }
    /// Project only objects participating in the selected camera layers.
    pub fn set_layer_mask(&mut self, mask: Option<u64>) {
        if self.layer_mask != mask {
            self.layer_mask = mask;
            self.invalidate();
        }
    }
    pub fn slot(&self, id: Entity) -> Option<RenderSlot> {
        self.locations.get(&id).copied()
    }
    pub fn reservation(&self) -> WorldReservation {
        self.memory
    }
    /// Inspect the last CPU-side instance sent to this render slot. The
    /// game world still contains the exact last committed physics pose.
    pub fn projected_actor(&self, id: Entity) -> Option<&Actor> {
        let slot = self.slot(id)?;
        let row = self
            .assets
            .get(&slot.asset)?
            .batches
            .get(slot.batch)?
            .rows
            .get(slot.row)?;
        (row.id == id).then_some(&row.actor)
    }
    pub fn batches(&self) -> impl Iterator<Item = (u32, usize, &GpuWorld)> {
        self.assets.iter().flat_map(|(&key, asset)| {
            asset
                .batches
                .iter()
                .enumerate()
                .map(move |(index, b)| (key, index, &b.gpu))
        })
    }
    pub fn statistics(&self) -> Vec<(u32, usize, Statistics)> {
        self.batches()
            .map(|(k, i, b)| (k, i, b.statistics()))
            .collect()
    }
    pub fn extensions(&self) -> Vec<String> {
        self.batches()
            .map(|(_, _, b)| b.name().to_owned())
            .collect()
    }
    pub fn clear(&mut self) {
        self.assets.clear();
        self.leases.clear();
        self.locations.clear();
        self.cursor = None;
        self.generation = self.generation.wrapping_add(1);
        self.interpolating.clear();
        self.motion = MotionCache::default();
        self.memory = WorldReservation::default();
    }
    /// Reconcile all rows on the next frame, for example after out-of-band
    /// visual asset edits. Unchanged GPU rows remain resident.
    pub fn invalidate(&mut self) {
        self.cursor = None;
    }
    pub fn references(&self, key: u32) -> usize {
        self.assets
            .get(&key)
            .map_or(0, |a| a.batches.iter().map(|b| b.rows.len()).sum())
    }
    /// Capture only CPU-side settings. The factory, registration and GPU
    /// residency remain on the owning thread.
    pub fn schema(&self) -> RenderSchema {
        RenderSchema {
            mask: self.layer_mask,
            rules: self
                .assets
                .iter()
                .map(|(&key, a)| (key, a.rules.clone()))
                .collect(),
        }
    }
    /// Reconcile only membership and identity changes. Pose and style writes
    /// patch existing rows. Re-sample moving roots between fixed ticks.
    pub fn extract(
        &mut self,
        w: &World,
        time: FixedTime,
        alpha: f64,
        budget: MemoryLimits,
    ) -> Result<Extraction, String> {
        if !(0.0..=1.0).contains(&alpha) {
            return Err("invalid render interpolation".into());
        }
        let Some(cursor) = self.incremental_cursor(w, time, alpha) else {
            return self.reconcile(w, time, alpha, budget);
        };
        let seconds = sample_seconds(time, alpha);
        let mut edits = Vec::new();
        let mut translated = 0;
        let inspected;
        let sample_changed = self.last_sample != Some((time, alpha));
        // A repeated presentation must not discard the interval metadata.
        if !sample_changed && cursor == w.revision() {
            return Ok(Extraction {
                visible: self.locations.len(),
                batches: self.batches().count(),
                ..Default::default()
            });
        }
        let complete = alpha < 1. && self.motion.rows.len() == self.interpolating.len();
        let cached = complete && self.motion.key == Some((w.revision(), time, self.generation));
        // Look up only the new global transforms if membership, styles and
        // model bindings are unchanged. New movers require the general path.
        let advance = !cached
            && complete
            && sample_changed
            && self
                .motion
                .key
                .is_some_and(|(rev, _, serial)| rev == cursor && serial == self.generation)
            && !w.membership_changed::<GlobalTransform>(cursor)
            && !w.component_changed::<Model>(cursor)
            && !w.component_changed::<RenderStyle>(cursor)
            && !w.component_changed::<AnimationState>(cursor)
            && w.changed::<GlobalTransform>(cursor).all(|(id, _)| {
                self.interpolating.contains(&id) || !self.locations.contains_key(&id)
            });
        if cached || advance {
            inspected = self.motion.rows.len();
            edits.reserve(inspected);
            for &(slot, prior) in &self.motion.rows {
                let batch = &self.assets[&slot.asset].batches[slot.batch];
                let mut row = batch.rows[slot.row];
                let mut kind = if cached {
                    Some(prior)
                } else {
                    prior.refresh(w, row.id, time.tick)
                };
                match kind {
                    Some(Movement::Translation {
                        interval: [a, b], ..
                    }) => {
                        row.actor.position = std::array::from_fn(|i| {
                            if alpha == 0. {
                                a[i] as f32
                            } else {
                                (a[i] + (b[i] - a[i]) * alpha) as f32
                            }
                        });
                        translated += 1;
                    }
                    Some(Movement::Transform) | None => {
                        let Some((key, next, movement)) = project(
                            self.layer_mask,
                            |k| self.assets.get(&k).map(|a| &a.rules),
                            w,
                            row.id,
                            time,
                            alpha,
                        )?
                        else {
                            return self.reconcile(w, time, alpha, budget);
                        };
                        if key != slot.asset {
                            return self.reconcile(w, time, alpha, budget);
                        }
                        row = next;
                        kind = movement;
                    }
                }
                batch
                    .gpu
                    .validate_resident_edit(&row.actor, &row.binding, seconds)?;
                edits.push((slot, row, kind));
            }
        } else {
            let Some(delta) =
                self.delta_input()
                    .gather(w, time, alpha, cursor, sample_changed, |k| {
                        self.assets.get(&k).map(|a| &a.rules)
                    })?
            else {
                return self.reconcile(w, time, alpha, budget);
            };
            return self.apply_delta(w, time, alpha, delta, budget);
        }
        self.commit_edits(
            w,
            time,
            alpha,
            Delta {
                edits,
                inspected,
                translated,
                tails: Default::default(),
            },
            cached,
            advance,
        )
    }
    fn delta_input(&self) -> DeltaInput<'_> {
        DeltaInput {
            locations: &self.locations,
            interpolating: &self.interpolating,
            layer_mask: self.layer_mask,
        }
    }
    fn incremental_cursor(&self, w: &World, time: FixedTime, alpha: f64) -> Option<Revision> {
        let cursor = self.cursor?;
        // Frame stepping may visit the committed endpoint and scrub back
        // into the same interval. Endpoint publication retires moving rows.
        // Rebuild the interval index on this infrequent reverse transition.
        if self.last_sample.is_some_and(|(last, fraction)| {
            last.delta != time.delta
                || last.tick > time.tick
                || (last.tick == time.tick && fraction == 1. && alpha < 1.)
        }) || w.removed_since::<Model>(cursor).is_none()
            || w.removed_since::<RenderStyle>(cursor).is_none()
            || w.removed_since::<GlobalTransform>(cursor).is_none()
            || w.removed_since::<AnimationState>(cursor).is_none()
        {
            return None;
        }
        Some(cursor)
    }
    fn apply_delta(
        &mut self,
        w: &World,
        time: FixedTime,
        alpha: f64,
        mut delta: Delta,
        limits: MemoryLimits,
    ) -> Result<Extraction, String> {
        let seconds = sample_seconds(time, alpha);
        if !delta.tails.is_empty() && !self.check_tails(&delta.tails, seconds, limits)? {
            return self.reconcile(w, time, alpha, limits);
        }
        for (slot, row, _) in &delta.edits {
            let batch = &self.assets[&slot.asset].batches[slot.batch];
            batch
                .gpu
                .validate_resident_edit(&row.actor, &row.binding, seconds)?;
        }
        let (inserted, removed) = self.apply_tails(&mut delta)?;
        let mut result = self.commit_edits(w, time, alpha, delta, false, false)?;
        result.inserted = inserted;
        result.removed = removed;
        Ok(result)
    }
    fn commit_edits(
        &mut self,
        w: &World,
        time: FixedTime,
        alpha: f64,
        delta: Delta,
        cached: bool,
        advance: bool,
    ) -> Result<Extraction, String> {
        let Delta {
            edits,
            inspected,
            translated,
            tails: _,
        } = delta;
        let seconds = sample_seconds(time, alpha);
        if !cached {
            self.motion.rows.clear();
            self.motion.key = None;
        }
        let mut stats = Extraction {
            inspected,
            translated,
            visible: self.locations.len(),
            ..Default::default()
        };
        let mut changes = Vec::new();
        for group in edits.chunk_by(|(a, _, _), (b, _, _)| a.asset == b.asset && a.batch == b.batch)
        {
            let first = group[0].0;
            let batch = &mut self
                .assets
                .get_mut(&first.asset)
                .ok_or("missing asset")?
                .batches[first.batch];
            changes.clear();
            for &(slot, row, _) in group {
                if batch.rows[slot.row] != row {
                    changes.push((slot.row, row.actor, row.binding));
                }
            }
            batch.gpu.update_actors(&changes)?;
            for &(slot, row, moving) in group {
                if !cached {
                    if let Some(track) = moving {
                        if !advance {
                            self.interpolating.insert(row.id);
                        }
                        self.motion.rows.push((slot, track));
                    } else {
                        self.interpolating.remove(&row.id);
                    }
                }
                let prior = batch.rows[slot.row];
                if prior != row {
                    if prior.pickable != row.pickable || prior.layers != row.layers {
                        self.generation = self.generation.wrapping_add(1);
                    }
                    batch.rows[slot.row] = row;
                    stats.updated += 1;
                }
            }
        }
        for (_, _, gpu) in self.batches() {
            gpu.set_time(seconds)?;
            stats.batches += 1;
        }
        self.cursor = Some(w.revision());
        self.last_sample = Some((time, alpha));
        self.motion.key = Some((w.revision(), time, self.generation));
        Ok(stats)
    }
    fn reconcile(
        &mut self,
        w: &World,
        time: FixedTime,
        alpha: f64,
        budget: MemoryLimits,
    ) -> Result<Extraction, String> {
        let prepared = self.schema().prepare(w, time, alpha)?;
        self.publish(w, prepared, budget)
    }
    /// Admit a previously extracted frame. Reject stale results *before*
    /// calling any factory or changing a live GPU row. Revision includes the
    /// world's identity, so a replacement at the same tick cannot alias it.
    pub fn publish(
        &mut self,
        w: &World,
        prepared: PreparedProjection,
        budget: MemoryLimits,
    ) -> Result<Extraction, String> {
        let PreparedProjection {
            schema,
            revision,
            time,
            alpha,
            mut rows,
            mut locations,
            moving,
            mut stats,
        } = prepared;
        if revision != w.revision() || schema != self.schema() {
            return Err("stale render projection".into());
        }
        let seconds = sample_seconds(time, alpha);
        let mut plan = Vec::new();
        let mut new = Vec::new();
        let mut memory = WorldReservation::default();
        // Construct replacement shards and validate all rows before touching
        // the last good projection. Failed admissions drop their registrations.
        for (&key, staged) in &mut rows {
            let group = &staged.rows;
            let asset = &self.assets[&key];
            let mut first = 0;
            let mut index = 0;
            while first < group.len() {
                let gpu = if let Some(existing) = asset.batches.get(index) {
                    &existing.gpu
                } else {
                    let gpu = self.create_shard(asset, index)?;
                    new.push((
                        key,
                        BatchState {
                            gpu,
                            rows: Vec::new(),
                        },
                    ));
                    &new.last().ok_or("missing staged batch")?.1.gpu
                };
                let cost = gpu.reservation();
                memory.source_bytes = memory.source_bytes.saturating_add(cost.source_bytes);
                memory.buffer_bytes = memory.buffer_bytes.saturating_add(cost.buffer_bytes);
                memory.atlas_bytes = memory.atlas_bytes.saturating_add(cost.atlas_bytes);
                budget.check(memory)?;
                let end = (first + gpu.capacity() as usize).min(group.len());
                let (actors, bindings) = if first == 0 && end == group.len() {
                    (
                        std::mem::take(&mut staged.actors),
                        std::mem::take(&mut staged.bindings),
                    )
                } else {
                    (
                        staged.actors[first..end].to_vec(),
                        staged.bindings[first..end].to_vec(),
                    )
                };
                let frame = Frame {
                    actors,
                    seconds,
                    ..asset.lighting.clone()
                };
                gpu.validate_submission(&frame, &bindings)?;
                plan.push(Publication {
                    key,
                    index,
                    span: first..end,
                    frame,
                    bindings,
                });
                index += 1;
                first = end;
            }
        }
        stats.allocated = new.len();
        let previous = self.batches().count();
        for (key, batch) in new {
            self.assets
                .get_mut(&key)
                .ok_or("missing asset")?
                .batches
                .push(batch);
        }
        let disjoint =
            self.locations.is_empty() || self.cursor.is_some_and(|last| !last.same_world(revision));
        let mut used = BTreeMap::new();
        for Publication {
            key,
            index,
            span,
            frame,
            bindings,
        } in plan
        {
            let live = &mut self.assets.get_mut(&key).ok_or("missing asset")?.batches[index];
            let group = &mut rows.get_mut(&key).ok_or("missing staged rows")?.rows;
            let part = &group[span.clone()];
            if disjoint {
                stats.inserted += part.len();
            }
            if !disjoint || index > 0 {
                for (i, row) in part.iter().enumerate() {
                    if index > 0 {
                        locations.insert(
                            row.id,
                            RenderSlot {
                                asset: key,
                                batch: index,
                                row: i,
                            },
                        );
                    }
                    if !disjoint {
                        if !self.locations.contains_key(&row.id) {
                            stats.inserted += 1;
                        } else if live.rows.get(i) != Some(row) {
                            stats.updated += 1;
                        }
                    }
                }
            }
            live.gpu.submit_scene(frame, bindings)?;
            if span.start == 0 && span.end == group.len() {
                live.rows = std::mem::take(group);
            } else {
                live.rows.clear();
                live.rows.extend_from_slice(part);
            }
            used.insert(key, index + 1);
        }
        for (&key, asset) in &mut self.assets {
            asset.batches.truncate(used.get(&key).copied().unwrap_or(0));
        }
        stats.visible = locations.len();
        stats.batches = self.batches().count();
        stats.removed = self.locations.len() + stats.inserted - stats.visible;
        stats.released = previous + stats.allocated - stats.batches;
        self.locations = locations;
        self.motion.key = None;
        self.motion.rows.clear();
        self.interpolating = moving;
        self.cursor = Some(w.revision());
        self.last_sample = Some((time, alpha));
        self.generation = self.generation.wrapping_add(1);
        self.memory = memory;
        Ok(stats)
    }
}

#[derive(Debug, Clone)]
pub enum SceneHit {
    /// Native hit measured from the clipped near point. Use distance()
    /// for the common distance from the original ray origin.
    Native { hit: Hit3D, distance: f64 },
    Entity {
        entity: Entity,
        asset: u32,
        batch: usize,
        hit: WorldHit,
    },
}
impl SceneHit {
    pub fn distance(&self) -> f64 {
        match self {
            Self::Native { distance, .. } => *distance,
            Self::Entity { hit, .. } => f64::from(hit.distance),
        }
    }
}
pub struct Pick {
    generation: u64,
    tickets: Vec<(u32, usize, WorldPick)>,
    closest: Option<SceneHit>,
}
impl RenderWorld {
    /// Merge native model queries with exact skinned GPU geometry in world meters.
    pub fn pick(
        &self,
        ray: ViewRay3D,
        native: Option<&SceneModel>,
        layers: Option<i64>,
    ) -> Result<Pick, String> {
        if !ray.valid
            || !ray.near_distance.is_finite()
            || ray.near_distance < 0.
            || ray.far_distance <= ray.near_distance
        {
            return Err("invalid scene ray".into());
        }
        let v = ray.direction;
        let len = v.x.hypot(v.y).hypot(v.z);
        if !len.is_finite()
            || len <= 0.
            || ray.far_distance.is_nan()
            || ![ray.origin.x, ray.origin.y, ray.origin.z]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err("invalid pick segment".into());
        }
        let layers = match (layers, self.layer_mask) {
            (Some(a), Some(b)) => Some(a & b as i64),
            (None, Some(b)) => Some(b as i64),
            _ => layers,
        };
        let closest = native.and_then(|model| {
            let d = ray.near_distance / len;
            let origin = crate::Point3D::new(
                ray.origin.x + v.x * d,
                ray.origin.y + v.y * d,
                ray.origin.z + v.z * d,
            );
            let h = ray_hit_model(
                model,
                origin,
                v,
                ray.far_distance - ray.near_distance,
                layers,
            );
            if !h.valid {
                return None;
            }
            Some(SceneHit::Native {
                distance: h.distance + ray.near_distance,
                hit: h,
            })
        });
        let mut tickets = vec![];
        for (&key, asset) in &self.assets {
            for (i, batch) in asset.batches.iter().enumerate() {
                let ignored = batch
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| {
                        (!r.pickable || layers.is_some_and(|mask| r.layers & mask as u64 == 0))
                            .then_some(i as u32)
                    })
                    .collect::<Vec<_>>();
                tickets.push((key, i, batch.gpu.pick(ray, &ignored)?));
            }
        }
        Ok(Pick {
            generation: self.generation,
            tickets,
            closest,
        })
    }
    pub fn poll_pick(
        &self,
        w: &World,
        request: &mut Pick,
    ) -> Poll<Result<Option<SceneHit>, String>> {
        if self.generation != request.generation {
            return Poll::Ready(Err("scene changed during pick".into()));
        }
        while let Some((key, batch, ticket)) = request.tickets.last() {
            let Poll::Ready(result) = ticket.poll() else {
                return Poll::Pending;
            };
            if let Some(hit) = result? {
                let row = self
                    .assets
                    .get(key)
                    .and_then(|a| a.batches.get(*batch))
                    .and_then(|b| b.rows.get(hit.actor as usize))
                    .ok_or("expired GPU row")?;
                if w.get::<Model>(row.id).is_none_or(|m| m.prefab != *key) {
                    return Poll::Ready(Err("picked entity retired".into()));
                }
                if request
                    .closest
                    .as_ref()
                    .is_none_or(|old| f64::from(hit.distance) < old.distance())
                {
                    request.closest = Some(SceneHit::Entity {
                        entity: row.id,
                        asset: *key,
                        batch: *batch,
                        hit,
                    });
                }
            }
            request.tickets.pop();
        }
        Poll::Ready(Ok(request.closest.take()))
    }
}
