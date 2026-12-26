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
    world: &'w mut World,
    since: Revision,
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
#[doc(hidden)]
pub trait Entry: 'static {
    type State: Default + Send + Sync + 'static;
    type Item<'a>;
    fn key() -> TypeId;
    fn name() -> &'static str;
    fn available(w: &World) -> bool;
    fn mark(_: &mut World) {}
    fn fetch<'a>(value: Option<&'a mut Value>, state: &'a mut Self::State) -> Self::Item<'a>;
}
macro_rules! resource {
    ($marker:ident, $borrow:ty, $method:ident, $write:literal) => {
        impl<T: Resource> Entry for $marker<T> {
            type State = ();
            type Item<'a> = $borrow;
            fn key() -> TypeId {
                TypeId::of::<T>()
            }
            fn name() -> &'static str {
                type_name::<T>()
            }
            fn available(w: &World) -> bool {
                w.resource::<T>().is_some()
            }
            fn mark(w: &mut World) {
                if $write {
                    w.touch_resource::<T>();
                }
            }
            fn fetch<'a>(value: Option<&'a mut Value>, _: &'a mut ()) -> Self::Item<'a> {
                value
                    .and_then(|v| v.$method::<T>())
                    .unwrap_or_else(|| unreachable!("checked before injection"))
            }
        }
    };
}
resource!(Res, &'a T, downcast_ref, false);
resource!(ResMut, &'a mut T, downcast_mut, true);

impl<T: Default + Send + Sync + 'static> Entry for Local<T> {
    type State = T;
    type Item<'a> = &'a mut T;
    fn key() -> TypeId {
        TypeId::of::<Self>()
    }
    fn name() -> &'static str {
        type_name::<Self>()
    }
    fn available(_: &World) -> bool {
        true
    }
    fn fetch<'a>(_: Option<&'a mut Value>, state: &'a mut T) -> &'a mut T {
        state
    }
}

/// A tuple of injected resources and system-local state.
pub trait SystemParam: 'static {
    type Item<'a>;
    #[doc(hidden)]
    fn build(
        run: impl for<'a> FnMut(Self::Item<'a>, &mut QuerySet<'_>, &mut Commands)
        + Send
        + Sync
        + 'static,
    ) -> Result<System, DuplicateComponent>;
}
macro_rules! params {
    ($($ty:ident:$field:ident:$slot:ident),+) => {
        impl<$($ty:Entry),+> SystemParam for ($($ty,)+) {
            type Item<'a>=($($ty::Item<'a>,)+);
            fn build(mut run:impl for<'a> FnMut(Self::Item<'a>,&mut QuerySet<'_>,&mut Commands)+Send+Sync+'static)->Result<System,DuplicateComponent>{
                let keys=[$($ty::key(),)+];
                let names=[$($ty::name(),)+];
                for (i,key) in keys.iter().enumerate(){
                    if keys[..i].contains(key){return Err(DuplicateComponent(names[i]));}
                }
                $(let mut $slot=$ty::State::default();)+
                let mut since=Revision::default();
                Ok(System::write(move |w,cmd|{
                    $($ty::mark(w);)+
                    // The QuerySet exposes only component operations and
                    // cannot observe or edit the detached resource map.
                    let mut resources=std::mem::take(&mut w.resources);
                    let result=catch_unwind(AssertUnwindSafe(||{
                        let [$($field,)+]=resources.get_disjoint_mut(keys.each_ref());
                        let items=($($ty::fetch($field,&mut $slot),)+);
                        run(items,&mut QuerySet{world:w,since},cmd);
                    }));
                    w.resources=resources;
                    if let Err(payload)=result {std::panic::resume_unwind(payload);}
                    since=w.revision();
                }).run_if(|w|$($ty::available(w))&&+))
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

impl System {
    pub fn params<P: SystemParam>(
        run: impl for<'a> FnMut(P::Item<'a>, &mut QuerySet<'_>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<Self, DuplicateComponent> {
        P::build(run)
    }
    pub fn query_set(
        mut run: impl FnMut(&mut QuerySet<'_>, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        let mut since = Revision::default();
        Self::write(move |world, commands| {
            run(&mut QuerySet { world, since }, commands);
            since = world.revision();
        })
    }
    pub fn each_filtered<Q: Query, F: QueryFilter>(
        mut run: impl for<'a> FnMut(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<Self, DuplicateComponent> {
        Q::with_access(query::validate)?;
        Ok(Self::query_set(move |set, cmd| {
            let result = set.filtered::<Q, F>(|id, row| run(id, row, cmd));
            debug_assert!(result.is_ok());
        }))
    }
}
