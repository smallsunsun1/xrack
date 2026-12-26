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

mod plan;
mod split;
mod views;
pub(crate) use plan::Span;
use plan::{candidates, table_spans, write_spans};
use split::Loan;
pub(crate) use split::{Partition, Split};
pub use views::{QueryAccessError, QueryList, QueryViews};

/// Require this component and borrow it immutably.
pub struct Read<T>(PhantomData<fn() -> T>);
/// Borrow only components written or inserted since this system last ran.
pub struct Changed<T>(PhantomData<fn() -> T>);
/// Borrow only newly inserted components. Replacing a value counts as a write.
pub struct Added<T>(PhantomData<fn() -> T>);

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Added,
    Written,
}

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
impl<'a, T> Mut<'a, T> {
    pub(crate) fn tracked(
        value: &'a mut T,
        changed: &'a mut u64,
        last_write: &'a mut u64,
        revision: u64,
    ) -> Self {
        Self {
            value,
            changed,
            last_write,
            revision,
        }
    }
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
    pub(crate) id: TypeId,
    name: &'static str,
    write: bool,
    required: bool,
    pub(crate) change: Option<Change>,
    pub(crate) presence: Option<bool>,
}

impl Access {
    pub(crate) fn writes(&self) -> bool {
        self.write
    }
    pub(crate) fn conflicts(self, other: Self) -> bool {
        self.id == other.id && (self.write || other.write)
    }
}

impl Loan {
    fn borrow(&mut self) -> Borrow<'_> {
        match self {
            Self::Unique(column) => Borrow::Write(column.as_mut()),
            Self::Shared(column) => Borrow::Read(&***column),
        }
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
    fn write<T: Component>(
        self,
        revision: u64,
        selected: Option<&[usize]>,
    ) -> Option<&'a mut Column<T>> {
        let Self::Write(c) = self else {
            unreachable!("write scheduled as read")
        };
        let col = (c as &mut dyn Any).downcast_mut::<Column<T>>()?;
        col.prepare_write(revision, selected);
        Some(col)
    }
}

