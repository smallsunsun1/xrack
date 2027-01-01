//! Hierarchy checkout for Play, including commands issued from ordinary XRack
//! callbacks. Requests are resolved in placement order after all scripts ran.
use super::bodies::{configure_actor, configure_joint};
use super::*;
use crate::{GameModules, GameplayCommand, spawn::SpawnPool};
use xrack_ecs::Entity;

/// Actor commands are applied in placement order at the end of the simulation step.
const MAX_REQUESTS: usize = 64;
const MAX_DEPTH: usize = 4;

#[derive(Clone, Default, Reflect, Component)]
pub struct TreeSpawner {
    pub prototype: EntityRef,
    #[inspect(skip)]
    pending: Vec<Request>,
    // Derived from persisted Ownership on restore. Never serialize allocator handles.
    #[inspect(skip)]
    live: Vec<EntityRef>,
}

impl TreeSpawner {
    pub fn new(prototype: u32) -> Self {
        Self {
            prototype: EntityRef::new(prototype),
            ..Default::default()
        }
    }
    /// Queue a hierarchy checkout for the end of the next simulation step.
    pub fn request_spawn(&mut self, at: [u32; 2]) -> Result<(), EditError> {
        if self.prototype.id().is_none() {
            return Err(EditError::InvalidValue);
        }
        self.enqueue(Request::Create(at))
    }
    /// None selects the oldest living copy. Named copies must belong to this owner.
    pub fn request_recycle(&mut self, root: Option<EntityRef>) -> Result<(), EditError> {
        if root.is_some_and(|key| !self.live.contains(&key)) {
            return Err(EditError::InvalidValue);
        }
        self.enqueue(Request::Recycle(root))
    }
    pub fn instances(&self) -> &[EntityRef] {
        &self.live
    }
    pub(super) fn forget(&mut self, id: u32) {
        self.live.retain(|entry| entry.id() != Some(id));
    }
    fn enqueue(&mut self, request: Request) -> Result<(), EditError> {
        if self.pending.len() >= MAX_REQUESTS {
            return Err(EditError::InvalidValue);
        }
        self.pending.push(request);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Request {
    Create([u32; 2]),
    Recycle(Option<EntityRef>),
}

/// Preserve accepted orders between a host command and the next commit.
/// Requests use placement IDs, never process-local handles or script data.
pub(super) fn pending_orders(world: &World) -> Vec<GameplayCommand> {
    let mut queued = world
        .join::<TreeSpawner, Placement>()
        .filter(|(_, s, _)| !s.pending.is_empty())
        .collect::<Vec<_>>();
    queued.sort_unstable_by_key(|(_, _, p)| p.id);
    queued
        .into_iter()
        .flat_map(|(_, s, p)| {
            s.pending.iter().map(move |order| match *order {
                Request::Create(at) => GameplayCommand::SpawnTree { owner: p.id, at },
                Request::Recycle(root) => GameplayCommand::RecycleTree {
                    owner: p.id,
                    root: root.and_then(|r| r.id()),
                },
            })
        })
        .collect()
}

pub(super) fn queue_order(
    world: &mut World,
    map: &WorldMap,
    layer: &ObjectLayer,
    event: &GameplayCommand,
) -> io::Result<()> {
    let owner = match *event {
        GameplayCommand::SpawnTree { owner, at: [x, z] } => {
            if !map.extent().is_some_and(|[w, h]| x < w && z < h) {
                return Err(invalid("Spawn point outside scene"));
            }
            owner
        }
        GameplayCommand::RecycleTree { owner, .. } => owner,
        _ => return Err(invalid("Expected a hierarchy order")),
    };
    let actor = layer
        .entity(owner)
        .ok_or_else(|| invalid("Missing tree owner"))?;
    let spawner = world
        .get_mut::<TreeSpawner>(actor)
        .ok_or_else(|| invalid("Missing TreeSpawner"))?;
    match *event {
        GameplayCommand::SpawnTree { at, .. } => spawner.request_spawn(at),
        GameplayCommand::RecycleTree { root, .. } => {
            spawner.request_recycle(root.map(EntityRef::new))
        }
        _ => return Err(invalid("Invalid hierarchy order")),
    }
    .map_err(io::Error::other)
}

#[derive(Clone, Default, Reflect, Component)]
pub(super) struct Ownership {
    pub(super) owner: u32,
}

/// Session-local, owner-scoped placement reference. Resolve before each use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeHandle {
    owner: EntityRef,
    root: EntityRef,
}
impl TreeHandle {
    pub fn root(self) -> EntityRef {
        self.root
    }
    pub fn owner(self) -> EntityRef {
        self.owner
    }
}

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    r.register_method::<TreeSpawner, (i64, i64), ()>(
        "TreeSpawner",
        "spawn-tree",
        &["x", "y"],
        |s, (x, y)| {
            let at = [
                u32::try_from(x).map_err(|_| EditError::InvalidValue)?,
                u32::try_from(y).map_err(|_| EditError::InvalidValue)?,
            ];
            s.request_spawn(at)
        },
    )?;
    r.register_method::<TreeSpawner, (), ()>("TreeSpawner", "recycle-tree", &[], |s, ()| {
        s.request_recycle(None)
    })?;
    r.register_query::<TreeSpawner, (), i64>("TreeSpawner", "tree-count", &[], |s, ()| {
        Ok(s.live.len() as i64)
    })?;
    r.register_query::<TreeSpawner, (i64,), EntityRef>(
        "TreeSpawner",
        "tree-at",
        &["index"],
        |s, (index,)| {
            Ok(usize::try_from(index)
                .ok()
                .and_then(|i| s.live.get(i).copied())
                .unwrap_or_default())
        },
    )?;
    r.register_method::<TreeSpawner, (EntityRef,), ()>(
        "TreeSpawner",
        "recycle-instance",
        &["id"],
        |s, (key,)| s.request_recycle(Some(key)),
    )
}

