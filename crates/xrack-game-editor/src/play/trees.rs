//! Hierarchy checkout for Play, including commands issued from ordinary XRack
//! callbacks. Requests are resolved in placement order after all scripts ran.
use super::*;

#[derive(Clone, Default, Reflect, Component)]
pub struct TreeSpawner {
    /// Only this authored root may be spawned. Each spawner owns one live tree.
    pub prototype: EntityRef,
    #[inspect(skip)]
    pending: Option<Request>,
}

impl TreeSpawner {
    pub fn new(prototype: u32) -> Self {
        Self {
            prototype: EntityRef::new(prototype),
            pending: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Request {
    Create([u32; 2]),
    Recycle,
}

#[derive(Clone, Default, Reflect, Component)]
pub(super) struct Ownership {
    owner: u32,
}

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    r.register::<TreeSpawner>("TreeSpawner")?;
    r.register_method::<TreeSpawner, (i64, i64), ()>(
        "TreeSpawner",
        "spawn-tree",
        &["x", "y"],
        |s, (x, y)| {
            if s.prototype.id().is_none() || s.pending.is_some() {
                return Err(EditError::InvalidValue);
            }
            let x = u32::try_from(x).map_err(|_| EditError::InvalidValue)?;
            let y = u32::try_from(y).map_err(|_| EditError::InvalidValue)?;
            s.pending = Some(Request::Create([x, y]));
            Ok(())
        },
    )?;
    r.register_method::<TreeSpawner, (), ()>("TreeSpawner", "recycle-tree", &[], |s, ()| {
        if s.pending.is_some() {
            return Err(EditError::InvalidValue);
        }
        s.pending = Some(Request::Recycle);
        Ok(())
    })
}

impl Session {
    pub fn spawned_tree(&self, owner: u32) -> Option<u32> {
        self.runtime
            .app
            .world
            .join::<Ownership, Placement>()
            .find_map(|(_, o, p)| (o.owner == owner).then_some(p.id))
    }
    pub(super) fn flush_tree_commands(&mut self) -> io::Result<()> {
        let mut requests = vec![];
        for (_, spawner, point) in self.runtime.app.world.join_mut::<TreeSpawner, Placement>() {
            if let Some(request) = spawner.pending.take() {
                requests.push((point.id, spawner.prototype, request));
            }
        }
        requests.sort_by_key(|r| r.0);
        for (owner, prototype, request) in requests {
            if self.entity(owner).is_none() {
                continue;
            }
            let existing = self.spawned_tree(owner);
            match request {
                Request::Create(at) if existing.is_none() => {
                    let root = prototype
                        .id()
                        .ok_or_else(|| invalid("Select a hierarchy prototype"))?;
                    self.spawn_tree_owned(root, at, Some(owner))?;
                }
                Request::Recycle => {
                    if let Some(id) = existing {
                        self.retire(id)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    /// Spawn an authored hierarchy at map coordinates. Only committed copies
    /// receive ready events. Failed initialization leaves the map unchanged.
    pub fn spawn_tree_at(&mut self, prototype: u32, at: [u32; 2]) -> io::Result<u32> {
        self.spawn_tree_owned(prototype, at, None)
    }
    fn spawn_tree_owned(
        &mut self,
        prototype: u32,
        at: [u32; 2],
        owner: Option<u32>,
    ) -> io::Result<u32> {
        let mut pivots = BTreeMap::new();
        let created = self.pool.spawn_hierarchy(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
            prototype,
            at,
            |world, layer, map, rows| {
                let poses = map.scene_matrices(|key| pivot(map, key))?;
                for &(key, e) in rows {
                    if world.has::<TreeSpawner>(e) {
                        return Err(invalid("A spawned tree cannot own a spawner"));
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
                if let Some(owner) = owner {
                    world
                        .insert(rows[0].1, Ownership { owner })
                        .map_err(|_| invalid("Cannot initialize tree owner"))?;
                }
                Ok(())
            },
        )?;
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
        Ok(created[0].0)
    }
    pub(super) fn discard_tree(&mut self, key: u32) -> io::Result<u32> {
        let removed = self.pool.retire_hierarchy(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
            key,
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
