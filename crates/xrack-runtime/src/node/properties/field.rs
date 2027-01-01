//! A generated field is a typed reference to the one scene slot. The same
//! field can live in a hot block or in compact storage on a different item.
//! Outputs and projected resources have descriptors but no ordinary setter.
use super::*;
use crate::{
    Brush, ChoiceSnapshot, Image, ImageAsset, ItemData, Node, NodeBuilder, NodeEdit, Value,
    VecModel,
};
use std::marker::PhantomData;

pub enum Writable {}
pub enum ReadOnly {}
pub enum Computed {}
pub enum Projection {}

pub(super) struct Owners {
    first: ItemKind,
    accepts: fn(ItemKind) -> bool,
    materialized: fn(ItemKind) -> bool,
}

impl Owners {
    pub(super) const fn new(
        first: ItemKind,
        accepts: fn(ItemKind) -> bool,
        materialized: fn(ItemKind) -> bool,
    ) -> Self {
        Self {
            first,
            accepts,
            materialized,
        }
    }
}

pub struct SceneField<T, Access = Writable> {
    owners: &'static Owners,
    key: fn() -> PropertyKey<'static>,
    marker: PhantomData<fn() -> (T, Access)>,
}

impl<T, A> Copy for SceneField<T, A> {}
impl<T, A> Clone for SceneField<T, A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, A> SceneField<T, A> {
    pub(super) const fn new(owners: &'static Owners, key: fn() -> PropertyKey<'static>) -> Self {
        Self {
            owners,
            key,
            marker: PhantomData,
        }
    }

    #[inline]
    pub fn key(self) -> PropertyKey<'static> {
        (self.key)()
    }

    #[inline]
    pub fn supports(self, kind: ItemKind) -> bool {
        (self.owners.accepts)(kind)
    }

    fn checked_key(self, kind: ItemKind) -> Result<StaticKey, PropertyError> {
        let key = self.key();
        if !self.supports(kind) {
            return Err(PropertyError::Owner {
                expected: self.owners.first,
                actual: kind,
                name: key.name(),
            });
        }
        Ok(key)
    }
}

/// The borrowed representation is selected at generation time. In
/// particular, reading text never clones a string or constructs a Value.
pub trait FieldValue: Sized {
    type View<'a>;
    #[doc(hidden)]
    fn view(value: PropertyRef<'_>) -> Option<Self::View<'_>>;
    #[doc(hidden)]
    fn encode_field(self) -> Option<PropertyValue>;
    #[doc(hidden)]
    fn check_field(
        _kind: ItemKind,
        _key: StaticKey,
        _value: &PropertyValue,
    ) -> Result<(), PropertyError> {
        Ok(())
    }
}

/// Generated code retains the concrete expression type through the last
/// conversion. A field may allow multiple physical forms (px or percent).
#[doc(hidden)]
pub trait IntoField<T> {
    fn into_field(self) -> Option<PropertyValue>;
}
impl<T: FieldValue> IntoField<T> for T {
    #[inline]
    fn into_field(self) -> Option<PropertyValue> {
        self.encode_field()
    }
}

macro_rules! field_source{
    ($($source:ty => $field:ty),+ $(,)?)=>{$(
        impl IntoField<$field> for $source{
            #[inline]
            fn into_field(self)->Option<PropertyValue>{Some(self.into())}
        }
    )+}
}
field_source!(
    crate::Length=>Dimension,
    crate::Percent=>Dimension,
    crate::Color=>Brush,
    &str=>String,
    ImageAsset=>Image,
    VecModel<i64> => Vec<i64>,
    VecModel<String> => Vec<String>,
    VecModel<crate::Date> => Vec<crate::Date>,
);

impl<T: FieldValue> SceneField<T> {
    pub(super) fn write_checked(
        self,
        writer: &mut dyn crate::node::edit::InputSink,
        value: Option<PropertyValue>,
    ) -> Result<bool, PropertyError> {
        let owner = writer.owner();
        let key = self.checked_key(owner)?;
        if let Some(input) = &value {
            T::check_field(owner, key, input)?;
        }
        writer.checked_input(key, value)
    }
}

impl Node {
    /// Internal generated binding. Check the materialized owner, which can
    /// differ from the declaration for a delegate or a standard control.
    #[doc(hidden)]
    #[inline]
    pub fn bind_field<T: FieldValue>(
        &mut self,
        field: SceneField<T>,
        value: impl IntoField<T>,
    ) -> bool {
        use crate::node::edit::InputSink;
        let key = field.key();
        if !(field.owners.materialized)(self.kind) {
            PropertyError::Owner {
                expected: field.owners.first,
                actual: self.kind,
                name: key.name(),
            }
            .report();
            return false;
        }
        let value = value.into_field();
        if let Some(input) = &value
            && let Err(err) = T::check_field(field.owners.first, key, input)
        {
            err.report();
            return false;
        }
        self.install(key, value, false).changed
    }
}

impl ItemData {
    #[inline]
    pub fn field<T: FieldValue, A>(&self, field: SceneField<T, A>) -> Option<T::View<'_>> {
        if !field.supports(self.kind) {
            return None;
        }
        T::view(self.properties.get(field.key())?)
    }
}

