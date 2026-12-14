//! Shared checked ABI. Neither backend matches on mangled import names.
use super::*;
use crate::{RecordList, RecordValue, Value};
pub use xrack_syntax::builtins::GeometryFunction;

type Lookup<'a> = dyn Fn(&str, &str) -> Option<String> + 'a;
trait Wire: Sized {
    fn read(value: &Value) -> Option<Self>;
    fn write(self, kind: &str, lookup: &Lookup<'_>) -> Option<Value>;
}
macro_rules! scalar {
    ($ty:ty,$variant:ident) => {
        impl Wire for $ty {
            fn read(value: &Value) -> Option<Self> {
                if let Value::$variant(v) = value {
                    Some(v.clone())
                } else {
                    None
                }
            }
            fn write(self, _: &str, _: &Lookup<'_>) -> Option<Value> {
                Some(Value::$variant(self))
            }
        }
    };
}
scalar!(i64, Int);
scalar!(Length, Length);
scalar!(f64, Float);
scalar!(bool, Bool);
scalar!(String, String);
scalar!(crate::Color, Color);
scalar!(Transform2D, Transform2D);
scalar!(Font, Font);
scalar!(ImageRendering, ImageRendering);
scalar!(Brush, Brush);
scalar!(TextureData2D, TextureData2D);
impl Wire for Image {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Image(image) => Some(image.clone()),
            Value::ImageAsset(asset) => Some(asset.clone().into()),
            _ => None,
        }
    }
    fn write(self, _: &str, _: &Lookup<'_>) -> Option<Value> {
        Some(Value::Image(self))
    }
}
scalar!(Point2D, Point2D);
scalar!(Point3D, Point3D);
scalar!(Quaternion3D, Quaternion3D);
scalar!(Vector2D, Vector2D);
scalar!(Vector3D, Vector3D);

impl Wire for Vec<i64> {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::IntList(v) => Some(v.clone()),
            Value::IntModel(m) => Some(m.snapshot_field()),
            _ => None,
        }
    }
    fn write(self, _: &str, _: &Lookup<'_>) -> Option<Value> {
        Some(Value::IntModel(self.into()))
    }
}

impl Wire for Vec<String> {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::StringList(v) => Some(v.clone()),
            Value::StringModel(m) => Some(m.snapshot_field()),
            _ => None,
        }
    }
    fn write(self, _: &str, _: &Lookup<'_>) -> Option<Value> {
        Some(Value::StringModel(self.into()))
    }
}

