//! UI-thread adapters for an optional headless xrack_ecs simulation.
//! Scene objects, signal connections and physics leases never enter the ECS.
#![forbid(unsafe_code)]

pub mod abilities;
pub mod activity;
pub mod animation;
pub mod app;
pub mod art2d;
pub mod asset_id;
pub mod atlas;
pub mod audio;
pub mod brain;
pub mod campaign;
#[cfg(not(target_arch = "wasm32"))]
pub mod collaboration;
pub mod combat;
pub mod command;
pub mod stage2d;
pub use command::GameplayCommand;
pub mod components;
#[cfg(not(target_arch = "wasm32"))]
pub mod content;
pub mod delivery;
pub mod effects;
pub mod fields;
pub mod fracture;
pub mod lifecycle;
pub mod liquid;
pub mod locomotion;
pub mod vfx;
pub use fields::FieldBindings;
pub use lifecycle::{PreparedGame, ScenePhase, SceneRequest, SceneStatus};
pub mod perception;
pub mod physics;
pub mod play;
pub mod presentation;
pub mod pursuit;
pub mod transform;
pub mod transit;
#[cfg(not(target_arch = "wasm32"))]
pub mod transport;
pub mod view;
pub mod worlds;
pub use app::{
    Advance, AnimationPlugin, FixedTime, GameApp, GameError, GameHost, GameModule, Playback,
    Plugin, SimulationState,
};
pub use worlds::{WorldId, WorldSender, WorldSession, WorldSet};
pub mod authoring;
pub mod foliage;
pub mod gameplay;
pub mod graph;
pub mod groups;
mod instances;
pub use instances::{InstanceBatchError, InstanceBatches};
pub mod inventory;
pub mod map;
mod math2d;
pub mod melee;
pub mod modules;
pub mod motion;
pub mod navigation;
pub mod network;
pub mod objectives;
pub mod partition;
pub mod platform;
pub mod plugins;
pub use plugins::{PluginBundle, PluginCatalog};
pub mod project;
pub mod replication;
pub mod rules;
pub mod save;
pub mod scene;
pub mod scenes;
pub mod session;
#[cfg(not(target_family = "wasm"))]
pub mod simulation;
pub use modules::{ComponentDomain, Game, GameModules, GameScreen, RunningGame, Systems};
#[cfg(all(feature = "studio", not(target_arch = "wasm32")))]
pub mod studio;
pub use session::GameSession;
pub mod spatial;
pub mod spawn;
pub mod squad;
pub mod surfaces;
pub mod terrain;

