//! Statically declared sequential queries within one scheduler job.
use super::{Access, Columns, DuplicateComponent, Query, Source, validate};
use crate::{Commands, QueryView, System, SystemParam};
use std::{marker::PhantomData, sync::Mutex};

/// A runtime-selected query may only narrow the accesses in its declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryAccessError {
    Duplicate(DuplicateComponent),
    Undeclared(&'static str),
    ReadOnly(&'static str),
}
impl std::fmt::Display for QueryAccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Duplicate(error) => std::fmt::Display::fmt(error, f),
            Self::Undeclared(name) => write!(f, "undeclared component {name}"),
            Self::ReadOnly(name) => write!(f, "read-only component {name}"),
        }
    }
}
impl std::error::Error for QueryAccessError {}

/// One to eight typed queries. Terms must be distinct within each tuple,
/// but the same column can be borrowed by multiple successive queries.
pub trait QueryList: 'static {
    #[doc(hidden)]
    fn queries() -> Vec<Vec<Access>>;
}

/// A system may revisit a view after the previous borrow ends. A view
/// cannot outlive the callback or coexist with another view of this set.
pub struct QueryViews<'w, L> {
    columns: Columns<'w>,
    indexes: &'w [Vec<usize>],
    access: &'w [Access],
    counts: &'w mut (usize, usize),
    marker: PhantomData<fn() -> L>,
}

impl<L> QueryViews<'_, L> {
    fn view<Q: Query>(&mut self, index: usize) -> QueryView<'_, Q> {
        self.project(&self.indexes[index])
    }

    /// Pick a subset or reorder terms at runtime. Validation precedes every
    /// borrow, even for a local fallback or a column with no matching rows.
    pub fn try_each<Q: Query>(
        &mut self,
        visit: impl for<'a> FnMut(crate::Entity, Q::Row<'a>),
    ) -> Result<usize, QueryAccessError> {
        Q::with_access(|terms| {
            validate(terms).map_err(QueryAccessError::Duplicate)?;
            let mut indexes = [0; 8];
            for (slot, term) in terms.iter().enumerate() {
                let index = self
                    .access
                    .iter()
                    .position(|a| a.id == term.id)
                    .ok_or(QueryAccessError::Undeclared(term.name))?;
                if term.write && !self.access[index].write {
                    return Err(QueryAccessError::ReadOnly(term.name));
                }
                indexes[slot] = index;
            }
            Ok(self.project::<Q>(&indexes[..terms.len()]).for_each(visit))
        })
    }

    fn project<'a, Q: Query>(&'a mut self, indexes: &'a [usize]) -> QueryView<'a, Q> {
        let source = match &mut self.columns.source {
            Source::World(world) => Source::World(world),
            Source::Split(slots) => Source::Projected(slots, indexes),
            _ => unreachable!("system queries use a world or a scheduler partition"),
        };
        QueryView::new(
            Columns {
                source,
                since: self.columns.since,
                revision: self.columns.revision,
            },
            self.counts,
        )
    }
}
macro_rules! query_list {
    ($($ty:ident:$name:ident:$index:literal),+) => {
        impl<$($ty:Query),+> QueryList for ($($ty,)+) {
            fn queries()->Vec<Vec<Access>>{vec![$($ty::with_access(<[Access]>::to_vec)),+]}
        }
        impl<$($ty:Query),+> QueryViews<'_,($($ty,)+)> {
            $(pub fn $name(&mut self)->QueryView<'_,$ty>{ self.view($index) })+
        }
    };
}
query_list!(A:first:0);
query_list!(A:first:0,B:second:1);
query_list!(A:first:0,B:second:1,C:third:2);
query_list!(A:first:0,B:second:1,C:third:2,D:fourth:3);
query_list!(A:first:0,B:second:1,C:third:2,D:fourth:3,E:fifth:4);
query_list!(A:first:0,B:second:1,C:third:2,D:fourth:3,E:fifth:4,F:sixth:5);
query_list!(A:first:0,B:second:1,C:third:2,D:fourth:3,E:fifth:4,F:sixth:5,G:seventh:6);
query_list!(A:first:0,B:second:1,C:third:2,D:fourth:3,E:fifth:4,F:sixth:5,G:seventh:6,H:eighth:7);

/// The split scheduler transfers each column once. Each per-query index
/// maps its original tuple order back to that union, including absent terms.
fn merge(queries: &[Vec<Access>]) -> Result<(Vec<Access>, Vec<Vec<usize>>), DuplicateComponent> {
    let mut union = Vec::<Access>::new();
    let mut indexes = Vec::with_capacity(queries.len());
    for terms in queries {
        validate(terms)?;
        let mut slots = Vec::with_capacity(terms.len());
        for &term in terms {
            let index = if let Some(i) = union.iter().position(|a| a.id == term.id) {
                union[i].write |= term.write;
                i
            } else {
                union.push(term);
                union.len() - 1
            };
            slots.push(index);
        }
        indexes.push(slots);
    }
    Ok((union, indexes))
}

impl System {
    /// Declare all queries up front so unrelated systems can run alongside.
    pub fn queries<L: QueryList>(
        mut run: impl FnMut(QueryViews<'_, L>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<Self, DuplicateComponent> {
        Self::params_for_queries::<(), L>(move |(), views, cmd| run(views, cmd))
    }
    /// Declare resources and a tuple of scoped queries. Missing required
    /// resources skip the entire invocation and preserve its change cursor.
    pub fn params_for_queries<P: SystemParam, L: QueryList>(
        run: impl for<'a, 'b> FnMut(P::Item<'a>, QueryViews<'b, L>, &mut Commands)
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, DuplicateComponent> {
        let queries = L::queries();
        let (access, indexes) = merge(&queries)?;
        let bounds = access.clone().into_boxed_slice();
        let state = Mutex::new((P::State::default(), run));
        Ok(Self::parameterized(
            P::access()?,
            access,
            Some(queries.into_boxed_slice()),
            move |columns, cmd, _, loans| {
                let mut lock = state.lock().unwrap_or_else(|e| e.into_inner());
                let (locals, callback) = &mut *lock;
                let mut counts = (0, 0);
                let views = QueryViews {
                    columns,
                    indexes: &indexes,
                    access: &bounds,
                    counts: &mut counts,
                    marker: PhantomData,
                };
                callback(P::inject(loans, locals), views, cmd);
                counts
            },
        ))
    }
}
