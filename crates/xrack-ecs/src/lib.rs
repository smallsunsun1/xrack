//! A headless sparse-set ECS. Entity handles are local to one World.
//! Use explicit application keys for files and network messages.
#![forbid(unsafe_code)]

extern crate self as xrack_ecs;
mod archetype;
pub use archetype::{MigrationStats, PackingStats};
mod batch;
mod budget;
pub use batch::{BatchingStrategy, warm_up_row_pool};
pub use budget::ComputeBudget;
mod diagnostics;
mod disjoint;
pub use diagnostics::{ComponentUsage, EventUsage, WorldUsage};
mod events;
mod executor;
pub use executor::{run_batch, run_batch_with_limit};
mod filter;
pub use filter::{Not, Or, QueryFilter};
mod params;
pub use params::{Local, QuerySet, QueryView, Res, ResMut, SystemParam};
mod hierarchy;
mod query;
mod reflect;
mod schedule;
mod snapshot;
mod storage;
pub mod value;

use std::{
    any::{Any, TypeId, type_name},
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};
use storage::{Column, Erased};

pub use events::EventReader;
pub use hierarchy::{EntityPrefab, HierarchyError};
pub use query::{
    Added, Changed, Mut, Optional, ParallelQuery, Query, QueryAccessError, QueryList, QueryPlan,
    QueryViews, Read, ReadOnlyQuery, With, Without, Write,
};
pub use reflect::{
    ArgumentList, CallResult, Callable, ComponentData, ComponentMigration,
    ComponentValidationError, EditError, FieldEdit, FieldKind, Fields, Inspection, Parameter,
    Property, PropertyValue, Receiver, Registry, Scalar, ScalarType,
};
pub use schedule::{
    Commands, Execution, QueryBatch, Schedule, ScheduleError, Stage, System, SystemBatch,
    SystemSet, SystemTiming,
};
pub use snapshot::{RestoreError, RowId, Snapshot, TreeSnapshot};
pub use value::{AssetRef, EntityRef, ListEdit, MAX_LIST_ITEMS, Reflect, Variant};
#[cfg(feature = "derive")]
pub use xrack_macros::{Component, Reflect, Resource};

pub trait Component: Send + Sync + 'static {
    const FIELDS: &'static [Field] = &[];
}
pub trait Resource: Send + Sync + 'static {}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub ty: &'static str,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct ComponentInfo {
    pub id: TypeId,
    pub name: &'static str,
    pub fields: &'static [Field],
}

impl ComponentInfo {
    pub fn of<T: Component>() -> Self {
        Self {
            id: TypeId::of::<T>(),
            name: type_name::<T>(),
            fields: T::FIELDS,
        }
    }
}

/// Generations increase in creation order, even across recycled slots.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Entity {
    world: u64,
    generation: u64,
    slot: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Revision {
    world: u64,
    value: u64,
}

impl Revision {
    fn for_world(self, world: u64) -> u64 {
        if self.world == world { self.value } else { 0 }
    }

    /// Revisions from distinct worlds cannot share any entity identities.
    pub fn same_world(self, other: Self) -> bool {
        self.world == other.world
    }
}

/// Resource edits use an independent clock so changing a score or time
/// resource never invalidates component-only caches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceRevision {
    world: u64,
    value: u64,
}

#[derive(Default)]
struct Slot {
    current: Option<Entity>,
    prev: Option<usize>,
    next: Option<usize>,
}

/// Packed columns for bulk work, plus a live list for order-sensitive logic.
pub struct World {
    layout: Option<Box<archetype::Layout>>,
    auto_packing: bool,
    id: u64,
    generation: u64,
    revision: u64,
    structure: u64,
    hierarchy: hierarchy::Hierarchy,
    slots: Vec<Slot>,
    free: Vec<usize>,
    first: Option<usize>,
    last: Option<usize>,
    columns: HashMap<TypeId, Box<dyn Erased>>,
    streams: HashMap<TypeId, Box<dyn events::Stream>>,
    resources: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
    resource_clock: u64,
    resource_ticks: HashMap<TypeId, u64>,
}

