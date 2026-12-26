//! Scoped component queries. The same tuple both describes access for
//! scheduling and fetches the columns. No external access declarations.
use super::{Column, Component, DuplicateComponent, Entity, Erased, World};
use std::{
    any::{Any, TypeId, type_name},
    collections::HashMap,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::Arc,
};

/// Require this component and borrow it immutably.
pub struct Read<T>(PhantomData<fn() -> T>);
/// Require this component and allow a tracked mutable borrow.
pub struct Write<T>(PhantomData<fn() -> T>);
/// Read the component if present, without restricting the result set.
pub struct Optional<T>(PhantomData<fn() -> T>);
/// Match only entities with this component. The corresponding item is ().
pub struct With<T>(PhantomData<fn() -> T>);
/// Exclude entities with this component. The corresponding item is ().
pub struct Without<T>(PhantomData<fn() -> T>);

/// A row is marked changed on mutable dereference, not on inspection.
pub struct Mut<'a, T> {
    value: &'a mut T,
    changed: &'a mut u64,
    last_write: &'a mut u64,
    revision: u64,
}
impl<T> Deref for Mut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value
    }
}
impl<T> DerefMut for Mut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        *self.changed = self.revision;
        *self.last_write = self.revision;
        self.value
    }
}
impl<T: PartialEq> Mut<'_, T> {
    /// Return true only if this call replaced the value.
    pub fn set_if_neq(&mut self, value: T) -> bool {
        if **self == value {
            return false;
        }
        **self = value;
        true
    }
}

#[derive(Clone, Copy)]
pub struct Access {
    id: TypeId,
    name: &'static str,
    write: bool,
    required: bool,
}

impl Access {
    pub(crate) fn writes(&self) -> bool {
        self.write
    }
    pub(crate) fn conflicts(self, other: Self) -> bool {
        self.id == other.id && (self.write || other.write)
    }
}

enum Borrow<'a> {
    Read(&'a dyn Erased),
    Write(&'a mut dyn Erased),
}
impl<'a> Borrow<'a> {
    fn read<T: Component>(self) -> Option<&'a Column<T>> {
        let column: &dyn Any = match self {
            Self::Read(c) => c,
            Self::Write(c) => c,
        };
        column.downcast_ref()
    }
    fn write<T: Component>(self) -> Option<&'a mut Column<T>> {
        let Self::Write(c) = self else {
            unreachable!("write scheduled as read")
        };
        (c as &mut dyn Any).downcast_mut()
    }
}

