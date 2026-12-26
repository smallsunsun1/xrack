//! Resource injection and sequentially scoped queries. The host retains
//! ownership of resources and the schedule retains the local state.
use crate::{
    Commands, Component, DuplicateComponent, Entity, Query, QueryFilter, ReadOnlyQuery, Resource,
    Revision, System, World, query,
};
use std::{
    any::{Any, TypeId, type_name},
    marker::PhantomData,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
};

/// Borrow a world resource. The system skips a run if it is absent.
pub struct Res<T>(PhantomData<fn() -> T>);
/// Borrow a mutable resource. Injection counts as a write.
pub struct ResMut<T>(PhantomData<fn() -> T>);
/// State owned by just one system instance.
pub struct Local<T>(PhantomData<fn() -> T>);

/// Each call takes its own borrow. The callback cannot leak a query row
/// into the next query, even if both queries write the same component.
pub struct QuerySet<'w> {
    pub(crate) world: &'w mut World,
    pub(crate) since: Revision,
    pub(crate) execution: crate::Execution,
    pub(crate) runtime: Option<&'w tokio::runtime::Handle>,
}
impl QuerySet<'_> {
    pub fn get<T: Component>(&self, id: Entity) -> Option<&T> {
        self.world.get::<T>(id)
    }
    pub fn read<Q: ReadOnlyQuery>(
        &self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        self.world.for_each_read_since::<Q>(self.since, visit)
    }
    pub fn each<Q: Query>(
        &mut self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        self.world.for_each_since::<Q>(self.since, visit)
    }
    pub fn filtered<Q: Query, F: QueryFilter>(
        &mut self,
        visit: impl for<'a> FnMut(Entity, Q::Row<'a>),
    ) -> Result<usize, DuplicateComponent> {
        self.world
            .for_each_filtered_since::<Q, F>(self.since, visit)
    }
}

type Value = Box<dyn Any + Send + Sync>;
#[derive(Clone, Copy)]
#[doc(hidden)]
pub enum ResourceAccess {
    Read(TypeId),
    Write(TypeId),
    Local,
}

impl ResourceAccess {
    fn key(self) -> Option<TypeId> {
        match self {
            Self::Read(k) | Self::Write(k) => Some(k),
            Self::Local => None,
        }
    }
}

pub(crate) fn ready(world: &World, items: &[ResourceAccess]) -> bool {
    items
        .iter()
        .filter_map(|a| a.key())
        .all(|id| world.resources.contains_key(&id))
}
pub(crate) fn conflict(left: &[ResourceAccess], right: &[ResourceAccess]) -> bool {
    left.iter().any(|a| {
        right.iter().any(|b| match (a, b) {
            (ResourceAccess::Write(id), other) | (other, ResourceAccess::Write(id)) => {
                other.key() == Some(*id)
            }
            _ => false,
        })
    })
}

#[doc(hidden)]
pub enum Loan {
    Shared(TypeId, Arc<Value>),
    Unique(TypeId, Value),
    Local,
}
pub(crate) fn take(world: &mut World, plans: &[&[ResourceAccess]]) -> Vec<Vec<Loan>> {
    let mut shared = std::collections::HashMap::new();
    plans
        .iter()
        .map(|plan| {
            plan.iter()
                .map(|item| match *item {
                    ResourceAccess::Read(id) => {
                        let value = shared.entry(id).or_insert_with(|| {
                            Arc::new(
                                world
                                    .resources
                                    .remove(&id)
                                    .unwrap_or_else(|| unreachable!("resources checked")),
                            )
                        });
                        Loan::Shared(id, Arc::clone(value))
                    }
                    ResourceAccess::Write(id) => {
                        world.touch_resource_key(id);
                        Loan::Unique(
                            id,
                            world
                                .resources
                                .remove(&id)
                                .unwrap_or_else(|| unreachable!("resources checked")),
                        )
                    }
                    ResourceAccess::Local => Loan::Local,
                })
                .collect()
        })
        .collect()
}
pub(crate) fn restore(world: &mut World, loans: Vec<Loan>) {
    for loan in loans {
        match loan {
            Loan::Shared(id, shared) => {
                if let Some(value) = Arc::into_inner(shared) {
                    world.resources.insert(id, value);
                }
            }
            Loan::Unique(id, value) => {
                world.resources.insert(id, value);
            }
            Loan::Local => {}
        }
    }
}
pub(crate) fn with_loans<R>(
    w: &mut World,
    access: &[ResourceAccess],
    f: impl FnOnce(&mut World, &mut [Loan]) -> R,
) -> R {
    if access.is_empty() {
        return f(w, &mut []);
    }
    let mut loans = take(w, &[access]).pop().unwrap_or_else(|| unreachable!());
    let result = catch_unwind(AssertUnwindSafe(|| f(w, &mut loans)));
    restore(w, loans);
    result.unwrap_or_else(|error| std::panic::resume_unwind(error))
}