use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};
use xrack_ecs::{Component, Entity, Revision, World};
use xrack_runtime::{
    PhysicsWorld3D,
    scene3d::{GameObject3D, GameWorld3D, ObjectId3D, Prefab3D, Transform3D, Vector3D},
};

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnimationState {
    pub clip: &'static str,
    pub frame: u32,
}
impl AnimationState {
    pub fn new(clip: &'static str) -> Self {
        Self { clip, frame: 0 }
    }
    pub fn advance(&mut self, clip: &'static str) {
        if self.clip == clip {
            self.frame = self.frame.wrapping_add(1)
        } else {
            *self = Self::new(clip)
        }
    }
    pub fn seconds(self, tick: std::time::Duration) -> f64 {
        f64::from(self.frame) * tick.as_secs_f64()
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Instance3D<K> {
    pub prefab: K,
    pub transform: Transform3D,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneRow<K> {
    pub entity: Entity,
    pub instance: Instance3D<K>,
    pub animation: Option<AnimationState>,
}

/// A complete, immutable projection in creation order. Can cross a thread
/// boundary without moving the scene graph or borrowing simulation storage.
pub struct SceneFrame<K> {
    rows: Vec<SceneRow<K>>,
}

impl<K: Copy + Send + Sync + 'static> SceneFrame<K> {
    pub fn extract(world: &World) -> Self {
        let instance = world.lookup::<Instance3D<K>>();
        Self::project(world, |id| instance(id).copied())
    }
    pub fn project(
        world: &World,
        mut project: impl FnMut(Entity) -> Option<Instance3D<K>>,
    ) -> Self {
        let animation = world.lookup::<AnimationState>();
        let mut rows = Vec::with_capacity(world.len());
        for entity in world.entities() {
            if let Some(instance) = project(entity) {
                rows.push(SceneRow {
                    entity,
                    instance,
                    animation: animation(entity).copied(),
                });
            }
        }
        Self { rows }
    }
    pub fn rows(&self) -> &[SceneRow<K>] {
        &self.rows
    }
}

/// An owned transfer between simulation and renderer. A missing base means
/// this is a complete snapshot. A patch is valid for exactly one revision.
pub struct SceneDelta<K> {
    base: Option<Revision>,
    revision: Revision,
    frame: SceneFrame<K>,
    removed: Vec<Entity>,
}

impl<K: Copy + Send + Sync + 'static> SceneDelta<K> {
    pub fn extract(world: &World, base: Option<Revision>) -> Self {
        let revision = world.revision();
        if let Some(prev) = base
            && let Some(gone) = world.removed_since::<Instance3D<K>>(prev)
            && let Some(detached) = world.removed_since::<AnimationState>(prev)
        {
            let mut ids: Vec<_> = world
                .changed::<Instance3D<K>>(prev)
                .map(|(id, _)| id)
                .chain(world.changed::<AnimationState>(prev).map(|(id, _)| id))
                .chain(detached)
                .chain(gone)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            let model = world.lookup::<Instance3D<K>>();
            let animation = world.lookup::<AnimationState>();
            let mut rows = Vec::with_capacity(ids.len());
            let mut removed = Vec::new();
            for entity in ids {
                match model(entity) {
                    Some(&instance) => rows.push(SceneRow {
                        entity,
                        instance,
                        animation: animation(entity).copied(),
                    }),
                    None => removed.push(entity),
                }
            }
            Self {
                base,
                revision,
                frame: SceneFrame { rows },
                removed,
            }
        } else {
            Self {
                base: None,
                revision,
                frame: SceneFrame::extract(world),
                removed: Vec::new(),
            }
        }
    }
    pub fn is_full(&self) -> bool {
        self.base.is_none()
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    pub fn rows(&self) -> &[SceneRow<K>] {
        self.frame.rows()
    }
    pub fn removed(&self) -> &[Entity] {
        &self.removed
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncStats {
    pub spawned: usize,
    pub removed: usize,
    pub updated: usize,
    pub missing_prefabs: usize,
}

struct Binding<K> {
    key: K,
    node: ObjectId3D,
    animation: Option<AnimationState>,
    seen: bool,
}

pub struct SceneBridge<K, T> {
    prefabs: BTreeMap<K, Rc<Prefab3D<T>>>,
    nodes: HashMap<Entity, usize>,
    bindings: Vec<(Entity, Binding<K>)>,
    graph: GameWorld3D<T>,
    synced: Option<Revision>,
}
impl<K, T> Default for SceneBridge<K, T> {
    fn default() -> Self {
        Self {
            prefabs: BTreeMap::new(),
            nodes: HashMap::new(),
            bindings: Vec::new(),
            graph: GameWorld3D::default(),
            synced: None,
        }
    }
}

impl<K: Copy + Ord + Send + Sync + 'static, T> SceneBridge<K, T> {
    pub fn register(&mut self, key: K, prefab: Rc<Prefab3D<T>>) {
        self.synced = None;
        if let Some(old) = self.prefabs.insert(key, prefab.clone()) {
            self.graph.refresh(&old, &prefab);
        }
    }
    pub fn graph(&self) -> &GameWorld3D<T> {
        &self.graph
    }
    pub fn node(&self, id: Entity) -> Option<&GameObject3D<T>> {
        self.graph.get(self.bindings[*self.nodes.get(&id)?].1.node)
    }
    pub fn node_mut(&mut self, id: Entity) -> Option<&mut GameObject3D<T>> {
        self.synced = None;
        self.graph
            .get_mut(self.bindings[*self.nodes.get(&id)?].1.node)
    }
    pub fn animation(&self, id: Entity) -> Option<AnimationState> {
        self.bindings[*self.nodes.get(&id)?].1.animation
    }

    pub fn revision(&self) -> Option<Revision> {
        self.synced
    }
    /// Reject a dropped or out-of-order patch before touching any binding.
    /// On rejection request another delta using the bridge's actual cursor.
    pub fn sync_delta(&mut self, delta: &SceneDelta<K>) -> Option<SyncStats> {
        let stats = if delta.is_full() {
            self.sync(&delta.frame)
        } else {
            if delta.base != self.synced {
                return None;
            }
            let mut stats = SyncStats::default();
            for id in &delta.removed {
                self.retire(*id, &mut stats);
            }
            for row in delta.rows() {
                self.apply(row, false, &mut stats);
            }
            stats
        };
        self.synced = (stats.missing_prefabs == 0).then_some(delta.revision);
        Some(stats)
    }

    fn retire(&mut self, id: Entity, stats: &mut SyncStats) {
        if let Some(index) = self.nodes.remove(&id) {
            let (_, old) = self.bindings.swap_remove(index);
            if let Some((moved, _)) = self.bindings.get(index) {
                self.nodes.insert(*moved, index);
            }
            self.graph.despawn(old.node);
            stats.removed += 1;
        }
    }

    /// Colocated hosts borrow changed rows directly. A world replacement
    /// or a gap in the bounded removal history requires a complete snapshot.
    pub fn sync_world(&mut self, world: &World) -> SyncStats {
        let now = world.revision();
        if self.synced == Some(now) {
            return SyncStats::default();
        }
        let stats = if let Some(previous) = self.synced
            && let Some(removed) = world.removed_since::<Instance3D<K>>(previous)
            && let Some(detached) = world.removed_since::<AnimationState>(previous)
        {
            let mut stats = SyncStats::default();
            let instance = world.lookup::<Instance3D<K>>();
            let animation = world.lookup::<AnimationState>();
            for id in removed {
                if instance(id).is_none() {
                    self.retire(id, &mut stats);
                }
            }
            for (entity, &instance) in world.changed::<Instance3D<K>>(previous) {
                self.apply(
                    &SceneRow {
                        entity,
                        instance,
                        animation: animation(entity).copied(),
                    },
                    false,
                    &mut stats,
                );
            }
            for id in detached {
                if animation(id).is_none()
                    && let Some(&index) = self.nodes.get(&id)
                    && self.bindings[index].1.animation.take().is_some()
                {
                    stats.updated += 1;
                }
            }
            // In a full animation tick both columns usually have the same
            // order. Check identity before using the contiguous binding.
            for (ordinal, (id, &state)) in world.changed::<AnimationState>(previous).enumerate() {
                let index = if self.bindings.get(ordinal).is_some_and(|b| b.0 == id) {
                    ordinal
                } else if let Some(&index) = self.nodes.get(&id) {
                    index
                } else {
                    continue;
                };
                let binding = &mut self.bindings[index].1;
                if binding.animation != Some(state) {
                    binding.animation = Some(state);
                    stats.updated += 1;
                }
            }
            stats
        } else {
            self.sync(&SceneFrame::extract(world))
        };
        self.synced = (stats.missing_prefabs == 0).then_some(now);
        stats
    }
    fn apply(&mut self, row: &SceneRow<K>, full: bool, stats: &mut SyncStats) {
        let id = row.entity;
        let key = row.instance.prefab;
        let Some(prefab) = self.prefabs.get(&key) else {
            stats.missing_prefabs += 1;
            self.retire(id, stats);
            return;
        };
        let index = *self.nodes.entry(id).or_insert_with(|| {
            stats.spawned += 1;
            self.bindings.push((
                id,
                Binding {
                    key,
                    node: self.graph.spawn(prefab.clone()),
                    animation: row.animation,
                    seen: false,
                },
            ));
            self.bindings.len() - 1
        });
        let binding = &mut self.bindings[index].1;
        if binding.key != key {
            self.graph.despawn(binding.node);
            stats.removed += 1;
            binding.node = self.graph.spawn(prefab.clone());
            binding.key = key;
            stats.spawned += 1;
        }
        binding.seen = full;
        Self::update_node(&mut self.graph, binding, row, stats);
    }

    fn update_node(
        graph: &mut GameWorld3D<T>,
        binding: &mut Binding<K>,
        row: &SceneRow<K>,
        stats: &mut SyncStats,
    ) {
        let Some(node) = graph.get_mut(binding.node) else {
            return;
        };
        let pose_changed = node.local() != row.instance.transform;
        if pose_changed {
            node.set_local(Some(row.instance.transform));
        }
        if pose_changed || binding.animation != row.animation {
            binding.animation = row.animation;
            stats.updated += 1;
        }
    }

    /// Apply a complete frame. Replacing or omitting a projected entity drops
    /// the corresponding hierarchy, SceneScope, owned bodies and joints.
    pub fn sync(&mut self, frame: &SceneFrame<K>) -> SyncStats {
        self.synced = None;
        let mut stats = SyncStats::default();
        // SceneFrame uses creation order, also the order of the binding tree.
        // Verify the entire identity/key sequence before touching any node.
        // A stable population can then be applied linearly without re-resolving
        // each prefab, searching by entity or marking nodes for removal.
        if self.nodes.len() == frame.rows().len()
            && self
                .bindings
                .iter()
                .zip(frame.rows())
                .all(|((id, b), row)| *id == row.entity && b.key == row.instance.prefab)
        {
            for ((_, binding), row) in self.bindings.iter_mut().zip(frame.rows()) {
                Self::update_node(&mut self.graph, binding, row, &mut stats);
            }
            return stats;
        }
        for row in frame.rows() {
            self.apply(row, true, &mut stats);
        }
        let mut i = 0;
        while i < self.bindings.len() {
            let (id, binding) = &mut self.bindings[i];
            if std::mem::take(&mut binding.seen) {
                i += 1;
            } else {
                let id = *id;
                self.retire(id, &mut stats);
            }
        }
        stats
    }
}

/// Keep body handles local to the physics host. Call after the fixed step.
/// Dynamic bodies supply a rigid pose. Put authored visual scale on a prefab child.
pub fn read_dynamic_pose<K: Copy + Send + Sync + 'static>(
    world: &mut World,
    id: Entity,
    physics: &PhysicsWorld3D,
    body: i64,
) -> bool {
    if !physics.is_dynamic(body) {
        return false;
    }
    let Some(current) = world.get::<Instance3D<K>>(id) else {
        return false;
    };
    let transform = Transform3D::from_trs(
        physics.position(body),
        physics.orientation(body),
        Vector3D::new(1., 1., 1.),
    );
    if current.transform != transform
        && let Some(view) = world.get_mut::<Instance3D<K>>(id)
    {
        view.transform = transform;
    }
    true
}

#[cfg(test)]
mod tests;