/// Candidate counts before applying filters. A sparse driver is mapped
/// back to the lead column so existing callbacks keep packed order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryPlan {
    pub driver: usize,
    pub lead_rows: usize,
    pub candidates: usize,
    /// Number of contiguous matching ranges, or None for sparse execution.
    pub dense_runs: Option<usize>,
}
impl QueryPlan {
    fn choose(access: &[Access], len: impl Fn(usize) -> usize) -> Self {
        let lead_rows = len(0);
        let mut plan = Self {
            driver: 0,
            lead_rows,
            candidates: lead_rows,
            dense_runs: None,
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
// Private constructors keep the split-column execution path inaccessible
// outside this crate. The serial path uses a stack array, even for joins.
pub struct Columns<'w> {
    source: Source<'w>,
    since: u64,
    revision: u64,
}
enum Source<'a> {
    World(&'a mut World),
    Shared(&'a World),
    Split(&'a mut [Option<Loan>]),
    Projected(&'a mut [Option<Loan>], &'a [usize]),
}
impl<'w> Columns<'w> {
    pub(crate) fn shared(world: &'w World, since: crate::Revision) -> Self {
        Self {
            source: Source::Shared(world),
            since: since.for_world(world.id),
            revision: world.revision,
        }
    }

    pub(crate) fn local(world: &'w mut World, writes: bool, cursor: crate::Revision) -> Self {
        let revision = if writes {
            world.advance()
        } else {
            world.revision
        };
        Self {
            since: cursor.for_world(world.id),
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
            Source::Projected(slots, indices) => {
                let indexes: [usize; N] = indices
                    .try_into()
                    .unwrap_or_else(|_| unreachable!("declared query width"));
                slots
                    .get_disjoint_mut(indexes)
                    .unwrap_or_else(|_| unreachable!("validated query terms"))
                    .map(|slot| slot.as_mut().map(Loan::borrow))
            }
            Source::Split(slots) => {
                let mut slots = slots.iter_mut();
                std::array::from_fn(|_| slots.next()?.as_mut().map(Loan::borrow))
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
/// Write<T>, Changed<T> or Added<T>. Remaining terms may also be Optional<T>, With<T> or Without<T>.
/// Rows follow the first term's packed order. Borrows end after each call.
pub trait Query: Visit + 'static {
    type Row<'a>;
}

/// A query with no Write terms. It can also run against a shared world.
pub trait ReadOnlyQuery: Query {}
trait SharedTerm: Fetch {}

// These traits are sealed by the private module. The first column is streamed
// directly; the remaining columns use their sparse index once per row.
pub enum Selection {
    Rows(Vec<usize>),
    Packed(Vec<Span>),
}

pub trait Visit {
    fn with_access<R>(visit: impl FnOnce(&[Access]) -> R) -> R;
    fn row_kernel<F>(run: Arc<F>) -> Option<crate::disjoint::Kernel>
    where
        Self: Query,
        F: for<'a> Fn(Entity, <Self as Query>::Row<'a>, &mut crate::Commands)
            + Send
            + Sync
            + 'static;
    fn visit_part(
        part: &mut crate::disjoint::Part<'_>,
        output: &mut crate::disjoint::Output,
        run: impl for<'a> FnMut(Entity, <Self as Query>::Row<'a>, &mut crate::Commands),
    ) where
        Self: Query;
    fn visit(
        columns: Columns<'_>,
        visit: impl for<'a> FnMut(Entity, <Self as Query>::Row<'a>),
    ) -> usize
    where
        Self: Query,
    {
        Self::visit_selected(columns, None, visit)
    }
    fn visit_selected(
        columns: Columns<'_>,
        selection: Option<Selection>,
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
    type Window<'w>;
    /// Resolve offsets and presence once per packed run.
    fn window<'a>(
        view: &'a mut Self::View<'_>,
        start: usize,
        len: usize,
    ) -> (&'a [Entity], Self::Window<'a>);
    fn row<'a>(window: &'a mut Self::Window<'_>, index: usize, revision: u64) -> Self::Item<'a>;
    const WRITE: bool;
    const REQUIRED: bool = true;
    const CHANGE: Option<Change> = None;
    const PRESENCE: Option<bool> = None;
    fn borrowed<'a>(
        cell: Option<(&'a mut Self::Target, &'a mut u64)>,
        stamp: &'a mut u64,
        revision: u64,
    ) -> Option<Self::Item<'a>>;
    fn access() -> Access {
        Access {
            id: TypeId::of::<Self::Target>(),
            name: type_name::<Self::Target>(),
            write: Self::WRITE,
            required: Self::REQUIRED,
            change: Self::CHANGE,
            presence: Self::PRESENCE,
        }
    }
    fn prepare<'w>(
        column: Option<Borrow<'w>>,
        revision: u64,
        selected: Option<&[usize]>,
    ) -> Self::View<'w>;
    fn dense<'a>(
        column: &'a mut Self::View<'_>,
        index: Option<usize>,
        revision: u64,
    ) -> Option<Self::Item<'a>>;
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
    type Window<'w> = (&'w mut [T], &'w mut [u64], &'w mut u64);
    fn window<'a>(
        view: &'a mut Self::View<'_>,
        start: usize,
        len: usize,
    ) -> (&'a [Entity], Self::Window<'a>) {
        let c = view
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("required packed column"));
        let range = start..start + len;
        (
            &c.ids[range.clone()],
            (
                &mut c.data[range.clone()],
                &mut c.changed[range],
                &mut c.last_write,
            ),
        )
    }
    #[inline]
    fn row<'a>(window: &'a mut Self::Window<'_>, i: usize, revision: u64) -> Self::Item<'a> {
        Mut::tracked(&mut window.0[i], &mut window.1[i], window.2, revision)
    }
    const WRITE: bool = true;
    fn borrowed<'a>(
        cell: Option<(&'a mut Self::Target, &'a mut u64)>,
        stamp: &'a mut u64,
        revision: u64,
    ) -> Option<Self::Item<'a>> {
        let (value, changed) = cell?;
        Some(Mut::tracked(value, changed, stamp, revision))
    }
    fn prepare<'w>(
        column: Option<Borrow<'w>>,
        revision: u64,
        selected: Option<&[usize]>,
    ) -> Self::View<'w> {
        column?.write(revision, selected)
    }
    fn dense<'a>(
        column: &'a mut Self::View<'_>,
        index: Option<usize>,
        revision: u64,
    ) -> Option<Self::Item<'a>> {
        Self::at(column, index?, revision).map(|(_, item)| item)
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
    ($marker:ident, $required:expr, $item:ty, $value:ident => $result:expr $(, $change:expr)? $(; $presence:expr)?) => {
        impl<T: Component> Term for $marker<T> {
            type Item<'a> = $item;
        }
        impl<T: Component> Fetch for $marker<T> {
            type Target = T;
            type View<'w> = Option<&'w Column<T>>;
            type Window<'w>=Option<&'w [T]>;
            fn window<'a>(view:&'a mut Self::View<'_>,start:usize,len:usize)->(&'a [Entity],Self::Window<'a>){
                if start==usize::MAX {return (&[],None);}
                let c=view.unwrap_or_else(||unreachable!("published packed column"));
                let range=start..start+len;
                (&c.ids[range.clone()],Some(&c.data[range]))
            }
            #[inline]
            fn row<'a>(window:&'a mut Self::Window<'_>,index:usize,_:u64)->Self::Item<'a>{
                let $value=window.map(|data|&data[index]);
                ($result).unwrap_or_else(||unreachable!("presence checked by table_spans"))
            }
            const WRITE: bool = false;
            const REQUIRED: bool = $required;
            fn borrowed<'a>(cell:Option<(&'a mut Self::Target, &'a mut u64)>,_:&'a mut u64,_:u64)->Option<Self::Item<'a>> {
                let $value=cell.map(|(v,_)| &*v);
                $result
            }
            $(const CHANGE: Option<Change> = Some($change);)?
            $(const PRESENCE: Option<bool> = Some($presence);)?
            fn dense<'a>(column:&'a mut Self::View<'_>, index:Option<usize>, _:u64)->Option<Self::Item<'a>> {
                let $value=column.and_then(|c|index.map(|i|&c.data[i]));
                $result
            }
            fn prepare<'w>(column: Option<Borrow<'w>>, _:u64, _:Option<&[usize]>) -> Self::View<'w> {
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
read_term!(Changed, true, &'a T, v => v, Change::Written);
read_term!(Added, true, &'a T, v => v, Change::Added);
read_term!(Optional, false, Option<&'a T>, v => Some(v));
read_term!(With, true, (), v => v.map(|_| ()); true);
read_term!(Without, false, (), v => v.is_none().then_some(()); false);

impl<T: Component> SharedTerm for Optional<T> {}
impl<T: Component> SharedTerm for With<T> {}
impl<T: Component> SharedTerm for Without<T> {}

macro_rules! lead_read {
    ($term:ident) => {
        impl<T: Component> SharedTerm for $term<T> {}
        impl<T: Component> Lead for $term<T> {
            fn at<'a>(
                column: &'a mut Self::View<'_>,
                i: usize,
                _: u64,
            ) -> Option<(Entity, Self::Item<'a>)> {
                let column = column.as_ref()?;
                Some((*column.ids.get(i)?, &column.data[i]))
            }
        }
    };
}
lead_read!(Read);
lead_read!(Changed);
lead_read!(Added);

/// A parallel query owns disjoint slices of one to eight writable columns. Extra terms
/// are shared reads or filters. No mutable reference escapes a row.
pub trait ParallelQuery: Query {
    #[doc(hidden)]
    fn chunks(
        columns: Columns<'_>,
        commands: &mut crate::Commands,
        strategy: crate::BatchingStrategy,
        run: &(impl for<'a> Fn(Entity, Self::Row<'a>, &mut crate::Commands) + Sync),
    ) -> (usize, usize);
}

// Each expansion only describes how to borrow and split a tuple. Pool
// admission, panic recovery and command publication are shared by all arities.
macro_rules! multi_write {
    ([$(($ty:ident $v:ident $tail:ident $idx:tt))*] $(($shared:ident $read:ident $unused:ident $index:tt))*) => {
        impl<$($ty:Component,)* $($shared:SharedTerm,)*> ParallelQuery for ($(Write<$ty>,)* $($shared,)*)
        where $(for<'w> $shared::View<'w>: Copy + Send + Sync,)* {
            fn chunks(
                columns:Columns<'_>, commands:&mut crate::Commands,
                strategy:crate::BatchingStrategy,
                run:&(impl for<'a> Fn(Entity,Self::Row<'a>,&mut crate::Commands)+Sync),
            )->(usize,usize) {
                let Some(spans)=Self::with_access(|terms|write_spans(&columns,terms,strategy)) else {
                    let n=Self::visit(columns,|id,row|run(id,row,commands));
                    return (n,usize::from(n>0));
                };
                let revision=columns.revision;
                let [$($v,)* $($read,)*]=columns.take([
                    $(TypeId::of::<$ty>(),)* $(TypeId::of::<$shared::Target>(),)*
                ]);
                $(let Some($v)=$v.and_then(|x|x.write::<$ty>(revision,None)) else {return (0,0)};)*
                $(let $read=$shared::prepare($read,revision,None);)*
                let mut totals=(0,0);
                for span in spans {
                    $(let ($v,$tail)=crate::batch::Rows::range($v,span.offsets[$idx],span.len);)*
                    let (matched,batches)=crate::batch::packed(
                        ($($v,)*),span.len,[$($tail,)*],strategy,commands,
                        |($($v,)*) ,n| {
                            $(let ($v,$tail)=$v.split(n);)*
                            (($($v,)*),($($tail,)*))
                        },
                        |($(mut $v,)*),out| {
                            let [$($tail,)*]=&mut out.stamps;
                            let rows=($(&$v,)*).0;
                            let len=rows.len();
                            for i in 0..len {
                                let id=($(&$v,)*).0.id(i);
                                $(let mut $read=$read;)*
                                $(let Some($read)=$shared::get(&mut $read,id,revision) else {continue;};)*
                                run(id,($($v.tracked(i,$tail,revision),)* $($read,)*),&mut out.commands);
                                out.count+=1;
                            }
                        });
                    totals.0+=matched;
                    totals.1+=batches;
                }
                totals
            }
        }
    }
}
// Emit all writable prefixes for each tuple, sharing the one-write fast path.
macro_rules! prefixes {
    ([$($done:tt)*] $next:tt $($rest:tt)*) => {
        multi_write!([$($done)* $next] $($rest)*);
        prefixes!([$($done)* $next] $($rest)*);
    };
    ([$($done:tt)*]) => {};
}
macro_rules! tuples {
    ([$first:tt $($done:tt)*] $next:tt $($rest:tt)*) => {
        prefixes!([$first] $($done)* $next);
        tuples!([$first $($done)* $next] $($rest)*);
    };
    ([$($done:tt)*]) => {};
}
tuples!([(A a ta 0)] (B b tb 1) (C c tc 2) (D d td 3) (E e te 4) (F f tf 5) (G g tg 6) (H h th 7));