/// Candidate counts before applying filters. A sparse driver is mapped
/// back to the lead column so existing callbacks keep packed order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryPlan {
    pub driver: usize,
    pub lead_rows: usize,
    pub candidates: usize,
}
impl QueryPlan {
    fn choose(access: &[Access], len: impl Fn(usize) -> usize) -> Self {
        let lead_rows = len(0);
        let mut plan = Self {
            driver: 0,
            lead_rows,
            candidates: lead_rows,
        };
        for (i, a) in access.iter().enumerate().skip(1) {
            if a.required {
                let n = len(i);
                if n < plan.candidates {
                    plan.driver = i;
                    plan.candidates = n;
                }
            }
        }
        // Sorting a nearly dense match costs more than a linear join.
        if plan.candidates > 0 && plan.candidates > lead_rows / 4 {
            plan.driver = 0;
            plan.candidates = lead_rows;
        }
        plan
    }
}
impl Borrow<'_> {
    fn erased(&self) -> &dyn Erased {
        match self {
            Self::Read(c) => *c,
            Self::Write(c) => &**c,
        }
    }
}
fn candidates<const N: usize>(
    access: &[Access],
    cols: &[Option<Borrow<'_>>; N],
) -> Option<Vec<usize>> {
    if N == 1 {
        return None;
    }
    let plan = QueryPlan::choose(access, |i| {
        cols[i].as_ref().map_or(0, |c| c.erased().entities().len())
    });
    if plan.candidates == 0 {
        return Some(Vec::new());
    }
    if plan.driver == 0 {
        return None;
    }
    let lead = cols[0].as_ref()?.erased();
    let mut positions: Vec<_> = cols[plan.driver]
        .as_ref()?
        .erased()
        .entities()
        .iter()
        .filter_map(|&id| lead.position(id))
        .collect();
    if !positions.is_sorted() {
        positions.sort_unstable();
    }
    Some(positions)
}

// Private constructors keep the split-column execution path inaccessible
// outside this crate. The serial path uses a stack array, even for joins.
pub struct Columns<'w> {
    source: Source<'w>,
    revision: u64,
}
enum Source<'a> {
    World(&'a mut World),
    Shared(&'a World),
    Split(&'a mut [Option<Loan>]),
}
impl<'w> Columns<'w> {
    pub(crate) fn local(world: &'w mut World, writes: bool) -> Self {
        let revision = if writes {
            world.advance()
        } else {
            world.revision
        };
        Self {
            source: Source::World(world),
            revision,
        }
    }
    fn take<const N: usize>(self, ids: [TypeId; N]) -> [Option<Borrow<'w>>; N] {
        match self.source {
            Source::Shared(world) => ids.map(|id| {
                world
                    .columns
                    .get(&id)
                    .map(|column| Borrow::Read(column.as_ref()))
            }),
            Source::World(world) => world
                .columns
                .get_disjoint_mut(ids.each_ref())
                .map(|slot| slot.map(|boxed| Borrow::Write(boxed.as_mut()))),
            Source::Split(slots) => {
                let mut slots = slots.iter_mut();
                std::array::from_fn(|_| match slots.next()?.as_mut()? {
                    Loan::Unique(data) => Some(Borrow::Write(data.as_mut())),
                    Loan::Shared(data) => Some(Borrow::Read(&***data)),
                })
            }
        }
    }
}

pub(crate) fn validate(access: &[Access]) -> Result<bool, DuplicateComponent> {
    for (index, entry) in access.iter().enumerate() {
        if access[..index].iter().any(|other| other.id == entry.id) {
            return Err(DuplicateComponent(entry.name));
        }
    }
    Ok(access.iter().any(|a| a.write))
}

/// Tuple of one to eight distinct component types. Start with Read<T> or
/// Write<T>. Remaining terms may also be Optional<T>, With<T> or Without<T>.
/// Rows follow the first term's packed order. Borrows end after each call.
pub trait Query: Visit + 'static {
    type Row<'a>;
}

/// A query with no Write terms. It can also run against a shared world.
pub trait ReadOnlyQuery: Query {}
trait SharedTerm: Fetch {}

// These traits are sealed by the private module. The first column is streamed
// directly; the remaining columns use their sparse index once per row.
pub trait Visit {
    fn with_access<R>(visit: impl FnOnce(&[Access]) -> R) -> R;
    fn visit(
        columns: Columns<'_>,
        visit: impl for<'a> FnMut(Entity, <Self as Query>::Row<'a>),
    ) -> usize
    where
        Self: Query;
}

