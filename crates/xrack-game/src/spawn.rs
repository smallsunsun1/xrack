//! Runtime instance pool. Recycle storage, never the public identity.
//! Every checkout receives both a fresh placement ID and an ECS generation.
use crate::map::{ObjectLayer, Placement, WorldMap};
use std::io;
use xrack_ecs::{Component, ComponentData, Entity, Reflect, Registry, World};

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spawned {
    pub prototype: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnEvent {
    Created { key: u32, entity: Entity },
    Retired { key: u32, entity: Entity },
}

pub struct SpawnPool {
    capacity: usize,
    free: Vec<Placement>,
    reused: u64,
}
impl SpawnPool {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            free: Vec::new(),
            reused: 0,
        }
    }
    pub fn cached(&self) -> usize {
        self.free.len()
    }
    pub fn reused(&self) -> u64 {
        self.reused
    }
    /// Copy reflected configuration only. Runtime health, counters and
    /// pending inputs are initialized by the host on the new entity.
    pub fn spawn(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        prototype: u32,
        at: [u32; 2],
    ) -> io::Result<(u32, Entity)> {
        self.spawn_with(
            world,
            layer,
            map,
            registry,
            (prototype, at),
            |_, _, _, _, _| Ok(()),
        )
    }
    /// Run the same admission checks as a batch before publishing the new
    /// identity, map and Created event. A rejected checkout consumes no ID.
    pub fn spawn_with(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        (prototype, at): (u32, [u32; 2]),
        initialize: impl FnOnce(&mut World, &ObjectLayer, &WorldMap, u32, Entity) -> io::Result<()>,
    ) -> io::Result<(u32, Entity)> {
        if world.query::<Spawned>().count() >= self.capacity {
            return Err(io::Error::other("spawn pool capacity reached"));
        }
        let origin = layer
            .entity(prototype)
            .filter(|id| world.contains(*id) && !world.has::<Spawned>(*id))
            .ok_or_else(|| io::Error::other("missing source actor"))?;
        let kind = &world
            .get::<Placement>(origin)
            .ok_or_else(|| io::Error::other("missing placement"))?
            .kind;
        let mut data: ComponentData = registry
            .capture_checked(world, origin)
            .map_err(io::Error::other)?;
        let mut draft = map.clone();
        let key = draft.place(kind, at)?;
        for (name, fields) in &mut data {
            let values = registry
                .inspect_fields(name, Some(fields), None)
                .map_err(io::Error::other)?;
            for (path, p, text) in values.iter() {
                if p.kind == xrack_ecs::FieldKind::Entity
                    && text.parse::<u32>().ok() == Some(prototype)
                    && !p.read_only
                {
                    fields.insert(path.to_owned(), key.to_string());
                }
            }
        }
        // A new actor is a root. Preserve the prototype's world basis and
        // altitude, even when it was a child of a rotated prefab.
        let spatial = if data.contains_key(crate::scene::TRANSFORM) {
            let mut pose = crate::scene::SceneTransform::from_matrix(map.world_pose(prototype)?)?;
            let (w, h, k) = map.scene_units();
            pose.x = (f64::from(at[0]) - w / 2.) / k;
            pose.z = (f64::from(at[1]) - h / 2.) / k;
            data.insert(crate::scene::TRANSFORM.into(), pose.fields()?);
            Some(crate::transform::LocalTransform(pose.matrix()))
        } else {
            None
        };
        draft.set_components(key, data.clone())?;
        draft.validate_references(registry)?;
        let reused = !self.free.is_empty();
        let position = if let Some(mut row) = self.free.pop() {
            row.id = key;
            row.kind.clone_from(kind);
            row.at = at;
            row
        } else {
            Placement {
                id: key,
                kind: kind.clone(),
                at,
            }
        };
        let id = world.spawn((position, Spawned { prototype }));
        layer.ids.insert(key, id);
        let result = (|| {
            registry.apply(world, id, &data).map_err(io::Error::other)?;
            if let Some(local) = spatial {
                world
                    .insert(id, local)
                    .map_err(|_| io::Error::other("Cannot install spawned transform"))?;
            }
            initialize(world, layer, &draft, key, id)
        })();
        if let Err(error) = result {
            layer.ids.remove(&key);
            if reused && let Some(row) = world.remove::<Placement>(id) {
                self.free.push(row);
            }
            world.despawn(id);
            return Err(error);
        }
        if reused {
            self.reused = self.reused.saturating_add(1);
        }
        *map = draft;
        world.send(SpawnEvent::Created { key, entity: id });
        Ok((key, id))
    }
    pub fn retire(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        key: u32,
    ) -> io::Result<()> {
        let id = layer
            .entity(key)
            .filter(|id| world.has::<Spawned>(*id))
            .ok_or_else(|| io::Error::other("only runtime spawns can be retired"))?;
        if !world.children(id).is_empty() {
            return Err(io::Error::other("detach children before retiring"));
        }
        let mut draft = map.clone();
        if !draft.remove(key) {
            return Err(io::Error::other("missing runtime placement"));
        }
        draft.validate_references(registry)?;
        // The authoritative world may have acquired new links since the
        // document was last edited. Reject dangling links before publication.
        for other in world.entities().filter(|&e| e != id) {
            for (name, fields) in registry.capture(world, other) {
                let values = registry
                    .inspect_fields(&name, Some(&fields), None)
                    .map_err(io::Error::other)?;
                if values.iter().any(|(_, p, value)| {
                    p.kind == xrack_ecs::FieldKind::Entity && value.parse::<u32>().ok() == Some(key)
                }) {
                    return Err(io::Error::other(
                        "another live actor still references this object",
                    ));
                }
            }
        }
        if let Some(p) = world.remove::<Placement>(id)
            && self.free.len() < self.capacity
        {
            self.free.push(p);
        }
        world.despawn(id);
        layer.ids.remove(&key);
        *map = draft;
        world.send(SpawnEvent::Retired { key, entity: id });
        Ok(())
    }
}