trait NativeRecord: Wire {}
impl<T: NativeRecord> Wire for Vec<T> {
    fn read(value: &Value) -> Option<Self> {
        let Value::RecordList(list) = value else {
            return None;
        };
        list.model()
            .snapshot_field()
            .into_iter()
            .map(|v| T::read(&Value::Record(v)))
            .collect()
    }
    fn write(self, kind: &str, lookup: &Lookup<'_>) -> Option<Value> {
        let rows = self
            .into_iter()
            .map(|v| match v.write(kind, lookup)? {
                Value::Record(r) => Some(r),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Value::RecordList(RecordList::new(kind, rows)))
    }
}
macro_rules! record {
    ($name:ident {$($field:ident : $ty:tt => $key:literal,)*})=>{
        impl NativeRecord for $name {}
        impl Wire for $name{
            fn read(value:&Value)->Option<Self>{
                let Value::Record(r)=value else{return None;};
                Some(Self{$($field:Wire::read(r.field($key)?)?,)*})
            }
            fn write(self,kind:&str,lookup:&Lookup<'_>)->Option<Value>{
                let mut fields=std::collections::BTreeMap::new();
                $(fields.insert($key.into(),self.$field.write(&lookup(kind,$key).unwrap_or_default(),lookup)?);)*
                Some(Value::Record(RecordValue::new(kind,fields)))
            }
        }
    }
}
macro_rules! variants {
    ($name:ident { $($v:ident),* })=>{
        impl Wire for $name{
            fn read(value:&Value)->Option<Self>{
                let Value::Record(r)=value else{return None;};
                let tag=i64::read(r.field(xrack_syntax::ast::ENUM_TAG_FIELD)?)?;
                [$(Self::$v),*].get(tag as usize).copied()
            }
            fn write(self,kind:&str,_:&Lookup<'_>)->Option<Value>{
                let tag=xrack_syntax::ast::ENUM_TAG_FIELD;
                Some(Value::Record(RecordValue::new(kind,[(tag.into(),Value::Int(self as i64))].into())))
            }
        }
    }
}
// Tuple field names in the schema follow ast::tuple_field. Require the
// exact arity even when a raw IR client bypasses semantic analysis.
macro_rules! payload {
    ($name:ident { $($variant:ident $(($($slot:ident:$ty:ident),+))?),+ })=>{
        impl NativeRecord for $name {}
        impl Wire for $name {
            fn read(input:&Value)->Option<Self> {
                let Value::Record(row)=input else{return None};
                #[repr(i64)] enum Tag { $($variant),+ }
                let tag=i64::read(row.field(xrack_syntax::ast::ENUM_TAG_FIELD)?)?;
                match tag {
                    $(v if v==Tag::$variant as i64 => {
                        let keys:&[&str]=&[$($(stringify!($slot)),+)?];
                        if row.fields().len()!=keys.len()+1{return None}
                        Some(Self::$variant $(($(<$ty as Wire>::read(row.field(stringify!($slot))?)?),+))?)
                    },)+
                    _=>None,
                }
            }
            fn write(self,kind:&str,lookup:&Lookup<'_>)->Option<Value>{
                #[repr(i64)] enum Tag { $($variant),+ }
                let mut fields=std::collections::BTreeMap::new();
                let tag=match self {
                    $(Self::$variant $(($($slot),+))?=>{
                        $($(fields.insert(stringify!($slot).to_owned(),$slot.write("",lookup)?);)+)?
                        Tag::$variant
                    }),+
                };
                fields.insert(xrack_syntax::ast::ENUM_TAG_FIELD.into(),Value::Int(tag as i64));
                Some(Value::Record(RecordValue::new(kind,fields)))
            }
        }
    }
}
xrack_syntax::world_schema!(record, variants);
xrack_syntax::native_schema!(record, variants, payload);

impl WorldFrame {
    // A raw MLIR client can bypass the library component. Check indexed
    // references before using an externally supplied frame.
    fn coherent(&self) -> bool {
        let n = self.snapshot.items.len();
        self.slots.len() <= 2048
            && self.handles.len() == n
            && self.raw.len() == n
            && self.defaults.len() == n
            && self
                .snapshot
                .items
                .iter()
                .all(|p| (p.anchor as usize) < n && (p.parent == -1 || (p.parent as usize) < n))
            && self.entities.iter().all(|e| {
                self.handles.get(e.index as usize) == Some(&e.handle)
                    && e.handle.ticket > 0
                    && self
                        .slots
                        .get(e.handle.slot as usize)
                        .is_some_and(|s| s.active && s.ticket == e.handle.ticket)
            })
    }
}

pub use xrack_syntax::native::NativeOp;

// Scalar-only calls go directly to the Rust function in generated code.
// The interpreter and nominal record adapters use these checked conversions.
type IntList = Vec<i64>;
// Spatial queries only read a small part of a tile model. Clone the model
// handle instead of materializing a snapshot of every cell for each actor.
type IntRows = crate::VecModel<i64>;
impl Wire for IntRows {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::IntModel(model) => Some(model.clone()),
            Value::IntList(rows) => Some(rows.clone().into()),
            _ => None,
        }
    }
    fn write(self, _: &str, _: &Lookup<'_>) -> Option<Value> {
        Some(Value::IntModel(self))
    }
}
type StringList = Vec<String>;
// A component usually has one service, but several typed functions may act on
// it. Keep storage local to ComponentLifetime, allocate only the first time a
// service is used, and release the registry borrow before dispatch.
#[derive(Default)]
pub(crate) struct NativeServices {
    instances: std::cell::RefCell<Vec<std::rc::Rc<dyn std::any::Any>>>,
}

impl NativeServices {
    fn get<T: Default + 'static>(&self) -> Option<std::rc::Rc<std::cell::RefCell<T>>> {
        use std::{cell::RefCell, rc::Rc};
        let mut slots = self.instances.try_borrow_mut().ok()?;
        if let Some(slot) = slots.iter().find(|slot| slot.is::<RefCell<T>>()) {
            return slot.clone().downcast().ok();
        }
        let service = Rc::new(RefCell::new(T::default()));
        slots.push(service.clone());
        Some(service)
    }
}

impl crate::ComponentLifetime {
    /// Borrow only after evaluating all user arguments, as the interpreter does.
    #[doc(hidden)]
    pub fn with_native<T: Default + 'static, R: Default>(
        &self,
        apply: impl FnOnce(&mut T) -> R,
    ) -> R {
        let Some(slot) = self.services.get_or_init(Default::default).get::<T>() else {
            return R::default();
        };
        let Ok(mut state) = slot.try_borrow_mut() else {
            return R::default();
        };
        apply(&mut state)
    }
}