pub trait Term: 'static {
    type Item<'a>;
}
trait Fetch: Term {
    type Target: Component;
    type View<'w>;
    const WRITE: bool;
    const REQUIRED: bool = true;
    fn access() -> Access {
        Access {
            id: TypeId::of::<Self::Target>(),
            name: type_name::<Self::Target>(),
            write: Self::WRITE,
            required: Self::REQUIRED,
        }
    }
    fn prepare(column: Option<Borrow<'_>>) -> Self::View<'_>;
    fn get<'a>(column: &'a mut Self::View<'_>, id: Entity, revision: u64)
    -> Option<Self::Item<'a>>;
}
trait Lead: Fetch {
    fn at<'a>(
        column: &'a mut Self::View<'_>,
        index: usize,
        revision: u64,
    ) -> Option<(Entity, Self::Item<'a>)>;
}

impl<T: Component> Term for Write<T> {
    type Item<'a> = Mut<'a, T>;
}
impl<T: Component> Fetch for Write<T> {
    type Target = T;
    type View<'w> = Option<&'w mut Column<T>>;
    const WRITE: bool = true;
    fn prepare(column: Option<Borrow<'_>>) -> Self::View<'_> {
        column?.write()
    }
    fn get<'a>(
        column: &'a mut Self::View<'_>,
        id: Entity,
        revision: u64,
    ) -> Option<Self::Item<'a>> {
        let column = column.as_deref_mut()?;
        let i = column.index(id)?;
        Some(Mut {
            value: &mut column.data[i],
            changed: &mut column.changed[i],
            last_write: &mut column.last_write,
            revision,
        })
    }
}
impl<T: Component> Lead for Write<T> {
    fn at<'a>(
        column: &'a mut Self::View<'_>,
        i: usize,
        revision: u64,
    ) -> Option<(Entity, Self::Item<'a>)> {
        let column = column.as_deref_mut()?;
        Some((
            *column.ids.get(i)?,
            Mut {
                value: &mut column.data[i],
                changed: &mut column.changed[i],
                last_write: &mut column.last_write,
                revision,
            },
        ))
    }
}
macro_rules! read_term {
    ($marker:ident, $required:expr, $item:ty, $value:ident => $result:expr) => {
        impl<T: Component> Term for $marker<T> {
            type Item<'a> = $item;
        }
        impl<T: Component> Fetch for $marker<T> {
            type Target = T;
            type View<'w> = Option<&'w Column<T>>;
            const WRITE: bool = false;
            const REQUIRED: bool = $required;
            fn prepare(column: Option<Borrow<'_>>) -> Self::View<'_> {
                column?.read()
            }
            fn get<'a>(
                column: &'a mut Self::View<'_>,
                id: Entity,
                _: u64,
            ) -> Option<Self::Item<'a>> {
                let $value = column.and_then(|c| c.get(id));
                $result
            }
        }
    };
}
read_term!(Read, true, &'a T, v => v);
read_term!(Optional, false, Option<&'a T>, v => Some(v));
read_term!(With, true, (), v => v.map(|_| ()));
read_term!(Without, false, (), v => v.is_none().then_some(()));
impl<T: Component> SharedTerm for Read<T> {}
impl<T: Component> SharedTerm for Optional<T> {}
impl<T: Component> SharedTerm for With<T> {}
impl<T: Component> SharedTerm for Without<T> {}

impl<T: Component> Lead for Read<T> {
    fn at<'a>(
        column: &'a mut Self::View<'_>,
        i: usize,
        _: u64,
    ) -> Option<(Entity, Self::Item<'a>)> {
        let column = column.as_ref()?;
        Some((*column.ids.get(i)?, &column.data[i]))
    }
}

/// A parallel query owns one disjoint writable slice. Extra terms
/// are shared reads or filters. No mutable reference escapes a row.
pub trait ParallelQuery: Query {
    #[doc(hidden)]
    fn chunks(
        columns: Columns<'_>,
        commands: &mut crate::Commands,
        run: &(impl for<'a> Fn(Entity, Self::Row<'a>, &mut crate::Commands) + Sync),
    ) -> usize;
}

fn parallel_rows<T: Component>(
    column: &mut Column<T>,
    positions: Option<&[usize]>,
    revision: u64,
    commands: &mut crate::Commands,
    visit: impl Fn(Entity, Mut<'_, T>, &mut crate::Commands) -> bool + Sync,
) -> usize {
    let len = column.data.len();
    let work = positions.map_or(len, <[usize]>::len);
    if work == 0 {
        return 0;
    }
    let workers = if cfg!(target_family = "wasm") || work <= 4096 {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
            .min(work.div_ceil(4096))
    };
    let chunk = len.div_ceil(workers);
    let mut outputs: Vec<_> = (0..workers)
        .map(|_| (0u64, crate::Commands::default(), 0usize))
        .collect();
    // Finish joining before restoring the column high-water mark, even if
    // one callback panics. Never publish part of a failed command stream.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        std::thread::scope(|scope| {
            let mut tasks = column
                .ids
                .chunks(chunk)
                .zip(column.data.chunks_mut(chunk))
                .zip(column.changed.chunks_mut(chunk))
                .zip(&mut outputs)
                .enumerate()
                .map(|(part, (((ids, data), changed), (last, buffer, count)))| {
                    let visit = &visit;
                    move || {
                        let mut row = |id, value: &mut T, changed: &mut u64| {
                            *count += usize::from(visit(
                                id,
                                Mut {
                                    value,
                                    changed,
                                    last_write: last,
                                    revision,
                                },
                                buffer,
                            ));
                        };
                        if let Some(indices) = positions {
                            // Each slice owns a disjoint interval of packed rows.
                            // Search only its range in the sorted sparse driver.
                            let offset = part * chunk;
                            let start = indices.partition_point(|&i| i < offset);
                            let end = indices.partition_point(|&i| i < offset + ids.len());
                            for &index in &indices[start..end] {
                                let i = index - offset;
                                row(ids[i], &mut data[i], &mut changed[i]);
                            }
                        } else {
                            for ((&id, value), stamp) in ids.iter().zip(data).zip(changed) {
                                row(id, value, stamp);
                            }
                        }
                    }
                });
            let first = tasks.next();
            for task in tasks {
                scope.spawn(task);
            }
            if let Some(task) = first {
                task();
            }
        })
    }));
    for (last, _, _) in &outputs {
        column.last_write = column.last_write.max(*last);
    }
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
    let mut rows = 0;
    for (_, mut buffer, count) in outputs {
        commands.append(&mut buffer);
        rows += count;
    }
    rows
}