impl WorldMap {
    /// Parent-first placement IDs, independent of allocation order.
    pub fn subtree_ids(&self, root: u32) -> io::Result<Vec<u32>> {
        let mut rows = self
            .hierarchy()
            .into_iter()
            .skip_while(|&(key, _)| key != root);
        let (_, depth) = rows
            .next()
            .ok_or_else(|| io::Error::other("Missing hierarchy root"))?;
        Ok(std::iter::once(root)
            .chain(rows.take_while(|(_, n)| *n > depth).map(|(key, _)| key))
            .collect())
    }

    /// Duplicate the actual placement overrides, not the prefab defaults.
    /// Allocate every key first, including forward and cyclic field links.
    pub fn copy_hierarchy(
        &mut self,
        prototype: u32,
        at: [u32; 2],
        registry: &Registry,
    ) -> io::Result<Vec<(u32, u32)>> {
        let originals = self.subtree_ids(prototype)?;
        let (draft, pairs) = self.prepare_hierarchies(&originals, &[at], registry)?;
        *self = draft;
        Ok(pairs)
    }

    fn prepare_hierarchies(
        &self,
        originals: &[u32],
        positions: &[[u32; 2]],
        registry: &Registry,
    ) -> io::Result<(Self, Vec<(u32, u32)>)> {
        let Some(&prototype) = originals.first() else {
            return Err(io::Error::other("Empty hierarchy"));
        };
        let points: std::collections::BTreeMap<_, _> =
            self.objects.iter().map(|p| (p.id, p)).collect();
        let initial = points[&prototype].at;
        let mut draft = self.clone();
        let mut pairs = Vec::new();
        for &at in positions {
            let first = pairs.len();
            let mut mapping = std::collections::BTreeMap::new();
            for &source in originals {
                let p = points[&source];
                let shift = |i: usize| {
                    u32::try_from(i64::from(p.at[i]) + i64::from(at[i]) - i64::from(initial[i]))
                        .map_err(|_| io::Error::other("Hierarchy crosses the map edge"))
                };
                let point = if self.transform3d(source)?.is_some() {
                    at
                } else {
                    [shift(0)?, shift(1)?]
                };
                let key = draft.place(&p.kind, point)?;
                mapping.insert(source, key);
                pairs.push((source, key));
                if let Some(name) = self.label(source) {
                    draft.set_label(key, name)?;
                }
            }
            for &(source, key) in &pairs[first..] {
                let parent = self
                    .scene
                    .parent_id(source)
                    .and_then(|p| mapping.get(&p).copied());
                draft.scene.stage_parent(key, parent);
                let mut data = self.scene.components(source).cloned().unwrap_or_default();
                for (component, fields) in &mut data {
                    let values = registry
                        .inspect_fields(component, Some(fields), None)
                        .map_err(io::Error::other)?;
                    for (path, prop, text) in values.iter() {
                        if prop.kind == xrack_ecs::FieldKind::Entity
                            && let Ok(id) = text.parse::<u32>()
                            && let Some(target) = mapping.get(&id)
                        {
                            if prop.read_only {
                                return Err(io::Error::other(
                                    "Cannot rebind a read-only hierarchy link",
                                ));
                            }
                            fields.insert(path.to_owned(), target.to_string());
                        }
                    }
                }
                if source == prototype && data.contains_key(crate::scene::TRANSFORM) {
                    let mut pose =
                        crate::scene::SceneTransform::from_matrix(self.world_pose(source)?)?;
                    let (width, height, scale) = self.scene_units();
                    pose.x = (f64::from(at[0]) - width * 0.5) / scale;
                    pose.z = (f64::from(at[1]) - height * 0.5) / scale;
                    data.insert(crate::scene::TRANSFORM.into(), pose.fields()?);
                }
                draft.scene.assign(key, data);
            }
        }
        draft.sync_anchors()?;
        draft.validate_references(registry)?;
        Ok((draft, pairs))
    }
}