macro_rules! call_native {
    ($($variant:ident $name:literal $module:ident::$method:ident($($arg:ident:$ty:ident),*) -> $ret:ident $(@$out:ident)? $(using $service:ident)? $doc:literal;)+)=>{
        fn invoke(op:NativeOp,args:&[Value],lookup:&Lookup<'_>,lifetime:&crate::ComponentLifetime)->Option<Value>{
            let (data,layout)=if op.signature().template.is_some(){
                let (Value::Record(layout),data)=args.split_last()? else{return None;};
                (data,layout.name())
            }else{(args,"")};
            match op {
                $(NativeOp::$variant=>{
                    let [$($arg),*]=data else{return None;};
                    $(let service = lifetime.services.get_or_init(Default::default)
                        .get::<crate::native::$module::$service>()?;)?
                    let output:$ret=crate::native::$module::$method(
                        $(&mut *service.try_borrow_mut().ok()? as &mut crate::native::$module::$service,)?
                        $(<$ty as Wire>::read($arg)?),*
                    );
                    output.write(layout,lookup)
                })+
            }
        }
    }
}
xrack_syntax::native_calls!(call_native);

pub fn evaluate(
    kind: GeometryFunction,
    args: &[Value],
    lookup: &Lookup<'_>,
    lifetime: &crate::ComponentLifetime,
) -> Option<Value> {
    use GeometryFunction::*;
    let spawn = || lifetime.spawn.get_or_init(Default::default);
    match (kind, args) {
        (Native(op), args) => invoke(op, args, lookup, lifetime),
        (SpawnApply, [input, Value::Record(result)]) => {
            let ctx = spawn();
            let request = PoolRequest::read(input)?;
            let update = ctx.pool.try_borrow_mut().ok()?.apply(request);
            if update.ok {
                ctx.changed.notify();
            }
            update.write(result.name(), lookup)
        }
        (SpawnInspect, [input, Value::Record(result)]) => {
            let ctx = spawn();
            ctx.changed.track();
            let request = PoolRequest::read(input)?;
            let read = ctx.pool.try_borrow().ok()?.inspect(request);
            read.write(result.name(), lookup)
        }
        (SpawnBodies, [input, Value::Record(result), Value::PhysicsWorld3D(world)]) => {
            let request = BodyRequest::read(input)?;
            let update = spawn().bodies.try_borrow_mut().ok()?.apply(world, request);
            update.write(result.name(), lookup)
        }
        (SpawnSensors, [input, Value::Record(result), Value::PhysicsWorld3D(world)]) => {
            let request = SensorRequest::read(input)?;
            let update = spawn().sensors.try_borrow_mut().ok()?.apply(world, request);
            update.write(result.name(), lookup)
        }
        (WorldEncode, [value]) => WorldSnapshot::read(value)?.encode().write("", lookup),
        (BundleEncode, [value @ Value::Record(data)]) => {
            let tokens = if data.field("stacks").is_some() {
                InventorySavePayload::read(value)?.encode()
            } else if data.field("events").is_some() {
                ObjectiveSavePayload::read(value)?.encode()
            } else {
                GameSaveBundle::read(value)?.encode()
            };
            tokens.write("", lookup)
        }
        (WorldDecode, [tokens, Value::Record(empty)]) => {
            WorldSnapshot::decode(&Vec::<String>::read(tokens)?)
                .unwrap_or_default()
                .write(empty.name(), lookup)
        }
        (BundleDecode, [tokens, Value::Record(empty)]) => {
            let tokens = Vec::<String>::read(tokens)?;
            if empty.field("stacks").is_some() {
                InventorySavePayload::decode(&tokens)
                    .unwrap_or_default()
                    .write(empty.name(), lookup)
            } else if empty.field("events").is_some() {
                ObjectiveSavePayload::decode(&tokens)
                    .unwrap_or_default()
                    .write(empty.name(), lookup)
            } else {
                GameSaveBundle::decode(&tokens)
                    .unwrap_or_default()
                    .write(empty.name(), lookup)
            }
        }
        (
            WorldApply,
            [
                config,
                input @ Value::Record(r),
                request,
                Value::PhysicsWorld3D(sim),
            ],
        ) => {
            let mut frame = WorldFrame::read(input)?;
            if !frame.coherent() {
                return None;
            }
            frame.apply(
                &WorldConfig::read(config)?,
                sim,
                WorldRequest::read(request)?,
            );
            frame.write(r.name(), lookup)
        }
        (WorldQuery, [input @ Value::Record(r), request]) => {
            let mut frame = WorldFrame::read(input)?;
            if !frame.coherent() {
                return None;
            }
            let cmd = WorldRequest::read(request)?;
            frame.ok = frame.can_reparent(cmd.handle, cmd.owner);
            frame.relative = frame
                .relative_pose(cmd.handle, cmd.owner)
                .unwrap_or_default();
            frame.write(r.name(), lookup)
        }
        _ => None,
    }
}
