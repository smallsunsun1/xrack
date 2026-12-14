//! Explicit save-game data. A row key is local to this snapshot. TypeId,
//! allocation slots and process-local world identifiers are never encoded.
use super::{Entity, World};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct RowId(pub usize);

/// The application owns the row schema and its versioning. Only values that
/// the projection explicitly selects are retained. Store resources separately.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Snapshot<T> {
    pub rows: Vec<T>,
}

impl World {
    /// Project every live entity in creation order. Use the second argument
    /// to convert references, including forward references and cycles.
    pub fn snapshot<T>(
        &self,
        mut project: impl FnMut(Entity, &dyn Fn(Entity) -> Option<RowId>) -> T,
    ) -> Snapshot<T> {
        let ids: HashMap<_, _> = self
            .entities()
            .enumerate()
            .map(|(i, e)| (e, RowId(i)))
            .collect();
        let resolve = |e| ids.get(&e).copied();
        Snapshot {
            rows: self.entities().map(|e| project(e, &resolve)).collect(),
        }
    }
}

impl<T> Snapshot<T> {
    /// Allocate all destination handles before filling components. A failed
    /// decoder drops the partial world and leaves the running one intact.
    pub fn restore<E>(
        &self,
        mut fill: impl FnMut(&mut World, Entity, &T, &dyn Fn(RowId) -> Option<Entity>) -> Result<(), E>,
    ) -> Result<World, E> {
        let mut world = World::new();
        let entities: Vec<_> = self.rows.iter().map(|_| world.spawn(())).collect();
        let resolve = |key: RowId| entities.get(key.0).copied();
        for (&entity, row) in entities.iter().zip(&self.rows) {
            fill(&mut world, entity, row, &resolve)?;
        }
        Ok(world)
    }
}
