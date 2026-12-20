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
        let position = if let Some(mut row) = self.free.pop() {
            row.id = key;
            row.kind.clone_from(kind);
            row.at = at;
            self.reused += 1;
            row
        } else {
            Placement {
                id: key,
                kind: kind.clone(),
                at,
            }
        };
        let id = world.spawn((position, Spawned { prototype }));
        if let Err(error) = registry.apply(world, id, &data) {
            world.despawn(id);
            return Err(io::Error::other(error));
        }
        if let Some(local) = spatial
            && world.insert(id, local).is_err()
        {
            world.despawn(id);
            return Err(io::Error::other("Cannot install spawned transform"));
        }
        layer.ids.insert(key, id);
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
