//! World-local ownership. Hierarchy links never expose a mutable component
//! that could bypass cycle and generation checks.
use super::{Bundle, Commands, DuplicateComponent, Entity, World};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HierarchyError {
    InvalidEntity(Entity),
    DuplicateChild(Entity),
    Cycle(Entity),
    InvalidBundle(DuplicateComponent),
}
impl std::fmt::Display for HierarchyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid entity hierarchy: {self:?}")
    }
}
impl std::error::Error for HierarchyError {}

#[derive(Default)]
pub(crate) struct Hierarchy {
    parents: BTreeMap<Entity, Entity>,
    children: BTreeMap<Entity, Vec<Entity>>,
}
impl Hierarchy {
    fn detach(&mut self, id: Entity) {
        if let Some(parent) = self.parents.remove(&id)
            && let Some(children) = self.children.get_mut(&parent)
        {
            if let Ok(i) = children.binary_search(&id) {
                children.remove(i);
            }
            if children.is_empty() {
                self.children.remove(&parent);
            }
        }
    }
    fn link(&mut self, id: Entity, parent: Option<Entity>) {
        self.detach(id);
        if let Some(parent) = parent {
            self.parents.insert(id, parent);
            let children = self.children.entry(parent).or_default();
            children.insert(children.partition_point(|v| *v < id), id);
        }
    }
    pub(crate) fn remove(&mut self, id: Entity) {
        self.detach(id);
        if let Some(children) = self.children.remove(&id) {
            for child in children {
                self.parents.remove(&child);
            }
        }
    }
}

impl World {
    /// Flat worlds can walk a packed component column directly.
    pub fn has_parent_links(&self) -> bool {
        !self.hierarchy.parents.is_empty()
    }
    pub fn parent(&self, id: Entity) -> Option<Entity> {
        self.hierarchy.parents.get(&id).copied()
    }
    /// Direct children, in stable creation order even after reparenting.
    pub fn children(&self, id: Entity) -> &[Entity] {
        self.hierarchy.children.get(&id).map_or(&[], Vec::as_slice)
    }
    pub fn set_parent(&mut self, id: Entity, parent: Option<Entity>) -> Result<(), HierarchyError> {
        if !self.contains(id) {
            return Err(HierarchyError::InvalidEntity(id));
        }
        if let Some(p) = parent
            && !self.contains(p)
        {
            return Err(HierarchyError::InvalidEntity(p));
        }
        if self.parent(id) == parent {
            return Ok(());
        }
        let mut at = parent;
        while let Some(p) = at {
            if p == id {
                return Err(HierarchyError::Cycle(id));
            }
            at = self.parent(p);
        }
        self.hierarchy.link(id, parent);
        self.structure = self.advance();
        Ok(())
    }
    /// Validate the final forest before applying any edit. Allows swapping
    /// the root of a subtree without depending on the order of edits.
    pub fn set_parents(
        &mut self,
        edits: impl IntoIterator<Item = (Entity, Option<Entity>)>,
    ) -> Result<(), HierarchyError> {
        let mut next = BTreeMap::new();
        for (id, parent) in edits {
            if !self.contains(id) {
                return Err(HierarchyError::InvalidEntity(id));
            }
            if let Some(p) = parent
                && !self.contains(p)
            {
                return Err(HierarchyError::InvalidEntity(p));
            }
            if next.insert(id, parent).is_some() {
                return Err(HierarchyError::DuplicateChild(id));
            }
        }
        let mut verified = BTreeSet::new();
        let mut visiting = BTreeSet::new();
        for &start in next.keys() {
            let mut at = Some(start);
            while let Some(id) = at {
                if verified.contains(&id) {
                    break;
                }
                if !visiting.insert(id) {
                    return Err(HierarchyError::Cycle(id));
                }
                at = next.get(&id).copied().unwrap_or_else(|| self.parent(id));
            }
            verified.extend(std::mem::take(&mut visiting));
        }
        for (id, parent) in next {
            if self.parent(id) != parent {
                self.hierarchy.link(id, parent);
                self.structure = self.advance();
            }
        }
        Ok(())
    }
    pub fn spawn_child<B: Bundle>(
        &mut self,
        parent: Entity,
        bundle: B,
    ) -> Result<Entity, HierarchyError> {
        if !self.contains(parent) {
            return Err(HierarchyError::InvalidEntity(parent));
        }
        let id = self
            .try_spawn(bundle)
            .map_err(HierarchyError::InvalidBundle)?;
        self.hierarchy.link(id, Some(parent));
        Ok(id)
    }
    /// Ordinary despawn orphans children. Explicit subtree deletion is
    /// iterative, removes descendants before parents and skips stale handles.
    pub fn despawn_recursive(&mut self, root: Entity) -> usize {
        if !self.contains(root) {
            return 0;
        }
        let mut order = vec![root];
        let mut i = 0;
        while i < order.len() {
            order.extend_from_slice(self.children(order[i]));
            i += 1;
        }
        let n = order.len();
        for id in order.into_iter().rev() {
            self.despawn(id);
        }
        n
    }
}

type Factory = dyn Fn(&mut World) -> Entity + Send + Sync;
/// A reusable heterogeneous tree of component bundles. Each instance owns
/// freshly cloned component values. Entity references inside bundles are
/// application data and are never silently remapped.
#[derive(Clone)]
pub struct EntityPrefab {
    // Parent indices always precede children. Flat storage keeps deep trees
    // stack safe and makes spawning independent of hash iteration order.
    nodes: Vec<(Option<usize>, Arc<Factory>)>,
}
impl EntityPrefab {
    pub fn new<B: Bundle + Clone + Sync>(root: B) -> Result<Self, DuplicateComponent> {
        B::validate()?;
        Ok(Self {
            nodes: vec![(None, Arc::new(move |world| world.spawn(root.clone())))],
        })
    }
    pub fn with_child(mut self, child: Self) -> Self {
        let base = self.nodes.len();
        self.nodes.extend(
            child
                .nodes
                .into_iter()
                .map(|(parent, node)| (Some(parent.map_or(0, |index| index + base)), node)),
        );
        self
    }
    pub fn instantiate(&self, world: &mut World) -> Entity {
        let mut ids = Vec::with_capacity(self.nodes.len());
        for (parent, spawn) in &self.nodes {
            let id = spawn(world);
            if let Some(index) = parent {
                world.hierarchy.link(id, Some(ids[*index]));
            }
            ids.push(id);
        }
        ids[0]
    }
}
impl Commands {
    pub fn set_parent(&mut self, child: Entity, parent: Option<Entity>) {
        self.defer(move |world| {
            let _ = world.set_parent(child, parent);
        });
    }
    pub fn despawn_recursive(&mut self, id: Entity) {
        self.defer(move |world| {
            world.despawn_recursive(id);
        });
    }
    pub fn instantiate(&mut self, prefab: EntityPrefab) {
        self.defer(move |world| {
            prefab.instantiate(world);
        });
    }
}
