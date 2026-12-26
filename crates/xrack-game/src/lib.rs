//! UI-thread adapters for an optional headless xrack_ecs simulation.
//! Scene objects, signal connections and physics leases never enter the ECS.
#![forbid(unsafe_code)]

pub mod abilities;
pub mod activity;
pub mod animation;
pub mod app;
pub mod atlas;
pub mod audio;
pub mod brain;
pub mod campaign;
#[cfg(not(target_arch = "wasm32"))]
pub mod collaboration;
pub mod combat;
pub mod command;
pub use command::GameplayCommand;
pub mod components;
#[cfg(not(target_arch = "wasm32"))]
pub mod content;
pub mod delivery;
pub mod effects;
pub mod fields;
pub mod lifecycle;
pub mod locomotion;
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
pub use app::{
    Advance, AnimationPlugin, FixedTime, GameApp, GameError, GameHost, GameModule, Playback, Plugin,
};
pub mod authoring;
pub mod foliage;
pub mod gameplay;
pub mod graph;
pub mod groups;
pub mod inventory;
pub mod map;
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
    nodes: HashMap<Entity, Binding<K>>,
    graph: GameWorld3D<T>,
    synced: Option<Revision>,
}
impl<K, T> Default for SceneBridge<K, T> {
    fn default() -> Self {
        Self {
            prefabs: BTreeMap::new(),
            nodes: HashMap::new(),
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
        self.graph.get(self.nodes.get(&id)?.node)
    }
    pub fn node_mut(&mut self, id: Entity) -> Option<&mut GameObject3D<T>> {
        self.synced = None;
        self.graph.get_mut(self.nodes.get(&id)?.node)
    }
    pub fn animation(&self, id: Entity) -> Option<AnimationState> {
        self.nodes.get(&id)?.animation
    }

    /// For a colocated simulation, scan only the projection columns that
    /// received writes. Reconcile membership changes and world replacement
    /// with a complete projection.
    pub fn sync_world(&mut self, world: &World) -> SyncStats {
        let now = world.revision();
        if self.synced == Some(now) {
            return SyncStats::default();
        }
        let stats = if let Some(previous) = self.synced
            && !world.membership_changed::<Instance3D<K>>(previous)
            && !world.membership_changed::<AnimationState>(previous)
        {
            let mut stats = SyncStats::default();
            let animation = world.lookup::<AnimationState>();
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
            for (id, &state) in world.changed::<AnimationState>(previous) {
                if let Some(binding) = self.nodes.get_mut(&id)
                    && binding.animation != Some(state)
                {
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
            if let Some(old) = self.nodes.remove(&id) {
                self.graph.despawn(old.node);
                stats.removed += 1;
            }
            return;
        };
        let binding = self.nodes.entry(id).or_insert_with(|| {
            stats.spawned += 1;
            Binding {
                key,
                node: self.graph.spawn(prefab.clone()),
                animation: row.animation,
                seen: false,
            }
        });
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
                .nodes
                .iter()
                .zip(frame.rows())
                .all(|((&id, b), row)| id == row.entity && b.key == row.instance.prefab)
        {
            for (binding, row) in self.nodes.values_mut().zip(frame.rows()) {
                Self::update_node(&mut self.graph, binding, row, &mut stats);
            }
            return stats;
        }
        for row in frame.rows() {
            self.apply(row, true, &mut stats);
        }
        self.nodes.retain(|_, binding| {
            if std::mem::take(&mut binding.seen) {
                true
            } else {
                self.graph.despawn(binding.node);
                stats.removed += 1;
                false
            }
        });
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