impl SpawnPool {
    /// The host initializes only the new entities. No creation events or map
    /// edits are visible until all components, bodies and joints have succeeded.
    pub fn spawn_hierarchy(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        prototype: u32,
        at: [u32; 2],
        initialize: impl FnOnce(&mut World, &ObjectLayer, &WorldMap, &[(u32, Entity)]) -> io::Result<()>,
    ) -> io::Result<Vec<(u32, Entity)>> {
        self.spawn_hierarchies(
            world,
            layer,
            map,
            registry,
            prototype,
            &[at],
            |w, l, m, rows, _| initialize(w, l, m, rows),
        )
    }

    /// One transaction per wave. Each chunk of `stride` rows begins with a
    /// new root. References are remapped independently inside each chunk.
    pub fn spawn_hierarchies(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        prototype: u32,
        positions: &[[u32; 2]],
        initialize: impl FnOnce(
            &mut World,
            &ObjectLayer,
            &WorldMap,
            &[(u32, Entity)],
            usize,
        ) -> io::Result<()>,
    ) -> io::Result<Vec<(u32, Entity)>> {
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let keys = map.subtree_ids(prototype)?;
        let available = self
            .capacity
            .saturating_sub(world.query::<Spawned>().count());
        if positions.len() > available / keys.len() {
            return Err(io::Error::other("Spawn pool capacity reached"));
        }
        for &key in &keys {
            if layer
                .entity(key)
                .is_none_or(|e| !world.contains(e) || world.has::<Spawned>(e))
            {
                return Err(io::Error::other(
                    "Only an authored hierarchy can be spawned",
                ));
            }
        }
        let (draft, mapping) = map.prepare_hierarchies(&keys, positions, registry)?;
        let mut next = ObjectLayer {
            ids: layer.ids.clone(),
        };
        let mut created = Vec::with_capacity(mapping.len());
        let points = &draft.objects[map.objects.len()..];
        let reused = self.free.len().min(mapping.len());
        for (&(source, key), point) in mapping.iter().zip(points) {
            let placement = if let Some(mut recycled) = self.free.pop() {
                recycled.kind.clone_from(&point.kind);
                recycled.id = key;
                recycled.at = point.at;
                recycled
            } else {
                point.clone()
            };
            let entity = world.spawn((placement, Spawned { prototype: source }));
            next.ids.insert(key, entity);
            created.push((key, entity));
        }
        let result = (|| {
            for &(key, entity) in &created {
                if let Some(data) = draft.scene.components(key) {
                    registry
                        .apply(world, entity, data)
                        .map_err(io::Error::other)?;
                }
                if let Some(parent) = draft.scene.parent_id(key) {
                    world
                        .set_parent(entity, next.entity(parent))
                        .map_err(io::Error::other)?;
                }
            }
            initialize(world, &next, &draft, &created, keys.len())
        })();
        if let Err(e) = result {
            for (index, &(_, entity)) in created.iter().enumerate().rev() {
                if index < reused {
                    let placement = world
                        .remove::<Placement>(entity)
                        .unwrap_or_else(|| points[index].clone());
                    self.free.push(placement);
                }
                world.despawn(entity);
            }
            return Err(e);
        }
        self.reused = self.reused.saturating_add(reused as u64);
        *map = draft;
        *layer = next;
        for &(key, entity) in &created {
            world.send(SpawnEvent::Created { key, entity });
        }
        Ok(created)
    }