impl Default for World {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .unwrap_or_else(|_| panic!("world IDs exhausted"));
        Self {
            layout: None,
            auto_packing: true,
            id,
            generation: 0,
            revision: 0,
            structure: 0,
            hierarchy: Default::default(),
            slots: vec![],
            free: vec![],
            first: None,
            last: None,
            columns: HashMap::new(),
            streams: HashMap::new(),
            resources: HashMap::new(),
            resource_clock: 0,
            resource_ticks: HashMap::new(),
        }
    }
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn contains(&self, id: Entity) -> bool {
        self.slots.get(id.slot).and_then(|slot| slot.current) == Some(id)
    }
    /// Stable creation order. Packed queries instead use dense storage order.
    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        let mut at = self.first;
        std::iter::from_fn(move || {
            let s = &self.slots[at?];
            at = s.next;
            s.current
        })
    }
    /// This cursor covers entity lifetime and component writes. Resources
    /// are not component columns and do not invalidate the cursor.
    pub fn revision(&self) -> Revision {
        Revision {
            world: self.id,
            value: self.revision,
        }
    }
    /// True after spawning, despawning, adding or removing a component,
    /// or when comparing with a different world.
    pub fn structure_changed(&self, since: Revision) -> bool {
        since.world != self.id || self.structure > since.value
    }
    /// True when T was added to or removed from any entity, including by
    /// despawn. A cursor from another world always requires reconciliation.
    pub fn membership_changed<T: Component>(&self, since: Revision) -> bool {
        since.world != self.id
            || self
                .column::<T>()
                .is_some_and(|col| col.membership > since.value)
    }
    /// O(1) check covering writes and membership changes of T.
    pub fn component_changed<T: Component>(&self, since: Revision) -> bool {
        since.world != self.id
            || self
                .column::<T>()
                .is_some_and(|col| col.membership.max(col.last_write) > since.value)
    }
    fn advance(&mut self) -> u64 {
        self.revision = self
            .revision
            .checked_add(1)
            .unwrap_or_else(|| panic!("revision exhausted"));
        self.revision
    }
    /// Panics on duplicate component types. Use try_spawn for dynamic input.
    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> Entity {
        self.try_spawn(bundle).unwrap_or_else(|err| panic!("{err}"))
    }
    pub fn try_spawn<B: Bundle>(&mut self, bundle: B) -> Result<Entity, DuplicateComponent> {
        B::validate()?;
        self.generation = self
            .generation
            .checked_add(1)
            .unwrap_or_else(|| panic!("entity generations exhausted"));
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot::default());
            self.slots.len() - 1
        });
        let id = Entity {
            world: self.id,
            generation: self.generation,
            slot,
        };
        self.slots[slot] = Slot {
            current: Some(id),
            prev: self.last,
            next: None,
        };
        if let Some(tail) = self.last {
            self.slots[tail].next = Some(slot)
        } else {
            self.first = Some(slot)
        }
        self.last = Some(slot);
        self.structure = self.advance();
        bundle.attach(self, id);
        Ok(id)
    }
    pub fn despawn(&mut self, id: Entity) -> bool {
        if !self.contains(id) {
            return false;
        }
        if let Some(layout) = &mut self.layout {
            layout.retire(id);
        }
        self.hierarchy.remove(id);
        let slot = std::mem::take(&mut self.slots[id.slot]);
        if let Some(i) = slot.prev {
            self.slots[i].next = slot.next
        } else {
            self.first = slot.next
        }
        if let Some(i) = slot.next {
            self.slots[i].prev = slot.prev
        } else {
            self.last = slot.prev
        }
        self.free.push(id.slot);
        self.structure = self.advance();
        for column in self.columns.values_mut() {
            column.erase(id, self.structure)
        }
        true
    }
    /// Return a fresh identity backed by the retired world's empty slots
    /// and component columns. Values, hierarchy, events and resources drop
    /// here. Use this for bounded world swaps, or clear to free all storage.
    pub fn recycle(mut self) -> Self {
        self.slots.clear();
        for column in self.columns.values_mut() {
            column.recycle();
        }
        Self {
            auto_packing: self.auto_packing,
            slots: self.slots,
            columns: self.columns,
            ..Self::new()
        }
    }
    /// Drop entities and resources, invalidating all outstanding handles.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    fn column<T: Component>(&self) -> Option<&Column<T>> {
        (self.columns.get(&TypeId::of::<T>())?.as_ref() as &dyn Any).downcast_ref()
    }
    fn column_mut<T: Component>(&mut self) -> Option<&mut Column<T>> {
        (self.columns.get_mut(&TypeId::of::<T>())?.as_mut() as &mut dyn Any).downcast_mut()
    }
    /// Err returns the original value if the entity is stale or foreign.
    pub fn insert<T: Component>(&mut self, id: Entity, value: T) -> Result<Option<T>, T> {
        if !self.contains(id) {
            return Err(value);
        }
        let revision = self.advance();
        let column = self
            .columns
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::<Column<T>>::default());
        let Some(column) = (column.as_mut() as &mut dyn Any).downcast_mut::<Column<T>>() else {
            unreachable!("column keyed by component type")
        };
        let previous = column.insert(id, value, revision);
        if previous.is_none() {
            if let Some(layout) = &mut self.layout {
                layout.edit(id, TypeId::of::<T>(), true);
            }
            self.structure = revision;
        }
        Ok(previous)
    }
    pub fn remove<T: Component>(&mut self, id: Entity) -> Option<T> {
        self.get::<T>(id)?;
        let revision = self.advance();
        self.structure = revision;
        if let Some(layout) = &mut self.layout {
            layout.edit(id, TypeId::of::<T>(), false);
        }
        self.column_mut::<T>()?.remove(id, revision)
    }
    pub fn get<T: Component>(&self, id: Entity) -> Option<&T> {
        self.column::<T>()?.get(id)
    }
    /// Last write to this exact component instance. The world and entity
    /// generation are checked, so a cached read cannot cross a despawn.
    pub fn row_revision<T: Component>(&self, id: Entity) -> Option<Revision> {
        let column = self.column::<T>()?;
        let index = column.index(id)?;
        Some(Revision {
            world: self.id,
            value: column.changed[index],
        })
    }
    /// Resolve a column once for many random or creation-ordered reads.
    pub fn lookup<'a, T: Component>(&'a self) -> impl Fn(Entity) -> Option<&'a T> + 'a {
        let column = self.column::<T>();
        move |id| column?.get(id)
    }
    pub fn ordered<T: Component>(&self) -> impl Iterator<Item = (Entity, &T)> {
        let get = self.lookup::<T>();
        self.entities().filter_map(move |id| Some((id, get(id)?)))
    }
    pub fn has<T: Component>(&self, id: Entity) -> bool {
        self.get::<T>(id).is_some()
    }
    /// Mutable access counts as a change even if the value compares equal.
    pub fn get_mut<T: Component>(&mut self, id: Entity) -> Option<&mut T> {
        let revision = self.advance();
        self.column_mut::<T>()?.get_mut(id, revision)
    }
    /// Borrow two different rows of the same column, preserving argument order.
    pub fn get_two_mut<T: Component>(
        &mut self,
        first: Entity,
        second: Entity,
    ) -> Option<(&mut T, &mut T)> {
        let revision = self.advance();
        let column = self.column_mut::<T>()?;
        let (i, j) = (column.index(first)?, column.index(second)?);
        let [a, b] = column.data.get_disjoint_mut([i, j]).ok()?;
        column.last_write = revision;
        column.changed[i] = revision;
        column.changed[j] = revision;
        column.pages[i / storage::PAGE].touch(revision);
        column.pages[j / storage::PAGE].touch(revision);
        Some((a, b))
    }
    fn pair<A: Component, B: Component>(&mut self) -> Option<(&mut Column<A>, &mut Column<B>)> {
        let (a, b) = (TypeId::of::<A>(), TypeId::of::<B>());
        if a == b {
            return None;
        }
        let [left, right] = self.columns.get_disjoint_mut([&a, &b]);
        Some((
            (left?.as_mut() as &mut dyn Any).downcast_mut()?,
            (right?.as_mut() as &mut dyn Any).downcast_mut()?,
        ))
    }
    /// The two types must be distinct. No aliased references are constructed.
    pub fn get_pair_mut<A: Component, B: Component>(
        &mut self,
        id: Entity,
    ) -> Option<(&mut A, &mut B)> {
        let revision = self.advance();
        let (a, b) = self.pair::<A, B>()?;
        let (i, j) = (a.index(id)?, b.index(id)?);
        a.last_write = revision;
        b.last_write = revision;
        a.changed[i] = revision;
        b.changed[j] = revision;
        a.pages[i / storage::PAGE].touch(revision);
        b.pages[j / storage::PAGE].touch(revision);
        Some((&mut a.data[i], &mut b.data[j]))
    }
    pub fn query<T: Component>(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.column::<T>().into_iter().flat_map(Column::iter)
    }
    pub fn query_mut<T: Component>(&mut self) -> impl Iterator<Item = (Entity, &mut T)> {
        let revision = self.advance();
        self.column_mut::<T>()
            .into_iter()
            .flat_map(move |column| column.matching_mut(revision, |_| Some(())))
            .map(|(id, data, ())| (id, data))
    }
    pub fn join<A: Component, B: Component>(&self) -> impl Iterator<Item = (Entity, &A, &B)> {
        let runs = self.dense_pairs::<A, B>();
        let sparse = runs.is_none();
        let second = self.column::<B>();
        let direct = runs.into_iter().flatten().flat_map(|(ids, a, b)| {
            ids.iter()
                .copied()
                .zip(a)
                .zip(b)
                .map(|((id, a), b)| (id, a, b))
        });
        direct.chain(
            self.column::<A>()
                .filter(|_| sparse)
                .into_iter()
                .flat_map(Column::iter)
                .filter_map(move |(id, a)| Some((id, a, second?.get(id)?))),
        )
    }
    /// Mutate the primary column while reading another, disjoint column.
    /// Identical types have no valid rows.
    pub fn join_mut<A: Component, B: Component>(
        &mut self,
    ) -> impl Iterator<Item = (Entity, &mut A, &B)> {
        let revision = self.advance();
        self.pair::<A, B>()
            .into_iter()
            .flat_map(move |(left, right)| {
                let right = &*right;
                left.matching_mut(revision, move |id| right.get(id))
            })
    }
    /// Visit matches in A's dense order. The callback cannot retain either
    /// write borrow across rows. Equal types are rejected without mutation.
    pub fn for_each_pair_mut<A: Component, B: Component>(
        &mut self,
        mut visit: impl FnMut(Entity, &mut A, &mut B),
    ) {
        let revision = self.advance();
        let Some((a, b)) = self.pair::<A, B>() else {
            return;
        };
        for (i, &id) in a.ids.iter().enumerate() {
            if let Some(other) = b.get_mut(id, revision) {
                a.last_write = revision;
                a.changed[i] = revision;
                a.pages[i / storage::PAGE].touch(revision);
                visit(id, &mut a.data[i], other);
            }
        }
    }
    pub fn without<A: Component, B: Component>(&self) -> impl Iterator<Item = (Entity, &A)> {
        let second = self.column::<B>();
        self.query::<A>()
            .filter(move |(id, _)| second.is_none_or(|col| col.index(*id).is_none()))
    }
    fn since<T: Component>(
        &self,
        since: Revision,
        added: bool,
    ) -> impl Iterator<Item = (Entity, &T)> {
        let value = since.for_world(self.id);
        self.column::<T>()
            .filter(move |col| {
                if added {
                    col.membership > value
                } else {
                    col.last_write > value
                }
            })
            .into_iter()
            .flat_map(move |col| col.since(value, added))
    }
    /// Removed identities, newest first, including despawns. None means the
    /// cursor is foreign or older than retained history. Reconcile in full.
    /// A subsequent reinsertion may already be visible on the same entity.
    pub fn removed_since<T: Component>(
        &self,
        since: Revision,
    ) -> Option<impl Iterator<Item = Entity> + '_> {
        if since.world != self.id {
            return None;
        }
        let removed = self.column::<T>().map(|col| col.removals(since.value));
        match removed {
            Some(None) => None,
            other => Some(other.flatten().into_iter().flatten()),
        }
    }
    pub fn added<T: Component>(&self, since: Revision) -> impl Iterator<Item = (Entity, &T)> {
        self.since(since, true)
    }
    pub fn changed<T: Component>(&self, since: Revision) -> impl Iterator<Item = (Entity, &T)> {
        self.since(since, false)
    }
    /// Sorted for reproducible inspector output. TypeId never goes on the wire.
    pub fn inspect(&self, id: Entity) -> Vec<ComponentInfo> {
        let mut info: Vec<_> = self.columns.values().filter_map(|c| c.info(id)).collect();
        info.sort_by_key(|c| c.name);
        info
    }
    pub fn resource_revision(&self) -> ResourceRevision {
        ResourceRevision {
            world: self.id,
            value: self.resource_clock,
        }
    }
    /// Last edit to a type, including removal. The stamp outlives the value.
    pub fn resource_stamp<T: Resource>(&self) -> ResourceRevision {
        ResourceRevision {
            world: self.id,
            value: self
                .resource_ticks
                .get(&TypeId::of::<T>())
                .copied()
                .unwrap_or(0),
        }
    }
    pub fn resource_changed<T: Resource>(&self, since: ResourceRevision) -> bool {
        since.world != self.id || self.resource_stamp::<T>().value > since.value
    }
    fn touch_resource<T: Resource>(&mut self) {
        self.touch_resource_key(TypeId::of::<T>());
    }
    fn touch_resource_key(&mut self, key: TypeId) {
        self.resource_clock = self
            .resource_clock
            .checked_add(1)
            .unwrap_or_else(|| panic!("resource revision exhausted"));
        self.resource_ticks.insert(key, self.resource_clock);
    }
    /// Equality-based updates keep untouched resources out of downstream work.
    pub fn set_resource_if_neq<T: Resource + PartialEq>(&mut self, value: T) -> bool {
        if self.resource::<T>() == Some(&value) {
            return false;
        }
        self.insert_resource(value);
        true
    }
    pub fn insert_resource<T: Resource>(&mut self, value: T) -> Option<T> {
        self.touch_resource::<T>();
        self.resources
            .insert(TypeId::of::<T>(), Box::new(value))?
            .downcast::<T>()
            .ok()
            .map(|item| *item)
    }
    pub fn resource<T: Resource>(&self) -> Option<&T> {
        self.resources.get(&TypeId::of::<T>())?.downcast_ref()
    }
    /// Like get_mut, a successful mutable borrow counts as a write.
    pub fn resource_mut<T: Resource>(&mut self) -> Option<&mut T> {
        if !self.resources.contains_key(&TypeId::of::<T>()) {
            return None;
        }
        self.touch_resource::<T>();
        self.resources.get_mut(&TypeId::of::<T>())?.downcast_mut()
    }
    pub fn remove_resource<T: Resource>(&mut self) -> Option<T> {
        let value = self.resources.remove(&TypeId::of::<T>())?;
        self.touch_resource::<T>();
        value.downcast::<T>().ok().map(|item| *item)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuplicateComponent(pub &'static str);
impl std::fmt::Display for DuplicateComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "duplicate component {}", self.0)
    }
}
impl std::error::Error for DuplicateComponent {}

