//! Explicit, typed host interfaces. There is no method discovery by address,
//! mutable world capture or dynamic library loading.
use super::*;
use std::{any::Any, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarType {
    Int,
    Float,
    Bool,
    Vector3D,
    Text,
    EntityRef,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Int(i64),
    Float(f64),
    Bool(bool),
    Vector3D([f64; 3]),
    Text(String),
    EntityRef(crate::EntityRef),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub ty: ScalarType,
}
pub trait ArgumentList: Sized {
    const TYPES: &'static [ScalarType];
    fn decode(args: &[Scalar]) -> Result<Self, EditError>;
    fn encode(self) -> Vec<Scalar>;
}
pub trait CallResult: Sized {
    const TYPE: Option<ScalarType>;
    fn encode(self) -> Result<Option<Scalar>, EditError>;
}
impl CallResult for () {
    const TYPE: Option<ScalarType> = None;
    fn encode(self) -> Result<Option<Scalar>, EditError> {
        Ok(None)
    }
}
trait Atom: Sized {
    const KIND: ScalarType;
    fn scalar(self) -> Scalar;
    fn get(value: &Scalar) -> Result<Self, EditError>;
}
macro_rules! atom {
    ($rust:ty,$variant:ident) => {
        impl Atom for $rust {
            const KIND: ScalarType = ScalarType::$variant;
            fn scalar(self) -> Scalar {
                Scalar::$variant(self)
            }
            fn get(value: &Scalar) -> Result<Self, EditError> {
                match value {
                    Scalar::$variant(v) if value.valid() => Ok(v.clone()),
                    _ => Err(EditError::InvalidValue),
                }
            }
        }
        impl CallResult for $rust {
            const TYPE: Option<ScalarType> = Some(<Self as Atom>::KIND);
            fn encode(self) -> Result<Option<Scalar>, EditError> {
                let v = self.scalar();
                if v.valid() {
                    Ok(Some(v))
                } else {
                    Err(EditError::InvalidValue)
                }
            }
        }
    };
}
atom!(i64, Int);
atom!(f64, Float);
atom!(bool, Bool);
atom!([f64; 3], Vector3D);
atom!(String, Text);
atom!(crate::EntityRef, EntityRef);
impl Scalar {
    /// Short identifiers and messages can cross an actor port. Resource
    /// references, script source and arbitrary field access remain separate.
    pub const MAX_TEXT: usize = 1024;
    pub fn valid_text(value: &str) -> bool {
        value.len() <= Self::MAX_TEXT && !value.contains('\0')
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::Float(v) => v.is_finite(),
            Self::Vector3D(v) => v.iter().all(|v| v.is_finite()),
            Self::Text(s) => Self::valid_text(s),
            _ => true,
        }
    }
}
impl ArgumentList for () {
    const TYPES: &'static [ScalarType] = &[];
    fn decode(args: &[Scalar]) -> Result<Self, EditError> {
        if args.is_empty() {
            Ok(())
        } else {
            Err(EditError::InvalidValue)
        }
    }
    fn encode(self) -> Vec<Scalar> {
        vec![]
    }
}
impl<A: Atom> ArgumentList for (A,) {
    const TYPES: &'static [ScalarType] = &[A::KIND];
    fn decode(args: &[Scalar]) -> Result<Self, EditError> {
        let [one] = args else {
            return Err(EditError::InvalidValue);
        };
        Ok((A::get(one)?,))
    }
    fn encode(self) -> Vec<Scalar> {
        vec![self.0.scalar()]
    }
}
impl<A: Atom, B: Atom> ArgumentList for (A, B) {
    const TYPES: &'static [ScalarType] = &[A::KIND, B::KIND];
    fn decode(args: &[Scalar]) -> Result<Self, EditError> {
        let [one, two] = args else {
            return Err(EditError::InvalidValue);
        };
        Ok((A::get(one)?, B::get(two)?))
    }
    fn encode(self) -> Vec<Scalar> {
        vec![self.0.scalar(), self.1.scalar()]
    }
}