macro_rules! query {
    ($($ty:ident:$field:ident),*) => {
        impl<T: Component, $($ty: SharedTerm,)*> ParallelQuery for (Write<T>, $($ty,)*)
        where $(for<'w> $ty::View<'w>: Copy + Send + Sync,)* {
            fn chunks(
                columns: Columns<'_>,
                commands: &mut crate::Commands,
                strategy: crate::BatchingStrategy,
                run: &(impl for<'a> Fn(Entity, Self::Row<'a>, &mut crate::Commands) + Sync),
            ) -> (usize, usize) {
                let since = columns.since;
                let revision = columns.revision;
                let cols = columns.take([TypeId::of::<T>(), $(TypeId::of::<$ty::Target>(),)*]);
                let packed=Self::with_access(|terms|plan::borrowed_spans(terms,&cols));
                let selected = if packed.is_none() {
                    Self::with_access(|access| candidates(access, &cols, since))
                } else {None};
                let [first, $($field,)*] = cols;
                let Some(lead) = first.and_then(|c| c.write::<T>(revision,selected.as_deref())) else { return (0,0) };
                $(let $field = $ty::prepare($field,revision,None);)*
                if let Some(spans)=packed {
                    let mut total=(0,0);
                    for span in spans {
                        let (slice,stamp)=crate::batch::Rows::range(lead,span.offsets[0],span.len);
                        let (count,batches)=crate::batch::packed(
                            slice,span.len,[stamp],strategy,commands,crate::batch::Rows::split,
                            |mut part,out|{
                                for i in 0..part.len(){
                                    let id=part.id(i);
                                    let mut offsets=span.offsets[1..].iter();
                                    $(let mut $field=$field;)*
                                    $(
                                        let offset=*offsets.next().unwrap_or_else(||unreachable!());
                                        let index=(offset!=usize::MAX).then(||offset+part.start()-span.offsets[0]+i);
                                        let Some($field)=$ty::dense(&mut $field,index,revision) else {continue;};
                                    )*
                                    let _=&mut offsets;
                                    let first=part.tracked(i,&mut out.stamps[0],revision);
                                    run(id,(first,$($field,)*),&mut out.commands);
                                    out.count+=1;
                                }
                            });
                        total.0+=count;
                        total.1+=batches;
                    }
                    return total;
                }
                crate::batch::dispatch(lead, selected.as_deref(), strategy, commands, |id, value, changed, last_write, buffer| {
                    let first = Mut { value, changed, last_write, revision };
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
            fn row_kernel<Callback>(run:Arc<Callback>)->Option<crate::disjoint::Kernel>
            where Callback:for<'a> Fn(Entity,<Self as Query>::Row<'a>,&mut crate::Commands)+Send+Sync+'static {
                Self::with_access(|terms|crate::disjoint::Kernel::new(terms,None,move |part,out|{
                    Self::visit_part(part,out,|id,row,cmd|run(id,row,cmd));
                }))
            }
            fn visit_part(part:&mut crate::disjoint::Part<'_>,output:&mut crate::disjoint::Output,
                mut run:impl for<'a> FnMut(Entity,<Self as Query>::Row<'a>,&mut crate::Commands)){
                use crate::disjoint::{Block,BLOCK};
                let rev=output.revision;
                let mut start=0;
                while start < part.ids.len(){
                    let len=if part.ids.len()-start>=BLOCK { BLOCK }else{ 1 };
                    let mut cells=part.fields.iter_mut();
                    let mut lead=Block::<A::Target>::open(cells.next().unwrap_or_else(||unreachable!()),start,len);
                    $(let mut $field=Block::<$ty::Target>::open(cells.next().unwrap_or_else(||unreachable!()),start,len);)*
                    for i in 0..len {
                        let mut stamps=output.stamps.iter_mut();
                        let Some(first)=A::borrowed(lead.as_mut().map(|v|v.get(i)),stamps.next().unwrap_or_else(||unreachable!()),rev) else {continue;};
                        $(
                            let stamp=stamps.next().unwrap_or_else(||unreachable!());
                            let Some($field)=$ty::borrowed($field.as_mut().map(|v|v.get(i)),stamp,rev) else {continue;};
                        )*
                        run(part.ids[start+i],(first,$($field,)*),&mut output.commands);
                        output.count+=1;
                    }
                    start+=len;
                }
            }
            fn visit_selected(
                columns: Columns<'_>,
                selection:Option<Selection>,
                mut visit: impl for<'a> FnMut(Entity, <Self as Query>::Row<'a>),
            ) -> usize {
                let since = columns.since;
                let revision = columns.revision;
                let cols = columns.take([TypeId::of::<A::Target>(), $(TypeId::of::<$ty::Target>(),)*]);
                let (packed,selection) = match selection {
                    Some(Selection::Rows(rows)) => (None,Some(rows)),
                    Some(Selection::Packed(spans)) => (Some(spans),None),
                    None => (Self::with_access(|terms|plan::borrowed_spans(terms,&cols)),None),
                };
                let selected = if let Some(mut positions)=selection {
                    // A data term may itself be a revision filter. Intersect
                    // only in that case. Remaining terms are checked by get().
                    if since!=0 && Self::with_access(|terms|terms.iter().any(|a|a.change.is_some()))
                        && let Some(other)=Self::with_access(|terms|candidates(terms,&cols,since)) {
                        let mut ord=0;
                        positions.retain(|p|{
                            while other.get(ord).is_some_and(|n|n<p) {ord+=1;}
                            other.get(ord)==Some(p)
                        });
                    }
                    Some(positions)
                } else if packed.is_some() {None} else {Self::with_access(|access| candidates(access, &cols, since))};
                let [first, $($field,)*] = cols;
                $(let mut $field = $ty::prepare($field,revision,None);)*
                let mut lead = A::prepare(first,revision,selected.as_deref());
                let mut matches = 0;
                if let Some(runs)=packed {
                    for range in runs {
                        let (ids,mut first)=A::window(&mut lead,range.offsets[0],range.len);
                        let mut offsets=range.offsets[1..].iter();
                        $(
                            let start=*offsets.next().unwrap_or_else(||unreachable!());
                            let (_,mut $field)=$ty::window(&mut $field,start,range.len);
                        )*
                        let _=&mut offsets;
                        matches+=ids.len();
                        for (row,&id) in ids.iter().enumerate() {
                            visit(id,(A::row(&mut first,row,revision),$($ty::row(&mut $field,row,revision),)*));
                        }
                    }
                    return matches;
                }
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
    pub(crate) fn query_spans(&self, terms: &[Access]) -> Option<Vec<Span>> {
        let cols: Vec<_> = terms
            .iter()
            .map(|a| self.columns.get(&a.id).map(|c| c.as_ref()))
            .collect();
        table_spans(terms, &cols)
    }

    /// Prepare a reusable table layout for direct queries outside a schedule.
    pub fn prepare_query<Q: Query>(&mut self) -> Result<QueryPlan, DuplicateComponent> {
        Q::with_access(validate)?;
        self.flush_archetypes();
        Q::with_access(|a| self.prepare_columns(a, None));
        self.query_plan::<Q>()
    }
    pub fn query_plan<Q: Query>(&self) -> Result<QueryPlan, DuplicateComponent> {
        Q::with_access(|access| {
            validate(access)?;
            if self.layout.is_some()
                && access.len() > 1
                && let Some(spans) = self.query_spans(access)
            {
                return Ok(QueryPlan {
                    driver: 0,
                    lead_rows: self.columns[&access[0].id].entities().len(),
                    candidates: spans.iter().map(|s| s.len).sum(),
                    dense_runs: Some(spans.len()),
                });
            }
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
        self.for_each_read_since::<Q>(crate::Revision::default(), visit)
    }

    /// Use a caller-owned change cursor for an immutable query.
    pub fn for_each_read_since<Q: ReadOnlyQuery>(
        &self,
        since: crate::Revision,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        Q::with_access(validate)?;
        Ok(Q::visit(Columns::shared(self, since), visit))
    }

    /// Visit a typed query outside a schedule. Reject duplicate types before
    /// taking any borrows. Returns the number of matching entities.
    pub fn for_each<Q: Query>(
        &mut self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        self.for_each_since::<Q>(crate::Revision::default(), visit)
    }

    /// Direct callers own their cursor. A foreign world starts a fresh scan.
    pub fn for_each_since<Q: Query>(
        &mut self,
        since: crate::Revision,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        let writes = Q::with_access(validate)?;
        Ok(Q::visit(Columns::local(self, writes, since), visit))
    }
}
