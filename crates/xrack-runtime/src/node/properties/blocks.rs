//! Storage shared by compiled literals, typed setters, and dynamic access.
//! A block is allocated only on its first write. Each field occupies a single
//! bit in ascending property ID order, independent of the field's default.
use super::slots::{Dimension, Geometry, SurfacePaint, TextContent};
use super::{PropertyWriter, slots::Slot};
use crate::{
    Brush, ChoiceSnapshot, Color, PropertyId as Id, PropertyRef as Ref, PropertyValue as Input,
    TextHorizontalAlignment, TextOverflow, TextVerticalAlignment, TextWrap, Value,
};
use std::rc::Rc;

pub(super) trait Block: Clone + Default {
    fn has_constant(id: Id) -> bool;
    fn slot(id: Id) -> Option<u32>;
    fn accepts(slot: u32, value: &Input) -> bool;
    fn key(slot: u32) -> Option<Id>;
    fn mask(&self) -> u64;
    fn get(&self, slot: u32) -> Option<Ref<'_>>;
    fn replace(&mut self, slot: u32, value: Option<Input>) -> Result<Option<Input>, Input>;
}

fn replace<T: Slot>(
    field: &mut T,
    empty: T,
    present: &mut u32,
    bit: u32,
    next: Option<Input>,
) -> Result<Option<Input>, Input> {
    let existed = *present & bit != 0;
    let next = if let Some(input) = next {
        let next = T::decode(input)?;
        *present |= bit;
        next
    } else {
        *present &= !bit;
        empty
    };
    let previous = std::mem::replace(field, next);
    Ok(if existed { previous.encode() } else { None })
}

pub(super) fn swap<B: Block>(
    block: &mut Option<Rc<B>>,
    slot: u32,
    value: Option<Input>,
) -> Result<Option<Input>, Input> {
    if block.is_none() && value.is_none() {
        return Ok(None);
    }
    let fields = Rc::make_mut(block.get_or_insert_with(Default::default));
    let result = fields.replace(slot, value);
    if fields.mask() == 0 {
        *block = None;
    }
    result
}

// The generator emits names for properties without specialized dispatch
// constants. Resolve these once, never serialize a process-local ID.
macro_rules! property_block {
    ($block:ident for $owner:ident
        fields { $($field:ident : $ty:ty = $initial:expr,)* }
        access { $($n:literal => [$name:ident $($parent:ident)?] $setter:ident ($input:ident) $targets:tt = $key:expr,)* }
        known { $($id:path => $index:literal,)* }
        extra { $(($pos:literal, $extra:literal),)* }
    ) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $block {
            present: u32,
            $(pub $field: $ty,)*
        }

        impl $block {
            const EMPTY: Self = Self {
                present: 0,
                $($field: $initial,)*
            };

            pub(super) const DEFAULT: &'static Self = &Self::EMPTY;

            property_block!(@extra $(($pos, $extra),)*);

            pub fn contains(&self, id: Id) -> bool {
                Self::slot(id).is_some_and(|slot| self.present & (1 << slot) != 0)
            }
        }

        impl Default for $block {
            fn default() -> Self { Self::DEFAULT.clone() }
        }

        impl Block for $block {
            #[inline(always)]
            fn has_constant(id: Id) -> bool {
                match id {
                    $($id => true,)*
                    _ => false,
                }
            }
            #[inline]
            fn slot(id: Id) -> Option<u32> {
                Some(match id {
                    $($id => $index,)*
                    _ => return property_block!(@find Self, id; $($pos),*),
                })
            }
            #[inline]
            fn accepts(slot:u32,value:&Input)->bool{
                match slot{
                    $($n=>Self::EMPTY.$($parent.)?$name.accepts(value),)*
                    _=>false,
                }
            }
            #[inline]
            fn key(slot: u32) -> Option<Id> {
                match slot {
                    $($n => $key,)*
                    _ => None,
                }
            }

            #[inline]
            fn mask(&self) -> u64 { u64::from(self.present) }

            #[inline]
            fn get(&self, slot: u32) -> Option<Ref<'_>> {
                if self.present & (1 << slot) == 0 {return None}
                match slot {
                    $($n => self.$($parent.)?$name.read(),)*
                    _ => None,
                }
            }

            fn replace(&mut self, slot: u32, value: Option<Input>) -> Result<Option<Input>,Input> {
                match slot {
                    $($n => replace(
                        &mut self.$($parent.)?$name, Self::EMPTY.$($parent.)?$name,
                        &mut self.present, 1 << slot, value,
                    ),)*
                    _ => Ok(None),
                }
            }
        }

        impl PropertyWriter<'_, $owner> {
            $(
                pub fn $setter(&mut self, value: $input) -> bool {
                    self.apply(&$targets,value)
                }
            )*
        }
    };
    (@extra) => {};
    (@extra $(($pos:literal, $extra:literal),)+) => {
        fn extras() -> &'static [(u32, Option<Id>)] {
            static KEYS: std::sync::LazyLock<Box<[(u32, Option<Id>)]>> =
                std::sync::LazyLock::new(|| Box::new([$(($pos, Id::parse($extra)),)+]));
            &KEYS
        }
        fn additional(slot: u32) -> Option<Id> {
            Self::extras().iter().find(|(n,_)| *n == slot)?.1
        }
    };
    (@find $block:ty, $id:ident; ) => { None };
    (@find $block:ty, $id:ident; $($pos:literal),+) => {
        <$block>::extras().iter().find_map(|&(slot, key)| (key == Some($id)).then_some(slot))
    };
}