#[doc(hidden)]
pub trait Entry: 'static {
    type State: Default + Send + Sync + 'static;
    type Item<'a>;
    fn access() -> ResourceAccess;
    fn name() -> &'static str;
    fn fetch<'a>(value: &'a mut Loan, state: &'a mut Self::State) -> Self::Item<'a>;
}
impl<T: Resource> Entry for Res<T> {
    type State = ();
    type Item<'a> = &'a T;
    fn access() -> ResourceAccess {
        ResourceAccess::Read(TypeId::of::<T>())
    }
    fn name() -> &'static str {
        type_name::<T>()
    }
    fn fetch<'a>(value: &'a mut Loan, _: &'a mut ()) -> Self::Item<'a> {
        let Loan::Shared(_, v) = value else {
            unreachable!()
        };
        v.downcast_ref::<T>().unwrap_or_else(|| unreachable!())
    }
}
impl<T: Resource> Entry for ResMut<T> {
    type State = ();
    type Item<'a> = &'a mut T;
    fn access() -> ResourceAccess {
        ResourceAccess::Write(TypeId::of::<T>())
    }
    fn name() -> &'static str {
        type_name::<T>()
    }
    fn fetch<'a>(value: &'a mut Loan, _: &'a mut ()) -> Self::Item<'a> {
        let Loan::Unique(_, v) = value else {
            unreachable!()
        };
        v.downcast_mut::<T>().unwrap_or_else(|| unreachable!())
    }
}
impl<T: Default + Send + Sync + 'static> Entry for Local<T> {
    type State = T;
    type Item<'a> = &'a mut T;
    fn access() -> ResourceAccess {
        ResourceAccess::Local
    }
    fn name() -> &'static str {
        type_name::<Self>()
    }
    fn fetch<'a>(_: &'a mut Loan, state: &'a mut T) -> Self::Item<'a> {
        state
    }
}

pub trait SystemParam: 'static {
    type Item<'a>;
    #[doc(hidden)]
    type State: Default + Send + Sync;
    #[doc(hidden)]
    fn access() -> Result<Vec<ResourceAccess>, DuplicateComponent>;
    #[doc(hidden)]
    fn inject<'a>(slots: &'a mut [Loan], state: &'a mut Self::State) -> Self::Item<'a>;
}

impl SystemParam for () {
    type State = ();
    type Item<'a> = ();
    fn access() -> Result<Vec<ResourceAccess>, DuplicateComponent> {
        Ok(Vec::new())
    }
    fn inject<'a>(_: &'a mut [Loan], _: &'a mut ()) {}
}

macro_rules! params {
    ($($ty:ident:$field:ident:$slot:ident),+) => {
        impl<$($ty:Entry),+> SystemParam for ($($ty,)+) {
            type State=($($ty::State,)+);
            type Item<'a>=($($ty::Item<'a>,)+);
            fn access()->Result<Vec<ResourceAccess>,DuplicateComponent>{
                let plan=vec![$($ty::access(),)+];
                let names=[$($ty::name(),)+];
                for (i,item) in plan.iter().enumerate(){
                    if let Some(key)=item.key() && plan[..i].iter().any(|a|a.key()==Some(key)) {
                        return Err(DuplicateComponent(names[i]));
                    }
                }
                Ok(plan)
            }
            fn inject<'a>(values:&'a mut [Loan],state:&'a mut Self::State)->Self::Item<'a>{
                let [$($field,)+]=values else{unreachable!()};
                let ($($slot,)+)=state;
                ($($ty::fetch($field,$slot),)+)
            }
        }
    };
}
params!(A:a:sa);
params!(A:a:sa,B:b:sb);
params!(A:a:sa,B:b:sb,C:c:sc);
params!(A:a:sa,B:b:sb,C:c:sc,D:d:sd);
params!(A:a:sa,B:b:sb,C:c:sc,D:d:sd,E:e:se);
params!(A:a:sa,B:b:sb,C:c:sc,D:d:sd,E:e:se,F:f:sf);
params!(A:a:sa,B:b:sb,C:c:sc,D:d:sd,E:e:se,F:f:sf,G:g:sg);
params!(A:a:sa,B:b:sb,C:c:sc,D:d:sd,E:e:se,F:f:sf,G:g:sg,H:h:sh);

