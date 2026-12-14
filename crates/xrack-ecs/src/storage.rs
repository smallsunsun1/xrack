use super::{Component, ComponentInfo, Entity};
use std::any::Any;

pub(crate) trait Erased: Any + Send + Sync {
    fn erase(&mut self, id: Entity);
    fn info(&self, id: Entity) -> Option<ComponentInfo>;
}

// Sparse slot -> packed index. Always compare the complete handle on lookup,
// including the world and generation, even for read-only secondary joins.
pub(crate) struct Column<T> {
    sparse: Vec<usize>,
    pub ids: Vec<Entity>,
    pub data: Vec<T>,
    pub added: Vec<u64>,
    pub changed: Vec<u64>,
}

impl<T> Default for Column<T> {
    fn default() -> Self {
        Self {
            sparse: vec![],
            ids: vec![],
            data: vec![],
            added: vec![],
            changed: vec![],
        }
    }
}

impl<T> Column<T> {
    pub fn index(&self, id: Entity) -> Option<usize> {
        let i = *self.sparse.get(id.slot)?;
        (self.ids.get(i) == Some(&id)).then_some(i)
    }
    pub fn get(&self, id: Entity) -> Option<&T> {
        self.index(id).map(|i| &self.data[i])
    }
    pub fn get_mut(&mut self, id: Entity, revision: u64) -> Option<&mut T> {
        let i = self.index(id)?;
        self.changed[i] = revision;
        Some(&mut self.data[i])
    }
    pub fn insert(&mut self, id: Entity, value: T, revision: u64) -> Option<T> {
        if let Some(previous) = self.get_mut(id, revision) {
            return Some(std::mem::replace(previous, value));
        }
        if id.slot >= self.sparse.len() {
            self.sparse.resize(id.slot + 1, usize::MAX);
        }
        self.sparse[id.slot] = self.ids.len();
        self.ids.push(id);
        self.data.push(value);
        self.added.push(revision);
        self.changed.push(revision);
        None
    }
    pub fn remove(&mut self, id: Entity) -> Option<T> {
        let i = self.index(id)?;
        self.sparse[id.slot] = usize::MAX;
        self.ids.swap_remove(i);
        self.added.swap_remove(i);
        self.changed.swap_remove(i);
        if let Some(next) = self.ids.get(i) {
            self.sparse[next.slot] = i;
        }
        Some(self.data.swap_remove(i))
    }
    pub fn iter(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.ids.iter().copied().zip(&self.data)
    }
    pub fn rows_mut(&mut self) -> impl Iterator<Item = (Entity, (&mut T, &mut u64))> {
        self.ids
            .iter()
            .copied()
            .zip(self.data.iter_mut().zip(&mut self.changed))
    }
}

impl<T: Component> Erased for Column<T> {
    fn erase(&mut self, id: Entity) {
        self.remove(id);
    }
    fn info(&self, id: Entity) -> Option<ComponentInfo> {
        self.index(id).map(|_| ComponentInfo::of::<T>())
    }
}