    /// Retire children first. Links wholly within the group may form cycles.
    pub fn retire_hierarchy(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        root: u32,
    ) -> io::Result<Vec<(u32, u32)>> {
        self.retire_hierarchies(world, layer, map, registry, &[root])
    }

    /// Validate the union before removal. Cross-references between roots in
    /// this transaction are fine. A remaining reference aborts the whole batch.
    pub fn retire_hierarchies(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        roots: &[u32],
    ) -> io::Result<Vec<(u32, u32)>> {
        self.retire_with(world, layer, map, registry, roots, |_, _| {})
    }

    pub fn retire_with(
        &mut self,
        world: &mut World,
        layer: &mut ObjectLayer,
        map: &mut WorldMap,
        registry: &Registry,
        roots: &[u32],
        mut retire: impl FnMut(&World, Entity),
    ) -> io::Result<Vec<(u32, u32)>> {
        use std::collections::{BTreeMap, BTreeSet};
        if roots.is_empty() {
            return Ok(Vec::new());
        }
        let mut trees = BTreeMap::new();
        for &root in roots {
            if trees.insert(root, Vec::new()).is_some() || map.scene.parent_id(root).is_some() {
                return Err(io::Error::other("Expected distinct hierarchy roots"));
            }
        }
        let mut owner = None;
        for (key, depth) in map.hierarchy() {
            if depth == 0 {
                owner = trees.contains_key(&key).then_some(key);
            }
            if let Some(tree) = owner.and_then(|k| trees.get_mut(&k)) {
                tree.push(key);
            }
        }
        let mut keys = Vec::new();
        // Reversed below to visit children before parents in request order.
        for root in roots.iter().rev() {
            let group = &trees[root];
            if group.is_empty() {
                return Err(io::Error::other("Missing hierarchy root"));
            }
            keys.extend_from_slice(group);
        }
        let retiring: BTreeSet<_> = keys.iter().copied().collect();
        let mut rows = Vec::new();
        let mut draft = map.clone();
        for &key in keys.iter().rev() {
            let entity = layer
                .entity(key)
                .ok_or_else(|| io::Error::other("Missing spawned object"))?;
            let spawn = world
                .get::<Spawned>(entity)
                .ok_or_else(|| io::Error::other("Only runtime spawns can be retired"))?;
            if world.children(entity).iter().any(|e| {
                !world
                    .get::<Placement>(*e)
                    .is_some_and(|p| retiring.contains(&p.id))
            }) || world.parent(entity)
                != map.scene.parent_id(key).and_then(|id| layer.entity(id))
                || !draft.remove(key)
            {
                return Err(io::Error::other("Spawned hierarchy changed"));
            }
            rows.push((key, entity, spawn.prototype));
        }
        draft.validate_references(registry)?;
        let entities = rows.iter().map(|r| r.1).collect::<BTreeSet<_>>();
        for other in world.entities().filter(|e| !entities.contains(e)) {
            for (name, fields) in registry
                .capture_checked(world, other)
                .map_err(io::Error::other)?
            {
                let values = registry
                    .inspect_fields(&name, Some(&fields), None)
                    .map_err(io::Error::other)?;
                if values.iter().any(|(_, p, v)| {
                    p.kind == xrack_ecs::FieldKind::Entity
                        && v.parse::<u32>().is_ok_and(|id| retiring.contains(&id))
                }) {
                    return Err(io::Error::other(
                        "Another live actor still references this hierarchy",
                    ));
                }
            }
        }
        *map = draft;
        for &(key, entity, _) in &rows {
            retire(world, entity);
            if let Some(row) = world.remove::<Placement>(entity)
                && self.free.len() < self.capacity
            {
                self.free.push(row);
            }
            world.despawn(entity);
            layer.ids.remove(&key);
            world.send(SpawnEvent::Retired { key, entity });
        }
        Ok(rows
            .into_iter()
            .rev()
            .map(|(key, _, source)| (key, source))
            .collect())
    }
}