// A hot field lives inline. The other fields are an ordinary COW block.
// Shift the bit positions around the inline field to preserve key order.
macro_rules! inline_field {
    ($block:ident, $rest:ident, $at:literal, $key:path, $name:ident: $ty:ty = $default:expr,$setter:ident($input:ty) $targets:tt) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $block {
            pub $name: $ty,
            rest: Option<Rc<$rest>>,
        }

        impl $block {
            pub fn style(&self) -> &$rest {
                self.rest.as_deref().unwrap_or($rest::DEFAULT)
            }
            pub fn contains(&self, id: Id) -> bool {
                if id == $key {
                    self.$name.is_some()
                } else {
                    self.style().contains(id)
                }
            }
        }

        impl Block for $block {
            #[inline(always)]
            fn has_constant(id: Id) -> bool {
                id == $key || $rest::has_constant(id)
            }
            fn slot(id: Id) -> Option<u32> {
                if id == $key {
                    Some($at)
                } else {
                    $rest::slot(id).map(|slot| slot + u32::from(id > $key))
                }
            }
            fn accepts(slot: u32, value: &Input) -> bool {
                if slot == $at {
                    <$ty>::default().accepts(value)
                } else {
                    $rest::accepts(slot - u32::from(slot > $at), value)
                }
            }
            fn key(slot: u32) -> Option<Id> {
                if slot == $at {
                    Some($key)
                } else {
                    $rest::key(slot - u32::from(slot > $at))
                }
            }
            fn mask(&self) -> u64 {
                let mask = self.style().mask();
                let low = (1_u64 << $at) - 1;
                (mask & low) | ((mask & !low) << 1) | (u64::from(self.$name.is_some()) << $at)
            }
            fn get(&self, slot: u32) -> Option<Ref<'_>> {
                if slot == $at {
                    self.$name.read()
                } else {
                    self.rest.as_deref()?.get(slot - u32::from(slot > $at))
                }
            }
            fn replace(&mut self, slot: u32, next: Option<Input>) -> Result<Option<Input>, Input> {
                if slot == $at {
                    let next = if let Some(value) = next {
                        Slot::decode(value)?
                    } else {
                        $default
                    };
                    Ok(std::mem::replace(&mut self.$name, next).encode())
                } else {
                    swap(&mut self.rest, slot - u32::from(slot > $at), next)
                }
            }
        }

        impl PropertyWriter<'_, $block> {
            pub fn $setter(&mut self, value: $input) -> bool {
                self.apply(&$targets, value)
            }
        }
    };
}

// Resolve nominal types once, while loading the binding. This list is
// generated from every declaration, including ones using sparse storage.
macro_rules! borrowed_field {
    ($ty:ty,$variant:ident) => {
        impl super::FieldValue for $ty {
            fn check_field(
                kind: crate::ItemKind,
                key: super::StaticKey,
                value: &Input,
            ) -> Result<(), super::PropertyError> {
                if matches!(value, Input::Record(_) | Input::RecordList(_))
                    && let Some(id) = key.id()
                {
                    super::InputField::resolve(kind, id).check_ref(kind, value.as_ref())?;
                }
                Ok(())
            }
            type View<'a> = &'a Self;
            fn view(value: Ref<'_>) -> Option<&Self> {
                match value {
                    Ref::$variant(v) => Some(v),
                    _ => None,
                }
            }
            fn encode_field(self) -> Option<Input> {
                Some(self.into())
            }
        }
    };
}

borrowed_field!(crate::RecordValue, Record);
borrowed_field!(crate::RecordList, RecordList);
borrowed_field!(std::sync::Arc<crate::scene3d::SceneModel>, SceneObjects);

macro_rules! nominal_inputs {
    ($($name:ident)*) => {
        $(borrowed_field!(crate::$name,$name);)*
        pub(super) fn validator(ty:&xrack_syntax::ast::Type)->Option<fn(Ref<'_>)->bool>{
            use xrack_syntax::ast::Type;
            Some(match ty {
                $(Type::$name=>|v|matches!(v,Ref::$name(_)),)*
                Type::SceneModel3D=>|v|matches!(v,Ref::SceneObjects(_)),
                Type::Image=>|v|matches!(v,Ref::Image(_)|Ref::ImageAsset(_)),
                Type::StringList=>|v|matches!(v,Ref::StringList(_)|Ref::StringModel(_)),
                Type::IntList=>|v|matches!(v,Ref::IntList(_)|Ref::IntModel(_)),
                Type::DateList=>|v|matches!(v,Ref::DateList(_)|Ref::DateModel(_)),
                _=>return None,
            })
        }
    };
}

include!(env!("XRACK_ITEM_SCHEMA"));

impl TextProperties {
    pub fn uses_label_layout(&self) -> bool {
        self.horizontal_alignment.is_some()
            || self.vertical_alignment.is_some()
            || self.overflow.is_some()
            || self.max_lines.is_some()
            || self.wrap.is_some()
    }
}