pub(super) fn refresh_handles(world: &mut World) {
    if world.query::<TreeSpawner>().next().is_none() {
        return;
    }
    let mut live = BTreeMap::<u32, Vec<EntityRef>>::new();
    for (_, o, p) in world.join::<Ownership, Placement>() {
        live.entry(o.owner).or_default().push(EntityRef::new(p.id));
    }
    for (_, s, p) in world.join_mut::<TreeSpawner, Placement>() {
        s.live = live.remove(&p.id).unwrap_or_default();
        s.live.sort_unstable();
    }
}
pub fn spawned_trees(world: &World, owner: u32) -> Vec<TreeHandle> {
    let mut live = world
        .join::<Ownership, Placement>()
        .filter(|(_, o, _)| o.owner == owner)
        .map(|(_, _, p)| TreeHandle {
            owner: EntityRef::new(owner),
            root: EntityRef::new(p.id),
        })
        .collect::<Vec<_>>();
    live.sort_unstable_by_key(|h| h.root);
    live
}
pub fn resolve_tree(
    world: &World,
    layer: &ObjectLayer,
    handle: TreeHandle,
) -> Option<xrack_ecs::Entity> {
    let entity = layer.entity(handle.root.id()?)?;
    let owner = world.get::<Ownership>(entity)?.owner;
    (owner == handle.owner.id()?).then_some(entity)
}
pub fn world_pose(
    world: &World,
    layer: &ObjectLayer,
    pivots: &BTreeMap<u32, f64>,
    id: u32,
) -> Option<xrack_runtime::scene3d::Transform3D> {
    let pose = world.get::<GlobalTransform>(layer.entity(id)?)?.current;
    Some(pose.then(LocalTransform::at(0., -*pivots.get(&id)?, 0.).0))
}

pub fn prototype(world: &World, layer: &ObjectLayer, id: u32) -> Option<u32> {
    world.get::<Spawned>(layer.entity(id)?).map(|s| s.prototype)
}

/// Borrow the live scene for one checkout or retirement. Hooks are limited
/// to script presence and notifications after a successful retirement.
pub struct Roster<'a> {
    pub app: &'a mut GameApp<PhysicsBridge>,
    pub layer: &'a mut ObjectLayer,
    pub scene: &'a mut WorldMap,
    pub modules: &'a GameModules<PhysicsBridge>,
    pub pool: &'a mut SpawnPool,
    pub systems: &'a mut SceneSystems,
    pub pivots: &'a mut BTreeMap<u32, f64>,
    pub scripted: fn(&World, Entity) -> bool,
    pub ready: bool,
    pub retired: Option<&'a mut dyn FnMut(u32)>,
}

