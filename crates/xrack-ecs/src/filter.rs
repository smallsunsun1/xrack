//! Composable filters are independent of the borrowed row type.
use crate::{
    Added, Changed, Component, DuplicateComponent, Entity, Query, ReadOnlyQuery, Revision, With,
    Without, World,
    query::{self, Columns},
};
use std::marker::PhantomData;

/// Any branch may match. A plain tuple requires every branch.
pub struct Or<F>(PhantomData<fn() -> F>);
pub struct Not<F>(PhantomData<fn() -> F>);

/// Prepare one predicate per traversal so type lookups stay outside the loop.
pub trait QueryFilter: 'static {
    fn prepare(world: &World, since: Revision) -> impl Fn(Entity) -> bool + '_;
}
impl<T: Component> QueryFilter for With<T> {
    fn prepare(w: &World, _: Revision) -> impl Fn(Entity) -> bool + '_ {
        let has = w.lookup::<T>();
        move |id| has(id).is_some()
    }
}
impl<T: Component> QueryFilter for Without<T> {
    fn prepare(w: &World, _: Revision) -> impl Fn(Entity) -> bool + '_ {
        let has = w.lookup::<T>();
        move |id| has(id).is_none()
    }
}
impl<T: Component> QueryFilter for Changed<T> {
    fn prepare(w: &World, since: Revision) -> impl Fn(Entity) -> bool + '_ {
        let col = w.column::<T>();
        let value = since.for_world(w.id);
        move |id| {
            col.is_some_and(|c| {
                c.last_write > value && c.index(id).is_some_and(|i| c.changed[i] > value)
            })
        }
    }
}
impl<T: Component> QueryFilter for Added<T> {
    fn prepare(w: &World, since: Revision) -> impl Fn(Entity) -> bool + '_ {
        let col = w.column::<T>();
        let value = since.for_world(w.id);
        move |id| {
            col.is_some_and(|c| {
                c.membership > value && c.index(id).is_some_and(|i| c.added[i] > value)
            })
        }
    }
}
impl<F: QueryFilter> QueryFilter for Not<F> {
    fn prepare(w: &World, since: Revision) -> impl Fn(Entity) -> bool + '_ {
        let predicate = F::prepare(w, since);
        move |id| !predicate(id)
    }
}
macro_rules! combine {
    ($($term:ident:$name:ident),+) => {
        impl<$($term:QueryFilter),+> QueryFilter for ($($term,)+){
            fn prepare(w:&World,since:Revision)->impl Fn(Entity)->bool+'_ {
                $(let $name=$term::prepare(w,since);)+
                move|id| $($name(id))&&+
            }
        }
        impl<$($term:QueryFilter),+> QueryFilter for Or<($($term,)+)> {
            fn prepare(w:&World,since:Revision)->impl Fn(Entity)->bool+'_ {
                $(let $name=$term::prepare(w,since);)+
                move|id| $($name(id))||+
            }
        }
    }
}
combine!(A:a,B:b);
combine!(A:a,B:b,C:c);
combine!(A:a,B:b,C:c,D:d);
combine!(A:a,B:b,C:c,D:d,E:e);
combine!(A:a,B:b,C:c,D:d,E:e,F:f);
combine!(A:a,B:b,C:c,D:d,E:e,F:f,G:g);
combine!(A:a,B:b,C:c,D:d,E:e,F:f,G:g,H:h);

impl World {
    pub fn for_each_filtered<Q: Query, F: QueryFilter>(
        &mut self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        self.for_each_filtered_since::<Q, F>(Revision::default(), visit)
    }
    pub fn for_each_filtered_since<Q: Query, F: QueryFilter>(
        &mut self,
        since: Revision,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        let (lead, writes) = Q::with_access(|a| (a[0].id, query::validate(a)));
        let writes = writes?;
        let Some(column) = self.columns.get(&lead) else {
            return Ok(0);
        };
        let positions: Vec<usize> = {
            let matches = F::prepare(self, since);
            column
                .entities()
                .iter()
                .enumerate()
                .filter_map(|(i, &id)| matches(id).then_some(i))
                .collect()
        };
        if positions.is_empty() {
            return Ok(0);
        }
        Ok(Q::visit_selected(
            Columns::local(self, writes, since),
            Some(positions),
            visit,
        ))
    }
    pub fn for_each_read_filtered<Q: ReadOnlyQuery, F: QueryFilter>(
        &self,
        since: Revision,
        mut visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        let matches = F::prepare(self, since);
        let mut count = 0;
        self.for_each_read_since::<Q>(since, |id, row| {
            if matches(id) {
                count += 1;
                visit(id, row)
            }
        })?;
        Ok(count)
    }
}