#[test]
fn hierarchy_transactions_remap_links_and_rollback_late_failures() -> io::Result<()> {
    use xrack_ecs::{EntityRef, Inspection};
    #[derive(Clone, Default, Component, Reflect)]
    struct Link {
        target: EntityRef,
    }
    let mut registry = Registry::default();
    registry
        .register::<Link>("Link")
        .map_err(io::Error::other)?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let a = map.place("door", [300, 400])?;
    let b = map.place("sensor", [310, 400])?;
    map.reparent(b, Some(a))?;
    for (id, target) in [(a, b), (b, a)] {
        let values = Inspection::collect(&Link {
            target: EntityRef::new(target),
        })
        .stored;
        map.set_components(id, [("Link".into(), values)].into())?;
    }
    let mut pool = SpawnPool::new(3);
    let (mut world, mut layer) = map.instantiate_world(&registry)?;
    let original = map.clone();
    let before = world.entities().count();
    assert!(
        pool.spawn_hierarchy(
            &mut world,
            &mut layer,
            &mut map,
            &registry,
            a,
            [1200, 500],
            |_, _, _, _| Err(io::Error::other("Late joint failure"))
        )
        .is_err()
    );
    assert_eq!(map, original);
    assert_eq!(before, world.entities().count());
    assert!(world.current_events::<SpawnEvent>().is_empty());
    let copies = pool.spawn_hierarchy(
        &mut world,
        &mut layer,
        &mut map,
        &registry,
        a,
        [1200, 500],
        |_, _, _, _| Ok(()),
    )?;
    let [(root, root_e), (part, part_e)] = copies[..] else {
        panic!("missing child")
    };
    assert_eq!(world.parent(part_e), Some(root_e));
    assert_eq!(world.get::<Link>(root_e).unwrap().target.id(), Some(part));
    assert_eq!(world.get::<Link>(part_e).unwrap().target.id(), Some(root));
    assert_eq!(world.get::<Placement>(part_e).unwrap().at, [1210, 500]);
    assert!(
        pool.spawn_hierarchy(
            &mut world,
            &mut layer,
            &mut map,
            &registry,
            a,
            [1400, 500],
            |_, _, _, _| Ok(())
        )
        .is_err()
    );
    let observer = world.spawn((Link {
        target: EntityRef::new(part),
    },));
    assert!(
        pool.retire_hierarchy(&mut world, &mut layer, &mut map, &registry, root)
            .is_err()
    );
    assert!(world.contains(root_e) && world.contains(part_e));
    world.despawn(observer);
    pool.retire_hierarchy(&mut world, &mut layer, &mut map, &registry, root)?;
    assert!(!world.contains(root_e) && !world.contains(part_e));
    assert_eq!(world.entities().count(), before);
    assert_eq!((pool.cached(), pool.reused()), (2, 0));
    let retired = map.clone();
    let failed = pool.spawn_hierarchy(
        &mut world,
        &mut layer,
        &mut map,
        &registry,
        a,
        [1600, 500],
        |_, _, _, _| Err(io::Error::other("Injected initialization failure")),
    );
    assert!(failed.is_err());
    assert_eq!(map, retired);
    assert_eq!(world.entities().count(), before);
    assert_eq!((pool.cached(), pool.reused()), (2, 0));
    let again = pool.spawn_hierarchy(
        &mut world,
        &mut layer,
        &mut map,
        &registry,
        a,
        [1800, 500],
        |_, _, _, _| Ok(()),
    )?;
    assert_eq!((pool.cached(), pool.reused()), (0, 2));
    assert_ne!(again[0].0, root);
    assert_ne!(again[1].0, part);
    assert!(!world.contains(root_e) && !world.contains(part_e));
    assert_eq!(world.get::<Placement>(again[1].1).unwrap().at, [1810, 500]);
    assert_eq!(
        world.get::<Link>(again[0].1).unwrap().target.id(),
        Some(again[1].0)
    );
    assert_eq!(world.parent(again[1].1), Some(again[0].1));
    Ok(())
}
