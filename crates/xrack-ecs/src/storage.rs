use super::{Component, ComponentInfo, Entity};
use std::any::Any;

pub(crate) trait Erased: Any + Send + Sync {
    fn entities(&self) -> &[Entity];
    fn position(&self, id: Entity) -> Option<usize>;
    fn usage(&self) -> crate::ComponentUsage;
    fn recycle(&mut self);
    fn erase(&mut self, id: Entity, revision: u64);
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
    // High water marks let readers skip unrelated simulation work. Empty
    // columns retain membership so removing the last row stays observable.
    pub membership: u64,
    pub last_write: u64,
}

impl<T> Default for Column<T> {
    fn default() -> Self {
        Self {
            sparse: vec![],
            ids: vec![],
            data: vec![],
            added: vec![],
            changed: vec![],
            membership: 0,
            last_write: 0,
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
        self.last_write = revision;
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
        self.membership = revision;
        self.last_write = revision;
        self.ids.push(id);
        self.data.push(value);
        self.added.push(revision);
        self.changed.push(revision);
        None
    }
    pub fn remove(&mut self, id: Entity, revision: u64) -> Option<T> {
        let i = self.index(id)?;
        self.membership = revision;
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
    pub fn matching_mut<'a, U: 'a>(
        &'a mut self,
        revision: u64,
        mut select: impl FnMut(Entity) -> Option<U> + 'a,
    ) -> impl Iterator<Item = (Entity, &'a mut T, U)> + 'a {
        let last = &mut self.last_write;
        self.ids
            .iter()
            .copied()
            .zip(self.data.iter_mut().zip(&mut self.changed))
            .filter_map(move |(id, (item, tick))| {
                let value = select(id)?;
                *tick = revision;
                *last = revision;
                Some((id, item, value))
            })
    }
}

impl<T: Component> Erased for Column<T> {
    fn entities(&self) -> &[Entity] {
        &self.ids
    }
    fn position(&self, id: Entity) -> Option<usize> {
        self.index(id)
    }
    fn usage(&self) -> crate::ComponentUsage {
        use std::mem::size_of;
        crate::ComponentUsage {
            name: std::any::type_name::<T>(),
            rows: self.data.len(),
            live_bytes: self.data.len() * size_of::<T>(),
            reserved_bytes: self.data.capacity().saturating_mul(size_of::<T>()),
            index_bytes: self.sparse.capacity() * size_of::<usize>()
                + self.ids.capacity() * size_of::<Entity>()
                + (self.added.capacity() + self.changed.capacity()) * size_of::<u64>(),
            last_write: self.last_write,
        }
    }
    fn recycle(&mut self) {
        self.data.clear();
        self.ids.clear();
        self.sparse.clear();
        self.added.clear();
        self.changed.clear();
        self.membership = 0;
        self.last_write = 0;
    }
    fn erase(&mut self, id: Entity, revision: u64) {
        self.remove(id, revision);
    }
    fn info(&self, id: Entity) -> Option<ComponentInfo> {
        self.index(id).map(|_| ComponentInfo::of::<T>())
    }
}
