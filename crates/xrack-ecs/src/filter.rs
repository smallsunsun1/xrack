//! Composable filters are independent of the borrowed row type.
use crate::{
    Added, Changed, Component, DuplicateComponent, Entity, Query, ReadOnlyQuery, Revision, With,
    Without, World,
    query::{self, Columns},
};
use std::{any::TypeId, marker::PhantomData};

/// Disjunction of conjunctions of presence tests. Only built-in, structural
/// filters produce one. Unknown and excessively wide expressions stay serial.
#[derive(Clone)]
#[doc(hidden)]
pub struct Pattern(pub(crate) Vec<Vec<(TypeId, bool)>>);
impl Pattern {
    pub(crate) fn all() -> Self {
        Self(vec![vec![]])
    }
    fn atom<T: 'static>(present: bool) -> Self {
        Self(vec![vec![(TypeId::of::<T>(), present)]])
    }
    pub(crate) fn both(self, other: &Self) -> Option<Self> {
        let mut out = Vec::new();
        for a in &self.0 {
            for b in &other.0 {
                if !compatible(a, b) {
                    continue;
                }
                if out.len() == 64 || a.len() + b.len() > 64 {
                    return None;
                }
                let mut clause = a.clone();
                for &term in b {
                    if !clause.contains(&term) {
                        clause.push(term);
                    }
                }
                out.push(clause);
            }
        }
        Some(Self(out))
    }
    pub(crate) fn spans(&self, world: &World, terms: &[query::Access]) -> Option<Vec<query::Span>> {
        let mut spans = world.query_spans(terms)?;
        for &(id, _) in self.0.iter().flatten() {
            if world
                .columns
                .get(&id)
                .is_some_and(|c| !c.entities().is_empty() && c.runs().is_empty())
            {
                return None;
            }
        }
        spans.retain(|span| {
            self.matches(|key| {
                world.columns.get(&key).is_some_and(|col| {
                    col.runs()
                        .binary_search_by_key(&span.group, |r| r.group)
                        .is_ok()
                })
            })
        });
        Some(spans)
    }
    fn combine<const N: usize>(terms: [Self; N], any: bool) -> Option<Self> {
        if any {
            let mut result = Self(Vec::new());
            for expr in terms {
                if result.0.len() + expr.0.len() > 64 {
                    return None;
                }
                result.0.extend(expr.0);
            }
            Some(result)
        } else {
            terms.iter().try_fold(Self::all(), |a, b| a.both(b))
        }
    }
    pub(crate) fn disjoint(&self, other: &Self) -> bool {
        !self
            .0
            .iter()
            .any(|a| other.0.iter().any(|b| compatible(a, b)))
    }
    pub(crate) fn matches(&self, present: impl Fn(TypeId) -> bool) -> bool {
        self.0
            .iter()
            .any(|branch| branch.iter().all(|&(id, want)| present(id) == want))
    }
}

fn compatible(a: &[(TypeId, bool)], b: &[(TypeId, bool)]) -> bool {
    !a.iter().any(|&(id, yes)| b.contains(&(id, !yes)))
}

/// Any branch may match. A plain tuple requires every branch.
pub struct Or<F>(PhantomData<fn() -> F>);
pub struct Not<F>(PhantomData<fn() -> F>);

/// Prepare one predicate per traversal so type lookups stay outside the loop.
pub trait QueryFilter: 'static {
    #[doc(hidden)]
    fn pattern(_negated: bool) -> Option<Pattern> {
        None
    }

    fn prepare(world: &World, since: Revision) -> impl Fn(Entity) -> bool + '_;
}
impl<T: Component> QueryFilter for With<T> {
    fn pattern(negated: bool) -> Option<Pattern> {
        Some(Pattern::atom::<T>(!negated))
    }
    fn prepare(w: &World, _: Revision) -> impl Fn(Entity) -> bool + '_ {
        let has = w.lookup::<T>();
        move |id| has(id).is_some()
    }
}
impl<T: Component> QueryFilter for Without<T> {
    fn pattern(negated: bool) -> Option<Pattern> {
        Some(Pattern::atom::<T>(negated))
    }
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
    fn pattern(negated: bool) -> Option<Pattern> {
        F::pattern(!negated)
    }
    fn prepare(w: &World, since: Revision) -> impl Fn(Entity) -> bool + '_ {
        let predicate = F::prepare(w, since);
        move |id| !predicate(id)
    }
}
macro_rules! combine {
    ($($term:ident:$name:ident),+) => {
        impl<$($term:QueryFilter),+> QueryFilter for ($($term,)+){
            fn pattern(negated:bool)->Option<Pattern>{Pattern::combine([$($term::pattern(negated)?,)+],negated)}
            fn prepare(w:&World,since:Revision)->impl Fn(Entity)->bool+'_ {
                $(let $name=$term::prepare(w,since);)+
                move|id| $($name(id))&&+
            }
        }
        impl<$($term:QueryFilter),+> QueryFilter for Or<($($term,)+)> {
            fn pattern(negated:bool)->Option<Pattern>{Pattern::combine([$($term::pattern(negated)?,)+],!negated)}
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
    // Share the same structural predicate and group checks with the paired
    // executor. A stale marker column requires per-entity lookup until flush.
    fn filtered_spans<Q: Query, F: QueryFilter>(&self) -> Option<Vec<query::Span>> {
        self.layout.as_ref()?;
        let pattern = F::pattern(false)?;
        Q::with_access(|terms| pattern.spans(self, terms))
    }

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
        if let Some(spans) = self.filtered_spans::<Q, F>() {
            if spans.is_empty() {
                return Ok(0);
            }
            return Ok(Q::visit_selected(
                Columns::local(self, writes, since),
                Some(query::Selection::Packed(spans)),
                visit,
            ));
        }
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
            Some(query::Selection::Rows(positions)),
            visit,
        ))
    }
    pub fn for_each_read_filtered<Q: ReadOnlyQuery, F: QueryFilter>(
        &self,
        since: Revision,
        mut visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        if self.layout.is_some() {
            Q::with_access(query::validate)?;
            if let Some(spans) = self.filtered_spans::<Q, F>() {
                return Ok(Q::visit_selected(
                    Columns::shared(self, since),
                    Some(query::Selection::Packed(spans)),
                    visit,
                ));
            }
        }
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