mod sealed {
    pub trait Tuple {}
}
pub trait Bundle: sealed::Tuple + Send + 'static {
    #[doc(hidden)]
    fn validate() -> Result<(), DuplicateComponent>;
    #[doc(hidden)]
    fn attach(self, world: &mut World, id: Entity);
}
impl sealed::Tuple for () {}
impl Bundle for () {
    fn validate() -> Result<(), DuplicateComponent> {
        Ok(())
    }
    fn attach(self, _: &mut World, _: Entity) {}
}
macro_rules! bundle {
    ($($ty:ident: $index:tt),+) => {
        impl<$($ty: Component),+> sealed::Tuple for ($($ty,)+) {}
        impl<$($ty: Component),+> Bundle for ($($ty,)+) {
            fn validate() -> Result<(), DuplicateComponent> {
                let types = [$((TypeId::of::<$ty>(), type_name::<$ty>())),+];
                for (i, &(key, name)) in types.iter().enumerate() {
                    if types[..i].iter().any(|&(k, _)| k == key) {
                        return Err(DuplicateComponent(name));
                    }
                }
                Ok(())
            }
            fn attach(self, world: &mut World, id: Entity) {
                $(let _ = world.insert(id, self.$index);)+
            }
        }
    };
}
bundle!(A:0);
bundle!(A:0,B:1);
bundle!(A:0,B:1,C:2);
bundle!(A:0,B:1,C:2,D:3);
bundle!(A:0,B:1,C:2,D:3,E:4);
bundle!(A:0,B:1,C:2,D:3,E:4,F:5);
bundle!(A:0,B:1,C:2,D:3,E:4,F:5,G:6);
bundle!(A:0,B:1,C:2,D:3,E:4,F:5,G:6,H:7);

#[cfg(all(test, feature = "derive"))]
mod tests;

#[cfg(all(test, feature = "derive"))]
mod query_tests;
