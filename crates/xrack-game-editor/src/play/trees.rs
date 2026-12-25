//! Hierarchy checkout for Play, including commands issued from ordinary XRack
//! callbacks. Requests are resolved in placement order after all scripts ran.
use super::*;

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
    r.register::<TreeSpawner>("TreeSpawner")?;
    r.register_method::<TreeSpawner, (i64, i64), ()>(
        "TreeSpawner",
        "spawn-tree",
        &["x", "y"],
        |s, (x, y)| {
            if s.prototype.id().is_none() {
                return Err(EditError::InvalidValue);
            }
            let at = [
                u32::try_from(x).map_err(|_| EditError::InvalidValue)?,
                u32::try_from(y).map_err(|_| EditError::InvalidValue)?,
            ];
            s.enqueue(Request::Create(at))
        },
    )?;
    r.register_method::<TreeSpawner, (), ()>("TreeSpawner", "recycle-tree", &[], |s, ()| {
        s.enqueue(Request::Recycle(None))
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
        |s, (key,)| {
            if !s.live.contains(&key) {
                return Err(EditError::InvalidValue);
            }
            s.enqueue(Request::Recycle(Some(key)))
        },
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
impl Session {
    pub fn spawned_trees(&self, owner: u32) -> Vec<TreeHandle> {
        let mut live = self
            .runtime
            .app
            .world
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
    pub fn resolve_tree(&self, handle: TreeHandle) -> Option<xrack_ecs::Entity> {
        let entity = self.entity(handle.root.id()?)?;
        let owner = self.runtime.app.world.get::<Ownership>(entity)?.owner;
        (owner == handle.owner.id()?).then_some(entity)
    }
    pub fn recycle_tree(&mut self, handle: TreeHandle) -> io::Result<u32> {
        self.resolve_tree(handle)
            .ok_or_else(|| invalid("Stale tree handle"))?;
        self.retire(
            handle
                .root
                .id()
                .ok_or_else(|| invalid("Missing tree root"))?,
        )
    }
    pub fn spawned_tree(&self, owner: u32) -> Option<u32> {
        self.spawned_trees(owner).first()?.root.id()
    }
    fn check_owner_chain(&self, mut key: u32, prototype: u32) -> io::Result<()> {
        for _ in 0..MAX_DEPTH {
            while let Some(parent) = self.scene.scene.parent_id(key) {
                key = parent;
            }
            if key == prototype || self.prototype(key) == Some(prototype) {
                return Err(invalid("Recursive hierarchy spawn"));
            }
            let e = self.entity(key).ok_or_else(|| invalid("Unknown spawner"))?;
            let Some(link) = self.runtime.app.world.get::<Ownership>(e) else {
                return Ok(());
            };
            key = link.owner;
        }
        Err(invalid("Spawn ownership depth exceeded"))
    }
    pub(super) fn flush_tree_commands(&mut self) -> io::Result<()> {
        let mut requests = vec![];
        for (_, spawner, point) in self.runtime.app.world.join_mut::<TreeSpawner, Placement>() {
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
            if self.entity(owner).is_none() {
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
                        let mut live = self.spawned_trees(owner);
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
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let mut roots = Vec::new();
        let mut pivots = BTreeMap::new();
        let created = self.pool.spawn_hierarchies(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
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
                    configure_actor(world, map, e, key, poses.local(key)?, false)?;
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
        if let Some(entity) = owner.and_then(|id| self.entity(id))
            && let Some(s) = self.runtime.app.world.get_mut::<TreeSpawner>(entity)
        {
            s.live.extend(roots.iter().copied().map(EntityRef::new));
        }
        self.pivots.extend(pivots);
        if self.actors.listens("ready") {
            for &(key, e) in &created {
                if self.runtime.app.world.has::<Appearance>(e) {
                    self.pending_ready.push(Ready(e, key));
                }
            }
        }
        if let Some(stats) = self.runtime.app.world.resource_mut::<SessionStats>() {
            stats.spawned = stats.spawned.saturating_add(created.len() as u64);
        }
        xrack_game::combat::initialize(&mut self.runtime.app.world);
        self.runtime.app.propagate();
        Ok(roots)
    }

    pub fn recycle_trees(&mut self, handles: &[TreeHandle]) -> io::Result<()> {
        let ids = handles
            .iter()
            .map(|&h| {
                self.resolve_tree(h)
                    .and_then(|_| h.root.id())
                    .ok_or_else(|| invalid("Stale tree handle"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.retire_trees(&ids)
    }
    pub fn retire_trees(&mut self, keys: &[u32]) -> io::Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let roots = keys
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let mut links = vec![];
        for (_, link, row) in self.runtime.app.world.join::<Ownership, Placement>() {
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
            if let Some(e) = self.entity(owner)
                && let Some(s) = self.runtime.app.world.get_mut::<TreeSpawner>(e)
            {
                s.forget(id);
            }
        }
        Ok(())
    }
    pub(super) fn discard_tree(&mut self, key: u32) -> io::Result<u32> {
        self.discard_roots(&[key])
    }
    fn discard_roots(&mut self, keys: &[u32]) -> io::Result<u32> {
        let removed = self.pool.retire_hierarchies(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
            keys,
        )?;
        for &(id, _) in &removed {
            self.pivots.remove(&id);
            #[cfg(not(target_arch = "wasm32"))]
            self.actors.monitor.forget(id);
            self.actors.outputs.remove(&id);
            self.transient_marks.remove(&id);
        }
        self.pending_ready
            .retain(|ready| self.runtime.app.world.contains(ready.0));
        if let Some(stats) = self.runtime.app.world.resource_mut::<SessionStats>() {
            stats.retired = stats.retired.saturating_add(removed.len() as u64);
        }
        Ok(removed[0].1)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn keep_tree(
        &self,
        draft: &WorldMap,
        root: u32,
        prototype: u32,
        at: [u32; 2],
        name: Option<String>,
    ) -> io::Result<(WorldMap, u32)> {
        let mut next = draft.clone();
        let created = next.copy_hierarchy(prototype, at, &self.profile)?;
        let keys = self.scene.subtree_ids(root)?;
        let live = keys
            .iter()
            .filter_map(|&id| self.prototype(id).map(|p| (p, id)))
            .collect::<BTreeMap<_, _>>();
        if keys.len() != created.len() || created.iter().any(|(p, _)| !live.contains_key(p)) {
            return Err(invalid("The prototype hierarchy has changed"));
        }
        let links: BTreeMap<_, _> = created.iter().map(|(p, key)| (live[p], *key)).collect();
        for &(p, key) in &created {
            let entity = self
                .entity(live[&p])
                .ok_or_else(|| invalid("Missing live actor"))?;
            let mut data = self
                .profile
                .capture_checked(&self.runtime.app.world, entity)
                .map_err(io::Error::other)?;
            for (component, fields) in &mut data {
                let rows = self
                    .profile
                    .inspect_fields(component, Some(fields), None)
                    .map_err(io::Error::other)?;
                for (path, prop, text) in rows.iter() {
                    if prop.kind == xrack_ecs::FieldKind::Entity && text != "0" {
                        let id = text.parse::<u32>().map_err(io::Error::other)?;
                        if let Some(target) = links.get(&id) {
                            fields.insert(path.to_owned(), target.to_string());
                        } else if !draft.objects.iter().any(|o| o.id == id) {
                            return Err(invalid("Object still references a runtime-only entity"));
                        }
                    }
                }
            }
            next.set_components(key, data)?;
        }
        next.validate_references(&self.profile)?;
        let key = created[0].1;
        if let Some(name) = name {
            next.capture_hierarchy(name, key, &self.profile)?;
        }
        Ok((next, key))
    }
}