macro_rules! query {
    ($($ty:ident:$field:ident),*) => {
        impl<T: Component, $($ty: SharedTerm,)*> ParallelQuery for (Write<T>, $($ty,)*)
        where $(for<'w> $ty::View<'w>: Copy + Send + Sync,)* {
            fn chunks(
                columns: Columns<'_>,
                commands: &mut crate::Commands,
                run: &(impl for<'a> Fn(Entity, Self::Row<'a>, &mut crate::Commands) + Sync),
            ) -> usize {
                let revision = columns.revision;
                let cols = columns.take([TypeId::of::<T>(), $(TypeId::of::<$ty::Target>(),)*]);
                let selected = Self::with_access(|access| candidates(access, &cols));
                let [first, $($field,)*] = cols;
                let Some(lead) = first.and_then(|c| c.write::<T>()) else { return 0 };
                $(let $field = $ty::prepare($field);)*
                parallel_rows(lead, selected.as_deref(), revision, commands, |id, first, buffer| {
                    $(let mut $field = $field;)*
                    $(let Some($field) = $ty::get(&mut $field, id, revision) else {
                        return false;
                    };)*
                    run(id, (first, $($field,)*), buffer);
                    true
                })
            }
        }

        impl<A: Lead + SharedTerm, $($ty: SharedTerm,)*> ReadOnlyQuery for (A, $($ty,)*) {}
        impl<A: Lead, $($ty: Fetch,)*> Query for (A, $($ty,)*) {
            type Row<'a> = (A::Item<'a>, $($ty::Item<'a>,)*);
        }
        impl<A: Lead, $($ty: Fetch,)*> Visit for (A, $($ty,)*) {
            fn with_access<R>(visit: impl FnOnce(&[Access]) -> R) -> R {
                visit(&[A::access(), $($ty::access(),)*])
            }
            fn visit(
                columns: Columns<'_>,
                mut visit: impl for<'a> FnMut(Entity, <Self as Query>::Row<'a>),
            ) -> usize {
                let revision = columns.revision;
                let cols = columns.take([TypeId::of::<A::Target>(), $(TypeId::of::<$ty::Target>(),)*]);
                let selected = Self::with_access(|access| candidates(access, &cols));
                let [first, $($field,)*] = cols;
                $(let mut $field = $ty::prepare($field);)*
                let mut lead = A::prepare(first);
                let mut matches = 0;
                let limit = selected.as_ref().map_or(usize::MAX, Vec::len);
                for ordinal in 0..limit {
                    let index = selected.as_ref().map_or(ordinal, |v| v[ordinal]);
                    let Some((id, a)) = A::at(&mut lead, index, revision) else { break };
                    $(let Some($field) = $ty::get(&mut $field, id, revision) else {
                        continue;
                    };)*
                    matches += 1;
                    visit(id, (a, $($field,)*));
                }
                matches
            }
        }
    };
}
query!();
query!(B:b);
query!(B:b,C:c);
query!(B:b,C:c,D:d);
query!(B:b,C:c,D:d,E:e);
query!(B:b,C:c,D:d,E:e,F:f);
query!(B:b,C:c,D:d,E:e,F:f,G:g);
query!(B:b,C:c,D:d,E:e,F:f,G:g,H:h);

