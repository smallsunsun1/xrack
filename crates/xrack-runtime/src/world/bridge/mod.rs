//! Shared checked ABI. Neither backend matches on mangled import names.
use super::*;
mod drawing;
use crate::{RecordList, RecordValue, Value};
pub use xrack_syntax::builtins::GeometryFunction;

use crate::RecordLayout;
use std::rc::Rc;
type Lookup<'a> = dyn Fn(&str, &str) -> Option<Rc<str>> + 'a;
type Name<'a> = Option<&'a Rc<str>>;
trait Wire: Sized {
    const NAMED: bool = false;
    fn write_field(self, parent: &str, key: &str, lookup: &Lookup<'_>) -> Option<Value> {
        if Self::NAMED {
            let child = lookup(parent, key).unwrap_or_default();
            self.write(Some(&child), lookup)
        } else {
            self.write(None, lookup)
        }
    }
    fn read(value: &Value) -> Option<Self>;
    fn write(self, kind: Name<'_>, lookup: &Lookup<'_>) -> Option<Value>;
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
            fn write(self, _: Name<'_>, _: &Lookup<'_>) -> Option<Value> {
                Some(Value::$variant(self))
            }
        }
    };
}
scalar!(i64, Int);
scalar!(Length, Length);
scalar!(PhysicsContact3D, PhysicsContact3D);
scalar!(PhysicsWorld3D, PhysicsWorld3D);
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
    fn write(self, _: Name<'_>, _: &Lookup<'_>) -> Option<Value> {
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
    fn write(self, _: Name<'_>, _: &Lookup<'_>) -> Option<Value> {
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
    fn write(self, _: Name<'_>, _: &Lookup<'_>) -> Option<Value> {
        Some(Value::StringModel(self.into()))
    }
}

trait NativeRecord: Wire {
    fn read_row(row: &RecordValue) -> Option<Self>;
}
impl<T: NativeRecord> Wire for Vec<T> {
    const NAMED: bool = true;
    fn read(value: &Value) -> Option<Self> {
        let Value::RecordList(list) = value else {
            return None;
        };
        list.model().try_project_snapshot(T::read_row)
    }
    fn write(self, kind: Name<'_>, lookup: &Lookup<'_>) -> Option<Value> {
        let rows = self
            .into_iter()
            .map(|v| match v.write(kind, lookup)? {
                Value::Record(r) => Some(r),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Value::RecordList(RecordList::new(kind?.clone(), rows)))
    }
}
// Compile field order once per Rust type. Only structural keys live in TLS,
// never the nominal names of a particular program or any model data.
macro_rules! record {
    ($name:ident {$($field:ident : $ty:tt => $key:literal,)*})=>{
        impl $name {
            fn wire_layout()->&'static std::thread::LocalKey<Option<RecordLayout>>{
                thread_local! {
                    static LAYOUT:Option<RecordLayout>=RecordLayout::new([$($key,)*].map(str::to_owned));
                }
                &LAYOUT
            }
        }
        impl NativeRecord for $name{
            fn read_row(row:&RecordValue)->Option<Self>{
                Self::wire_layout().with(|layout|{
                    let mut fields=layout.as_ref()?.columns(row);
                    Some(Self{$($field:Wire::read(fields.next()??)?,)*})
                })
            }
        }
        impl Wire for $name{
            const NAMED:bool=true;
            fn read(value:&Value)->Option<Self>{
                let Value::Record(r)=value else{return None;};
                Self::read_row(r)
            }
            fn write(self,kind:Name<'_>,lookup:&Lookup<'_>)->Option<Value>{
                let name=kind?;
                let values=vec![$(self.$field.write_field(name,$key,lookup)?,)*];
                Self::wire_layout().with(|layout|layout.as_ref()?.build(name.clone(),values).map(Value::Record))
            }
        }
    }
}
fn unit_variant(kind: Name<'_>, tag: i64) -> Option<Value> {
    thread_local! {
        static TAG:Option<RecordLayout>=RecordLayout::new([xrack_syntax::ast::ENUM_TAG_FIELD.to_owned()]);
    }
    TAG.with(|layout| {
        layout
            .as_ref()?
            .build(kind?.clone(), vec![Value::Int(tag)])
            .map(Value::Record)
    })
}
macro_rules! variants {
    ($name:ident { $($v:ident),* })=>{
        impl Wire for $name{
            const NAMED:bool=true;
            fn read(value:&Value)->Option<Self>{
                let Value::Record(r)=value else{return None;};
                let tag=i64::read(r.field(xrack_syntax::ast::ENUM_TAG_FIELD)?)?;
                [$(Self::$v),*].get(usize::try_from(tag).ok()?).copied()
            }
            fn write(self,kind:Name<'_>,_:&Lookup<'_>)->Option<Value>{unit_variant(kind,self as i64)}
        }
    }
}
// Tuple field names in the schema follow ast::tuple_field. Require the
// exact arity even when a raw IR client bypasses semantic analysis.
macro_rules! payload {
    ($name:ident { $($variant:ident $(($($slot:ident:$ty:ident),+))?),+ })=>{
        impl NativeRecord for $name {
            fn read_row(row:&RecordValue)->Option<Self> {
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
        }
        impl Wire for $name {
            const NAMED:bool=true;
            fn read(input:&Value)->Option<Self>{
                let Value::Record(row)=input else{return None};
                Self::read_row(row)
            }
            fn write(self,kind:Name<'_>,lookup:&Lookup<'_>)->Option<Value>{
                #[repr(i64)] enum Tag { $($variant),+ }
                let mut fields=std::collections::BTreeMap::new();
                let tag=match self {
                    $(Self::$variant $(($($slot),+))?=>{
                        $($(fields.insert(stringify!($slot).to_owned(),$slot.write(None,lookup)?);)+)?
                        Tag::$variant
                    }),+
                };
                fields.insert(xrack_syntax::ast::ENUM_TAG_FIELD.into(),Value::Int(tag as i64));
                Some(Value::Record(RecordValue::new(kind?.clone(),fields)))
            }
        }
    }
}
xrack_syntax::world_schema!(record, variants);
xrack_syntax::native_schema!(record, variants, payload);

pub use xrack_syntax::native::NativeOp;

// The dynamic adapter validates values supplied by the interpreter.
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
    fn write(self, _: Name<'_>, _: &Lookup<'_>) -> Option<Value> {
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
                (data,Some(layout.shared_name()))
            }else{(args,None)};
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
    lookup: &dyn Fn(&str, &str) -> Option<String>,
    lifetime: &crate::ComponentLifetime,
) -> Option<Value> {
    evaluate_shared(kind, args, &|r, f| lookup(r, f).map(Rc::from), lifetime)
}

/// Reuse nominal field names from the interpreter's loaded program.
#[doc(hidden)]
pub fn evaluate_shared(
    kind: GeometryFunction,
    args: &[Value],
    lookup: &Lookup<'_>,
    lifetime: &crate::ComponentLifetime,
) -> Option<Value> {
    use GeometryFunction::*;
    match (kind, args) {
        (Native(op @ (NativeOp::CanvasFreeze | NativeOp::CanvasPrefix)), args) => {
            drawing::project(op, args, lookup).or_else(|| invoke(op, args, lookup, lifetime))
        }
        (Native(op), args) => invoke(op, args, lookup, lifetime),
        (SpawnApply, [input, Value::Record(result)]) => {
            calls::spawn(lifetime, PoolRequest::read(input)?)?
                .write(Some(result.shared_name()), lookup)
        }
        (SpawnInspect, [input, Value::Record(result)]) => {
            calls::inspect(lifetime, PoolRequest::read(input)?)?
                .write(Some(result.shared_name()), lookup)
        }
        (SpawnBodies, [input, Value::Record(result), Value::PhysicsWorld3D(world)]) => {
            calls::bodies(lifetime, BodyRequest::read(input)?, world)?
                .write(Some(result.shared_name()), lookup)
        }
        (SpawnSensors, [input, Value::Record(result), Value::PhysicsWorld3D(world)]) => {
            calls::sensors(lifetime, SensorRequest::read(input)?, world)?
                .write(Some(result.shared_name()), lookup)
        }
        (WorldEncode, [value]) => WorldSnapshot::read(value)?.encode().write(None, lookup),
        (BundleEncode, [value @ Value::Record(data)]) => {
            let tokens = if data.field("stacks").is_some() {
                InventorySavePayload::read(value)?.encode()
            } else if data.field("events").is_some() {
                ObjectiveSavePayload::read(value)?.encode()
            } else {
                GameSaveBundle::read(value)?.encode()
            };
            tokens.write(None, lookup)
        }
        (WorldDecode, [tokens, Value::Record(empty)]) => {
            WorldSnapshot::decode(&Vec::<String>::read(tokens)?)
                .unwrap_or_default()
                .write(Some(empty.shared_name()), lookup)
        }
        (BundleDecode, [tokens, Value::Record(empty)]) => {
            let tokens = Vec::<String>::read(tokens)?;
            if empty.field("stacks").is_some() {
                InventorySavePayload::decode(&tokens)
                    .unwrap_or_default()
                    .write(Some(empty.shared_name()), lookup)
            } else if empty.field("events").is_some() {
                ObjectiveSavePayload::decode(&tokens)
                    .unwrap_or_default()
                    .write(Some(empty.shared_name()), lookup)
            } else {
                GameSaveBundle::decode(&tokens)
                    .unwrap_or_default()
                    .write(Some(empty.shared_name()), lookup)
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
        ) => calls::apply(
            &WorldConfig::read(config)?,
            WorldFrame::read(input)?,
            WorldRequest::read(request)?,
            sim,
        )?
        .write(Some(r.shared_name()), lookup),
        (WorldQuery, [input @ Value::Record(r), request]) => {
            calls::query(WorldFrame::read(input)?, WorldRequest::read(request)?)?
                .write(Some(r.shared_name()), lookup)
        }
        _ => None,
    }
}