impl SceneWorld {
    pub fn roster<'a>(&'a mut self, modules: &'a GameModules<PhysicsBridge>) -> Roster<'a> {
        Roster {
            app: &mut self.app,
            layer: &mut self.layer,
            scene: &mut self.scene,
            modules,
            pool: &mut self.pool,
            systems: &mut self.systems,
            pivots: &mut self.pivots,
            scripted: |_, _| false,
            ready: true,
            retired: None,
        }
    }
}

impl Roster<'_> {
    pub fn spawn(&mut self, prototype: u32) -> io::Result<u32> {
        self.app.ensure_committed().map_err(io::Error::other)?;
        let origin = world_pose(&self.app.world, self.layer, self.pivots, prototype)
            .ok_or_else(|| invalid("Select a scene object"))?
            .origin();
        let source = [origin.x, origin.y, origin.z];
        let (w, h, k) = dimensions(self.scene);
        let n = self.app.world.query::<Spawned>().count();
        let angle = n as f64 * 2.4;
        let radius = 2. + (n as f64).sqrt() * 0.7;
        let at = [
            ((source[0] + angle.cos() * radius) * k + w / 2.)
                .round()
                .clamp(0., w - 1.) as u32,
            ((source[2] + angle.sin() * radius) * k + h / 2.)
                .round()
                .clamp(0., h - 1.) as u32,
        ];
        if self
            .scene
            .objects
            .iter()
            .any(|o| self.scene.scene.parent_id(o.id) == Some(prototype))
        {
            return self.spawn_tree_at(prototype, at);
        }
        let mut offset = 0.;
        let (key, id) = self.pool.spawn_with(
            &mut self.app.world,
            self.layer,
            self.scene,
            self.modules.registry(),
            (prototype, at),
            |world, layer, map, key, id| {
                let point = map
                    .objects
                    .iter()
                    .find(|p| p.id == key)
                    .ok_or_else(|| invalid("Object not found"))?;
                let basis = map
                    .transform3d(key)?
                    .map_or_else(|| map.point_basis(point), |pose| pose.matrix());
                offset = pivot(map, key);
                let pose = LocalTransform(basis.then(LocalTransform::at(0., offset, 0.).0));
                let scripted = (self.scripted)(world, id);
                configure_actor(world, map, id, key, pose, false, scripted)?;
                activate_actor(
                    self.modules,
                    world,
                    id,
                    key,
                    crate::components::Activation::Spawn,
                )?;
                configure_joint(world, layer, id)
            },
        )?;
        if self.ready && self.app.world.has::<Appearance>(id) {
            self.systems.pending_ready.push(Ready(id, key));
        }
        self.pivots.insert(key, offset);
        if let Some(s) = self.app.world.resource_mut::<SessionStats>() {
            s.spawned = s.spawned.saturating_add(1);
        }
        crate::combat::initialize(&mut self.app.world);
        self.app.propagate();
        Ok(key)
    }
    pub fn retire(&mut self, id: u32) -> io::Result<u32> {
        self.app.ensure_committed().map_err(io::Error::other)?;
        let owner = self
            .layer
            .entity(id)
            .and_then(|e| self.app.world.get::<Ownership>(e))
            .map(|link| link.owner);
        let prototype = self.retire_placement(id)?;
        if let Some(owner) = owner.and_then(|id| self.layer.entity(id))
            && let Some(spawner) = self.app.world.get_mut::<TreeSpawner>(owner)
        {
            spawner.forget(id);
        }
        Ok(prototype)
    }
    fn retire_placement(&mut self, id: u32) -> io::Result<u32> {
        // Avoid leaving orphaned ownership links in saves. Children can be retired first.
        if self.app.world.query::<Ownership>().next().is_some() {
            let keys = self.scene.subtree_ids(id)?;
            if self
                .app
                .world
                .query::<Ownership>()
                .any(|(_, o)| keys.contains(&o.owner))
            {
                return Err(invalid("Recycle summoned trees before their owner"));
            }
        }
        if self.scene.scene.parent_id(id).is_some() {
            return Err(invalid("Recycle the root of the spawned hierarchy"));
        }
        self.discard_tree(id)
    }
    pub fn recycle_tree(&mut self, handle: TreeHandle) -> io::Result<u32> {
        resolve_tree(&self.app.world, self.layer, handle)
            .ok_or_else(|| invalid("Stale tree handle"))?;
        self.retire(
            handle
                .root
                .id()
                .ok_or_else(|| invalid("Missing tree root"))?,
        )
    }
    pub fn spawned_tree(&self, owner: u32) -> Option<u32> {
        spawned_trees(&self.app.world, owner).first()?.root.id()
    }
    fn check_owner_chain(&self, mut key: u32, prototype: u32) -> io::Result<()> {
        for _ in 0..MAX_DEPTH {
            while let Some(parent) = self.scene.scene.parent_id(key) {
                key = parent;
            }
            if key == prototype
                || super::prototype(&self.app.world, self.layer, key) == Some(prototype)
            {
                return Err(invalid("Recursive hierarchy spawn"));
            }
            let e = self
                .layer
                .entity(key)
                .ok_or_else(|| invalid("Unknown spawner"))?;
            let Some(link) = self.app.world.get::<Ownership>(e) else {
                return Ok(());
            };
            key = link.owner;
        }
        Err(invalid("Spawn ownership depth exceeded"))
    }
    pub fn flush_tree_commands(&mut self) -> io::Result<()> {
        self.app.ensure_committed().map_err(io::Error::other)?;
        let mut requests = vec![];
        for (_, spawner, point) in self.app.world.join_mut::<TreeSpawner, Placement>() {
            if !spawner.pending.is_empty() {
                requests.push((
                    point.id,
                    spawner.prototype,
                    std::mem::take(&mut spawner.pending),
                ));
            }
        }
        requests.sort_by_key(|r| r.0);
        for (owner, prototype, queue) in requests {
            if self.layer.entity(owner).is_none() {
                continue;
            }
            let mut pending = queue.into_iter().peekable();
            while let Some(request) = pending.next() {
                match request {
                    Request::Create(at) => {
                        let root = prototype
                            .id()
                            .ok_or_else(|| invalid("Select a hierarchy prototype"))?;
                        self.check_owner_chain(owner, root)?;
                        let mut positions = vec![at];
                        while let Some(Request::Create(at)) =
                            pending.next_if(|r| matches!(r, Request::Create(_)))
                        {
                            positions.push(at);
                        }
                        self.spawn_wave(root, &positions, Some(owner))?;
                    }
                    Request::Recycle(key) => {
                        let mut live = spawned_trees(&self.app.world, owner);
                        let mut ids = Vec::new();
                        let mut select = |key: Option<EntityRef>| {
                            if let Some(index) =
                                live.iter().position(|h| key.is_none_or(|k| h.root == k))
                            {
                                ids.push(live.remove(index));
                            }
                        };
                        select(key);
                        while let Some(Request::Recycle(key)) =
                            pending.next_if(|r| matches!(r, Request::Recycle(_)))
                        {
                            select(key);
                        }
                        self.recycle_trees(&ids)?;
                    }
                }
            }
        }
        Ok(())
    }
    /// Spawn an authored hierarchy at map coordinates. Only committed copies
    /// receive ready events. Failed initialization leaves the map unchanged.
    pub fn spawn_tree_at(&mut self, prototype: u32, at: [u32; 2]) -> io::Result<u32> {
        self.spawn_trees_at(prototype, &[at])?
            .first()
            .copied()
            .ok_or_else(|| invalid("Empty spawn result"))
    }
    pub fn spawn_trees_at(
        &mut self,
        prototype: u32,
        positions: &[[u32; 2]],
    ) -> io::Result<Vec<u32>> {
        self.spawn_wave(prototype, positions, None)
    }
    fn spawn_wave(
        &mut self,
        prototype: u32,
        positions: &[[u32; 2]],
        owner: Option<u32>,
    ) -> io::Result<Vec<u32>> {
        self.app.ensure_committed().map_err(io::Error::other)?;
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let mut roots = Vec::new();
        let mut pivots = BTreeMap::new();
        let created = self.pool.spawn_hierarchies(
            &mut self.app.world,
            self.layer,
            self.scene,
            self.modules.registry(),
            prototype,
            positions,
            |world, layer, map, rows, stride| {
                let poses = map.scene_matrices(|key| pivot(map, key))?;
                for &(key, e) in rows {
                    if let Some(s) = world.get::<TreeSpawner>(e)
                        && let Some(target) = s.prototype.id()
                        && layer.entity(target).is_none_or(|t| world.has::<Spawned>(t))
                    {
                        return Err(invalid(
                            "Nested spawners must reference an external authored prototype",
                        ));
                    }
                    pivots.insert(key, pivot(map, key));
                    let scripted = (self.scripted)(world, e);
                    configure_actor(world, map, e, key, poses.local(key)?, false, scripted)?;
                    activate_actor(
                        self.modules,
                        world,
                        e,
                        key,
                        crate::components::Activation::Spawn,
                    )?;
                    world
                        .insert(e, GlobalTransform::stationary(poses.world(key)?))
                        .map_err(|_| invalid("Cannot initialize tree transform"))?;
                }
                for &(_, e) in rows {
                    configure_joint(world, layer, e)?;
                }
                for tree in rows.chunks_exact(stride) {
                    roots.push(tree[0].0);
                    if let Some(owner) = owner {
                        world
                            .insert(tree[0].1, Ownership { owner })
                            .map_err(|_| invalid("Cannot initialize tree owner"))?;
                    }
                }
                Ok(())
            },
        )?;
        if let Some(entity) = owner.and_then(|id| self.layer.entity(id))
            && let Some(s) = self.app.world.get_mut::<TreeSpawner>(entity)
        {
            s.live.extend(roots.iter().copied().map(EntityRef::new));
        }
        self.pivots.extend(pivots);
        if self.ready {
            for &(key, e) in &created {
                if self.app.world.has::<Appearance>(e) {
                    self.systems.pending_ready.push(Ready(e, key));
                }
            }
        }
        if let Some(stats) = self.app.world.resource_mut::<SessionStats>() {
            stats.spawned = stats.spawned.saturating_add(created.len() as u64);
        }
        crate::combat::initialize(&mut self.app.world);
        self.app.propagate();
        Ok(roots)
    }

    pub fn recycle_trees(&mut self, handles: &[TreeHandle]) -> io::Result<()> {
        let ids = handles
            .iter()
            .map(|&h| {
                resolve_tree(&self.app.world, self.layer, h)
                    .and_then(|_| h.root.id())
                    .ok_or_else(|| invalid("Stale tree handle"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.retire_trees(&ids)
    }
    pub fn retire_trees(&mut self, keys: &[u32]) -> io::Result<()> {
        self.app.ensure_committed().map_err(io::Error::other)?;
        if keys.is_empty() {
            return Ok(());
        }
        let roots = keys
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let mut links = vec![];
        for (_, link, row) in self.app.world.join::<Ownership, Placement>() {
            if roots.contains(&row.id) {
                links.push((link.owner, row.id));
            } else {
                let mut root = link.owner;
                while let Some(parent) = self.scene.scene.parent_id(root) {
                    root = parent;
                }
                if roots.contains(&root) {
                    return Err(invalid("Recycle summoned trees before their owner"));
                }
            }
        }
        self.discard_roots(keys)?;
        for (owner, id) in links {
            if let Some(e) = self.layer.entity(owner)
                && let Some(s) = self.app.world.get_mut::<TreeSpawner>(e)
            {
                s.forget(id);
            }
        }
        Ok(())
    }
    fn discard_tree(&mut self, key: u32) -> io::Result<u32> {
        self.discard_roots(&[key])
    }
    fn discard_roots(&mut self, keys: &[u32]) -> io::Result<u32> {
        let removed = self.pool.retire_with(
            &mut self.app.world,
            self.layer,
            self.scene,
            self.modules.registry(),
            keys,
            |w, e| self.modules.components().retire(w, e),
        )?;
        for &(id, _) in &removed {
            self.pivots.remove(&id);
            self.systems.time.clocks.remove(&id);
            if let Some(f) = self.retired.as_mut() {
                f(id);
            }
        }
        self.systems
            .pending_ready
            .retain(|ready| self.app.world.contains(ready.0));
        if let Some(stats) = self.app.world.resource_mut::<SessionStats>() {
            stats.retired = stats.retired.saturating_add(removed.len() as u64);
        }
        Ok(removed[0].1)
    }
}