/// A statically declared query, lent for one system invocation.
/// Consuming the view prevents a second traversal from aliasing its rows.
pub struct QueryView<'w, Q: Query> {
    columns: query::Columns<'w>,
    counts: &'w mut (usize, usize),
    marker: PhantomData<Q>,
}
impl<'w, Q: Query> QueryView<'w, Q> {
    pub(crate) fn new(columns: query::Columns<'w>, counts: &'w mut (usize, usize)) -> Self {
        Self {
            columns,
            counts,
            marker: PhantomData,
        }
    }
    pub fn for_each(self, visit: impl for<'a> FnMut(Entity, Q::Row<'a>)) -> usize {
        let n = Q::visit(self.columns, visit);
        self.counts.0 += n;
        self.counts.1 += usize::from(n != 0);
        n
    }
}

impl System {
    /// Dynamic query sets remain exclusive because callers may select
    /// arbitrary component types during the invocation.
    pub fn params<P: SystemParam>(
        mut run: impl for<'a> FnMut(P::Item<'a>, &mut QuerySet<'_>, &mut Commands)
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, DuplicateComponent> {
        let plan = P::access()?;
        let required = plan.clone();
        let mut state = P::State::default();
        Ok(Self::dynamic(move |world, since, execution, runtime, cmd| {
            with_loans(world, &plan, |w, loans| {
                run(
                    P::inject(loans, &mut state),
                    &mut QuerySet {
                        world: w,
                        since,
                        execution,
                        runtime,
                    },
                    cmd,
                );
            });
        })
        .run_if(move |w| ready(w, &required)))
    }
    /// Declared component and resource access can be scheduled together
    /// with independent systems. The callback runs once, even for zero rows.
    pub fn params_for<P: SystemParam, Q: Query>(
        run: impl for<'a, 'b> FnMut(P::Item<'a>, QueryView<'b, Q>, &mut Commands)
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, DuplicateComponent> {
        Q::with_access(query::validate)?;
        let state = Mutex::new((P::State::default(), run));
        Ok(Self::parameterized(
            P::access()?,
            Q::with_access(<[query::Access]>::to_vec),
            None,
            move |columns, cmd, _, loans| {
                let mut lock = state.lock().unwrap_or_else(|e| e.into_inner());
                let (locals, callback) = &mut *lock;
                let mut counts = (0, 0);
                callback(
                    P::inject(loans, locals),
                    QueryView::new(columns, &mut counts),
                    cmd,
                );
                counts
            },
        ))
    }
    pub fn resources<P: SystemParam>(
        run: impl for<'a> FnMut(P::Item<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<Self, DuplicateComponent> {
        let state = Mutex::new((P::State::default(), run));
        Ok(Self::parameterized(
            P::access()?,
            Vec::new(),
            None,
            move |_, cmd, _, loans| {
                let mut lock = state.lock().unwrap_or_else(|e| e.into_inner());
                let (locals, callback) = &mut *lock;
                callback(P::inject(loans, locals), cmd);
                (0, 0)
            },
        ))
    }

    pub fn query_set(
        mut run: impl FnMut(&mut QuerySet<'_>, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        Self::dynamic(move |world, since, execution, runtime, commands| {
            run(
                &mut QuerySet {
                    world,
                    since,
                    execution,
                    runtime,
                },
                commands,
            );
        })
    }
    pub fn each_filtered<Q: Query, F: QueryFilter>(
        mut run: impl for<'a> FnMut(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<Self, DuplicateComponent> {
        Q::with_access(query::validate)?;
        if let Some(pattern) = F::pattern(false)
            && Q::with_access(crate::disjoint::eligible)
        {
            let access = Q::with_access(<[query::Access]>::to_vec);
            let shared = Arc::new(Mutex::new(run));
            let parallel = shared.clone();
            let kernel = crate::disjoint::Kernel::new(&access, Some(&pattern), move |part, out| {
                let mut f = parallel.lock().unwrap_or_else(|e| e.into_inner());
                Q::visit_part(part, out, |id, row, cmd| f(id, row, cmd));
            });
            if let Some(kernel) = kernel {
                return Ok(Self::structural(
                    access,
                    kernel,
                    Box::new(move |world, last, cmd| {
                        let mut f = shared.lock().unwrap_or_else(|e| e.into_inner());
                        world
                            .for_each_filtered_since::<Q, F>(last, |id, row| f(id, row, cmd))
                            .unwrap_or_else(|_| unreachable!("validated filter access"))
                    }),
                ));
            }
            return Ok(Self::query_set(move |set, cmd| {
                let mut f = shared.lock().unwrap_or_else(|e| e.into_inner());
                let result = set.filtered::<Q, F>(|id, row| f(id, row, cmd));
                debug_assert!(result.is_ok());
            }));
        }
        Ok(Self::query_set(move |set, cmd| {
            let result = set.filtered::<Q, F>(|id, row| run(id, row, cmd));
            debug_assert!(result.is_ok());
        }))
    }
}