macro_rules! field_writer {
    ($receiver:ty) => {
        impl $receiver {
            /// Write a generated input. A key from another receiver is an
            /// error even if the underlying Rust type happens to be identical.
            #[inline]
            pub fn set_field<T: FieldValue>(
                &mut self,
                field: SceneField<T>,
                value: T,
            ) -> Result<bool, PropertyError> {
                field.write_checked(self, value.encode_field())
            }
            pub fn clear_field<T: FieldValue>(
                &mut self,
                field: SceneField<T>,
            ) -> Result<bool, PropertyError> {
                field.write_checked(self, None)
            }
        }
    };
}
field_writer!(NodeBuilder);
field_writer!(NodeEdit<'_>);
field_writer!(Node);

macro_rules! scalar_field {
    ($ty:ty,$variant:ident) => {
        impl FieldValue for $ty {
            type View<'a> = Self;
            fn view(value: PropertyRef<'_>) -> Option<Self> {
                match value {
                    PropertyRef::$variant(v) => Some(v),
                    _ => None,
                }
            }
            fn encode_field(self) -> Option<PropertyValue> {
                Some(self.into())
            }
        }
    };
}
scalar_field!(bool, Bool);
scalar_field!(i64, Int);
scalar_field!(f64, Float);
scalar_field!(crate::Color, Color);

impl FieldValue for Dimension {
    type View<'a> = Self;
    fn view(value: PropertyRef<'_>) -> Option<Self> {
        match value {
            PropertyRef::Length(n) => Some(n.into()),
            PropertyRef::Percent(n) => Some(n.into()),
            _ => None,
        }
    }
    fn encode_field(self) -> Option<PropertyValue> {
        super::slots::Slot::encode(self)
    }
}

impl FieldValue for String {
    type View<'a> = &'a str;
    fn view(value: PropertyRef<'_>) -> Option<&str> {
        match value {
            PropertyRef::String(s) => Some(s),
            PropertyRef::StyledText(s) => Some(s.text()),
            _ => None,
        }
    }
    fn encode_field(self) -> Option<PropertyValue> {
        Some(self.into())
    }
}

impl FieldValue for Value {
    type View<'a> = PropertyRef<'a>;
    fn view(value: PropertyRef<'_>) -> Option<PropertyRef<'_>> {
        Some(value)
    }
    fn encode_field(self) -> Option<PropertyValue> {
        Some(PropertyValue::from_expression(self))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ModelRef<'a, T: 'static> {
    Rows(&'a [T]),
    Model(&'a VecModel<T>),
}

macro_rules! list_field {
    ($ty:ty,$list:ident,$model:ident) => {
        impl FieldValue for Vec<$ty> {
            type View<'a> = ModelRef<'a, $ty>;
            fn view(value: PropertyRef<'_>) -> Option<Self::View<'_>> {
                match value {
                    PropertyRef::$list(rows) => Some(ModelRef::Rows(rows)),
                    PropertyRef::$model(model) => Some(ModelRef::Model(model)),
                    _ => None,
                }
            }
            fn encode_field(self) -> Option<PropertyValue> {
                Some(self.into())
            }
        }
    };
}
list_field!(String, StringList, StringModel);
list_field!(i64, IntList, IntModel);
list_field!(crate::Date, DateList, DateModel);

// Each pair has two physical forms. Keep both when borrowing the input.
macro_rules! paired_field {
    ($ty:ty,$name:ident, $left:ident($a:ty),$right:ident($b:ty)) => {
        #[derive(Clone, Copy, Debug)]
        pub enum $name<'a> {
            $left($a),
            $right($b),
        }
        impl FieldValue for $ty {
            type View<'a> = $name<'a>;
            fn view(value: PropertyRef<'_>) -> Option<Self::View<'_>> {
                match value {
                    PropertyRef::$left(v) => Some($name::$left(v)),
                    PropertyRef::$right(v) => Some($name::$right(v)),
                    _ => None,
                }
            }
            fn encode_field(self) -> Option<PropertyValue> {
                Some(self.into())
            }
        }
    };
}
paired_field!(Brush, BrushRef, Color(crate::Color), Brush(&'a Brush));
paired_field!(
    Image,
    ImageRef,
    Image(&'a Image),
    ImageAsset(&'a ImageAsset)
);
paired_field!(
    ChoiceSnapshot,
    ChoicesRef,
    StringList(&'a [String]),
    Choice(&'a ChoiceSnapshot)
);