trait Draft: Send {
    fn value(&self) -> &dyn Any;
    fn read(&self, path: &str) -> Option<String>;
    fn edit(&mut self, edits: &[FieldEdit<'_>]) -> Result<(), EditError>;
    fn inspect(&self) -> Inspection;
    fn stage(self: Box<Self>, origin: u64, id: Entity, pending: &mut Commands);
}
struct CopyOf<T>(T);
impl<T: Component + Reflect + Clone> Draft for CopyOf<T> {
    fn value(&self) -> &dyn Any {
        &self.0
    }
    fn read(&self, path: &str) -> Option<String> {
        self.0.read_field(document_key::<T>(path))
    }
    fn inspect(&self) -> Inspection {
        Inspection::collect(&self.0)
    }
    fn edit(&mut self, edits: &[FieldEdit<'_>]) -> Result<(), EditError> {
        let mut next = self.0.clone();
        edit_value(&mut next, edits)?;
        self.0 = next;
        Ok(())
    }
    fn stage(self: Box<Self>, origin: u64, id: Entity, pending: &mut Commands) {
        pending.defer(move |world| {
            if world.id == origin && world.has::<T>(id) {
                let _ = world.insert(id, self.0);
            }
        });
    }
}

/// An isolated component value. Only a successful live invocation can publish
/// it. A receiver created from document fields is always preview-only.
pub struct Receiver {
    owner: String,
    entity: Option<(u64, Entity)>,
    draft: Box<dyn Draft>,
    dirty: bool,
}
impl Receiver {
    pub fn read(&self, path: &str) -> Option<String> {
        self.draft.read(path)
    }
    pub fn write(&mut self, path: &str, value: &str) -> Result<(), EditError> {
        self.edit(&[FieldEdit::Set(path, value)])
    }
    /// Inspect the tentative value before committing a transaction.
    pub fn inspect(&self) -> Inspection {
        self.draft.inspect()
    }
    /// All edits must succeed before the receiver itself changes.
    pub fn edit(&mut self, edits: &[FieldEdit<'_>]) -> Result<(), EditError> {
        self.draft.edit(edits)?;
        self.dirty |= !edits.is_empty();
        Ok(())
    }
    /// Explicitly restore a captured live value. Publishing a preview receiver
    /// is always a no-op. The caller must check its world revision first.
    pub fn restore(mut self, out: &mut Commands) {
        self.dirty = true;
        self.stage(out);
    }
    pub fn stage(self, out: &mut Commands) {
        if self.dirty
            && let Some((origin, id)) = self.entity
        {
            self.draft.stage(origin, id, out);
        }
    }
}
type Invoke = dyn Fn(&dyn Any, &[Scalar]) -> Result<(Box<dyn Draft>, Option<Scalar>), EditError>
    + Send
    + Sync;
type Query = dyn Fn(&dyn Any, &[Scalar]) -> Result<Option<Scalar>, EditError> + Send + Sync;
type Route = dyn Fn(&World, &mut dyn FnMut(Entity, Vec<Scalar>)) + Send + Sync;
pub(super) type Make = fn(&str, &World, Entity) -> Result<Receiver, EditError>;
pub(super) fn receiver<T: Component + Reflect + Clone>(
    owner: &str,
    world: &World,
    id: Entity,
) -> Result<Receiver, EditError> {
    let item = world.get::<T>(id).ok_or(EditError::MissingComponent)?;
    Ok(Receiver {
        owner: owner.to_owned(),
        entity: Some((world.id, id)),
        draft: Box::new(CopyOf(item.clone())),
        dirty: false,
    })
}
type Preview = fn(&Fields) -> Result<Box<dyn Draft>, EditError>;
#[derive(Clone)]
enum Action {
    Method {
        live: Make,
        preview: Preview,
        invoke: Arc<Invoke>,
    },
    Query {
        live: Make,
        preview: Preview,
        query: Arc<Query>,
    },
    Event {
        route: Arc<Route>,
        ordered: bool,
    },
}
/// Names are unique in a registry. Parameter names are author-facing metadata.
#[derive(Clone)]
pub struct Callable {
    owner: String,
    name: String,
    params: Vec<Parameter>,
    result: Option<ScalarType>,
    action: Action,
}
impl Callable {
    pub fn owner(&self) -> &str {
        &self.owner
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn parameters(&self) -> &[Parameter] {
        &self.params
    }
    pub fn result(&self) -> Option<ScalarType> {
        self.result
    }
    pub fn is_event(&self) -> bool {
        matches!(self.action, Action::Event { .. })
    }
    /// An ordered stream is drained in producer order across recipients
    /// after their ordinary updates. Each stream retains its own order.
    pub fn is_ordered_event(&self) -> bool {
        matches!(self.action, Action::Event { ordered: true, .. })
    }
    /// A query reads the same staged receiver as a method but never
    /// schedules a write or enters the remote undo history.
    pub fn is_query(&self) -> bool {
        matches!(self.action, Action::Query { .. })
    }
    pub fn receiver(&self, world: &World, id: Entity) -> Result<Receiver, EditError> {
        let (Action::Method { live, .. } | Action::Query { live, .. }) = &self.action else {
            return Err(EditError::InvalidValue);
        };
        live(&self.owner, world, id)
    }
    pub fn preview(&self, registry: &Registry, fields: &Fields) -> Result<Receiver, EditError> {
        let (Action::Method { preview, .. } | Action::Query { preview, .. }) = &self.action else {
            return Err(EditError::InvalidValue);
        };
        let entry = registry
            .0
            .get(&self.owner)
            .ok_or(EditError::UnknownComponent)?;
        let draft = preview(entry.prepare(fields)?.as_ref())?;
        Ok(Receiver {
            owner: self.owner.clone(),
            entity: None,
            draft,
            dirty: false,
        })
    }
    pub fn invoke(
        &self,
        receiver: &mut Receiver,
        args: &[Scalar],
    ) -> Result<Option<Scalar>, EditError> {
        if receiver.owner != self.owner {
            return Err(EditError::UnknownComponent);
        }
        if let Action::Query { query, .. } = &self.action {
            return query(receiver.draft.value(), args);
        }
        let Action::Method { invoke, .. } = &self.action else {
            return Err(EditError::InvalidValue);
        };
        let (next, result) = invoke(receiver.draft.value(), args)?;
        receiver.draft = next;
        receiver.dirty = true;
        Ok(result)
    }
    /// Non-consuming view of the current fixed step, in producer order.
    pub fn events(&self, world: &World, mut visit: impl FnMut(Entity, Vec<Scalar>)) {
        if let Action::Event { route, .. } = &self.action {
            route(world, &mut visit);
        }
    }
}
impl Registry {
    pub fn callables(&self) -> impl Iterator<Item = &Callable> {
        self.1.values()
    }
    pub fn callable(&self, name: &str) -> Option<&Callable> {
        self.1.get(name)
    }
    fn expose<T: Component, A: ArgumentList>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        result: Option<ScalarType>,
        action: Action,
    ) -> Result<(), EditError> {
        if self.0.get(owner).is_none_or(|e| e.ty != TypeId::of::<T>()) {
            return Err(EditError::UnknownComponent);
        }
        if self.1.contains_key(name)
            || name.trim().is_empty()
            || params.len() != A::TYPES.len()
            || params
                .iter()
                .enumerate()
                .any(|(i, n)| n.trim().is_empty() || params[..i].contains(n))
        {
            return Err(EditError::InvalidValue);
        }
        let params = params
            .iter()
            .zip(A::TYPES)
            .map(|(name, &ty)| Parameter {
                name: (*name).into(),
                ty,
            })
            .collect();
        self.1.insert(
            name.into(),
            Callable {
                owner: owner.into(),
                name: name.into(),
                params,
                result,
                action,
            },
        );
        Ok(())
    }
    /// Register a read-only operation. It observes previous edits in the
    /// same receiver without cloning or revalidating the whole component.
    /// Queries must not cause external effects or publish interior mutations.
    pub fn register_query<T, A: ArgumentList, R: CallResult>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        method: impl Fn(&T, A) -> Result<R, EditError> + Send + Sync + 'static,
    ) -> Result<(), EditError>
    where
        T: Component + Reflect + Clone + Default,
    {
        let query = move |value: &dyn Any, args: &[Scalar]| {
            let item = value
                .downcast_ref::<T>()
                .ok_or(EditError::UnknownComponent)?;
            method(item, A::decode(args)?)?.encode()
        };
        self.expose::<T, A>(
            owner,
            name,
            params,
            R::TYPE,
            Action::Query {
                live: receiver::<T>,
                preview: |fields| Ok(Box::new(CopyOf(T::from_fields(fields)?))),
                query: Arc::new(query),
            },
        )
    }
    /// Methods operate on a detached copy. They must only modify that value
    /// and avoid external side effects, including in preview.
    pub fn register_method<T, A: ArgumentList, R: CallResult>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        method: impl Fn(&mut T, A) -> Result<R, EditError> + Send + Sync + 'static,
    ) -> Result<(), EditError>
    where
        T: Component + Reflect + Clone + Default,
    {
        let invoke = move |value: &dyn Any, args: &[Scalar]| {
            let mut item = value
                .downcast_ref::<T>()
                .ok_or(EditError::UnknownComponent)?
                .clone();
            let result = method(&mut item, A::decode(args)?)?.encode()?;
            // Native setters may have skipped the schema's range checks.
            T::from_fields(&Inspection::collect(&item).stored)?;
            Ok((Box::new(CopyOf(item)) as Box<dyn Draft>, result))
        };
        self.expose::<T, A>(
            owner,
            name,
            params,
            R::TYPE,
            Action::Method {
                live: receiver::<T>,
                preview: |fields| Ok(Box::new(CopyOf(T::from_fields(fields)?))),
                invoke: Arc::new(invoke),
            },
        )
    }
    /// Project typed ECS events to a component on one exact entity generation.
    pub fn register_event<T: Component, E: 'static, A: ArgumentList>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        project: impl Fn(&E) -> Option<(Entity, A)> + Send + Sync + 'static,
    ) -> Result<(), EditError> {
        self.expose_event::<T, E, A>(owner, name, params, false, project)
    }

    /// Like register_event, but listeners run in stream order even when
    /// two consecutive deliveries target different actor instances.
    pub fn register_ordered_event<T: Component, E: 'static, A: ArgumentList>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        project: impl Fn(&E) -> Option<(Entity, A)> + Send + Sync + 'static,
    ) -> Result<(), EditError> {
        self.expose_event::<T, E, A>(owner, name, params, true, project)
    }

    fn expose_event<T: Component, E: 'static, A: ArgumentList>(
        &mut self,
        owner: &str,
        name: &str,
        params: &[&str],
        ordered: bool,
        project: impl Fn(&E) -> Option<(Entity, A)> + Send + Sync + 'static,
    ) -> Result<(), EditError> {
        let route = move |world: &World, visit: &mut dyn FnMut(Entity, Vec<Scalar>)| {
            for event in world.current_events::<E>() {
                if let Some((id, args)) = project(event)
                    && world.has::<T>(id)
                {
                    visit(id, args.encode());
                }
            }
        };
        self.expose::<T, A>(
            owner,
            name,
            params,
            None,
            Action::Event {
                route: Arc::new(route),
                ordered,
            },
        )
    }
}