impl World {
    pub fn query_plan<Q: Query>(&self) -> Result<QueryPlan, DuplicateComponent> {
        Q::with_access(|access| {
            validate(access)?;
            Ok(QueryPlan::choose(access, |i| {
                self.columns
                    .get(&access[i].id)
                    .map_or(0, |c| c.entities().len())
            }))
        })
    }
    /// Visit a tuple using shared access, including inside Schedule::read.
    pub fn for_each_read<Q: ReadOnlyQuery>(
        &self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        Q::with_access(validate)?;
        Ok(Q::visit(
            Columns {
                source: Source::Shared(self),
                revision: self.revision,
            },
            visit,
        ))
    }

    /// Visit a typed query outside a schedule. Reject duplicate types before
    /// taking any borrows. Returns the number of matching entities.
    pub fn for_each<Q: Query>(
        &mut self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        let writes = Q::with_access(validate)?;
        Ok(Q::visit(Columns::local(self, writes), visit))
    }
}

// Tokio workers require owned inputs. Transfer the existing boxes, never
// the components themselves. Only shared readers need reference counting.
// The coordinator restores every column before propagating a worker panic.
enum Loan {
    Unique(Box<dyn Erased>),
    Shared(Arc<Box<dyn Erased>>),
}
pub(crate) struct Partition {
    slots: Vec<Option<Loan>>,
    revision: u64,
}
impl Partition {
    pub fn borrow(&mut self) -> Columns<'_> {
        Columns {
            source: Source::Split(&mut self.slots),
            revision: self.revision,
        }
    }
}

enum Uses {
    Writer(usize, usize),
    Readers(Vec<(usize, usize)>),
}
#[derive(Default)]
pub(crate) struct Split {
    columns: HashMap<TypeId, Uses>,
    layouts: Vec<(usize, bool)>,
}
impl Split {
    pub fn push(&mut self, access: &[Access]) -> bool {
        if access.iter().any(|a| {
            self.columns
                .get(&a.id)
                .is_some_and(|c| a.write || matches!(c, Uses::Writer(..)))
        }) {
            return false;
        }
        let index = self.layouts.len();
        self.layouts
            .push((access.len(), access.iter().any(|a| a.write)));
        for (slot, a) in access.iter().enumerate() {
            if a.write {
                self.columns.insert(a.id, Uses::Writer(index, slot));
            } else if let Uses::Readers(users) = self
                .columns
                .entry(a.id)
                .or_insert_with(|| Uses::Readers(Vec::new()))
            {
                users.push((index, slot));
            }
        }
        true
    }
    pub fn take(&self, world: &mut World) -> Vec<Partition> {
        let mut parts: Vec<_> = self
            .layouts
            .iter()
            .map(|&(width, writes)| Partition {
                slots: (0..width).map(|_| None).collect(),
                revision: if writes {
                    world.advance()
                } else {
                    world.revision
                },
            })
            .collect();
        for (id, users) in &self.columns {
            let Some(column) = world.columns.remove(id) else {
                continue;
            };
            match users {
                Uses::Writer(i, j) => parts[*i].slots[*j] = Some(Loan::Unique(column)),
                Uses::Readers(readers) => {
                    let shared = Arc::new(column);
                    for &(i, j) in readers {
                        parts[i].slots[j] = Some(Loan::Shared(shared.clone()));
                    }
                }
            }
        }
        parts
    }

    pub fn restore(&self, world: &mut World, parts: &mut [Partition]) {
        for (&id, users) in &self.columns {
            let value = match users {
                Uses::Writer(i, j) => match parts[*i].slots[*j].take() {
                    Some(Loan::Unique(column)) => Some(column),
                    None => None,
                    _ => unreachable!(),
                },
                Uses::Readers(readers) => {
                    let mut value = None;
                    for &(i, j) in readers {
                        if let Some(Loan::Shared(column)) = parts[i].slots[j].take() {
                            // Exactly the final owner returns the original box.
                            if let Some(column) = Arc::into_inner(column) {
                                value = Some(column);
                            }
                        }
                    }
                    value
                }
            };
            if let Some(value) = value {
                world.columns.insert(id, value);
            }
        }
    }
}
