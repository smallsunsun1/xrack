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

/// A full hierarchy checkpoint. Parent IDs are row indices, independent of
/// insertion order, reusable slots and the source world's identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSnapshot<T> {
    pub rows: Vec<(Option<RowId>, T)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreError<E> {
    MissingParent(RowId),
    Hierarchy(super::HierarchyError),
    Decode(E),
}
impl<E: std::fmt::Display> std::fmt::Display for RestoreError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingParent(row) => write!(f, "unknown parent row {}", row.0),
            Self::Hierarchy(error) => error.fmt(f),
            Self::Decode(error) => error.fmt(f),
        }
    }
}
impl<E: std::error::Error> std::error::Error for RestoreError<E> {}

impl World {
    pub fn snapshot_tree<T>(
        &self,
        mut project: impl FnMut(Entity, &dyn Fn(Entity) -> Option<RowId>) -> T,
    ) -> TreeSnapshot<T> {
        let snapshot = self.snapshot(|id, key| (self.parent(id).and_then(key), project(id, key)));
        TreeSnapshot {
            rows: snapshot.rows,
        }
    }
}

impl<T> TreeSnapshot<T> {
    /// Build and validate the entire hierarchy before calling any decoder.
    pub fn restore<E>(
        &self,
        mut fill: impl FnMut(&mut World, Entity, &T, &dyn Fn(RowId) -> Option<Entity>) -> Result<(), E>,
    ) -> Result<World, RestoreError<E>> {
        let mut world = World::new();
        let ids: Vec<_> = self.rows.iter().map(|_| world.spawn(())).collect();
        let resolve = |row: RowId| ids.get(row.0).copied();
        let mut links = Vec::new();
        for (&id, (parent, _)) in ids.iter().zip(&self.rows) {
            if let Some(key) = *parent {
                let entity = resolve(key).ok_or(RestoreError::MissingParent(key))?;
                links.push((id, Some(entity)));
            }
        }
        world.set_parents(links).map_err(RestoreError::Hierarchy)?;
        for (&id, (_, row)) in ids.iter().zip(&self.rows) {
            fill(&mut world, id, row, &resolve).map_err(RestoreError::Decode)?;
        }
        Ok(world)
    }
}
