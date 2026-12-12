//! Language surface of intrinsic items. Each public ItemKind names a declaration.
//! Groups are composed once, without a registry of candidate spellings.
use crate::ast::Type;
use crate::builtins::{BuiltinSignature, ItemKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Binding,
    TwoWay,
    /// Read-only state with a corresponding intrinsic property.
    ReadOnly,
    /// Computed observation, with no backing visual binding.
    Output,
    /// Reserved transport between the standard library and the renderer.
    Internal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    ReadOnly,
    Effective,
    Committed,
    Offset,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingTarget {
    Action,
    ActionGroup,
    GroupValue,
    Viewport,
    Pane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyType {
    Fixed,
    ChoiceModel,
    ValueRole,
    Target(BindingTarget),
    SceneModel,
}

/// The strongest layout reuse guarantee an intrinsic binding can receive.
/// Conditional rules require evidence from the compiler and runtime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PropertyEffect {
    #[default]
    Layout,
    Paint,
    Accessibility,
    FixedText,
    FixedImage,
    WindowLayer,
}

pub struct PropertyDecl {
    effect: fn(ItemKind) -> PropertyEffect,
    pub name: &'static str,
    pub(crate) ty: fn() -> Type,
    pub access: Access,
    pub read: Option<ReadKind>,
    pub rule: PropertyType,
}
impl PropertyDecl {
    pub fn effect(&self, owner: ItemKind) -> PropertyEffect {
        (self.effect)(owner)
    }
    pub fn ty(&self) -> Type {
        (self.ty)()
    }
    pub fn bindable(&self) -> bool {
        matches!(self.access, Access::Binding | Access::TwoWay)
    }
    pub fn is_visual_binding(&self) -> bool {
        self.access != Access::Output && !matches!(self.rule, PropertyType::Target(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventParameters {
    Fixed(&'static [Type]),
    ChoiceValue,
    SceneDelegate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventRoute {
    Control,
    Pointer,
    Spatial,
    Area,
    Internal,
}

pub struct EventDecl {
    pub name: &'static str,
    pub parameters: EventParameters,
    pub labels: &'static [&'static str],
    pub result: Option<Type>,
    pub optional_tail: usize,
    pub route: EventRoute,
}

impl EventDecl {
    /// Select the supplied optional arguments. If the arity is invalid the
    /// caller diagnoses it against the minimum signature at the source span.
    pub fn fixed_parameters(&self, arity: usize) -> Option<&'static [Type]> {
        let EventParameters::Fixed(types) = self.parameters else {
            return None;
        };
        let min = types.len().saturating_sub(self.optional_tail);
        Some(if (min..=types.len()).contains(&arity) {
            &types[..arity]
        } else {
            &types[..min]
        })
    }
    pub fn parameter_labels(&self, types: &[Type]) -> Vec<String> {
        self.labels
            .iter()
            .zip(types)
            .map(|(name, ty)| {
                let ty = match ty {
                    Type::PhysicsContact3DList => "[physicscontact3d]".into(),
                    Type::StringList => "[string]".into(),
                    _ => ty.name(),
                };
                format!("{name}: {ty}")
            })
            .collect()
    }

    /// A named signature is shared by hover, snippets and the reference.
    pub fn signature(&self, types: &[Type]) -> String {
        let mut args = self.parameter_labels(types);
        if args.is_empty() {
            args.extend(types.iter().map(|ty| ty.name().into_owned()));
        }
        for arg in args.iter_mut().rev().take(self.optional_tail) {
            *arg = arg.replacen(':', "?:", 1);
        }
        let mut text = format!("{}({})", self.name, args.join(", "));
        if let Some(result) = &self.result {
            text.push_str(&format!(" -> {}", result.name()));
        }
        text
    }
}

type PropertyIndex = Box<[(crate::property::PropertyId, &'static PropertyDecl)]>;
pub struct Declaration {
    index: std::sync::OnceLock<PropertyIndex>,
    pub groups: &'static [&'static [PropertyDecl]],
    pub local: &'static [PropertyDecl],
    pub events: &'static [EventDecl],
    pub capabilities: &'static [Capability],
    pub methods: &'static [BuiltinSignature],
}

impl Declaration {
    pub fn properties(&self) -> impl Iterator<Item = &'static PropertyDecl> {
        self.groups
            .iter()
            .flat_map(|group| group.iter())
            .chain(self.local)
            .chain(
                self.has(Capability::Focusable)
                    .then_some(groups::FOCUS)
                    .into_iter()
                    .flatten(),
            )
    }
    pub fn property(&self, name: &str) -> Option<&'static PropertyDecl> {
        if self.groups.is_empty() && self.local.len() <= 8 && !self.has(Capability::Focusable) {
            return self.local.iter().find(|p| p.name == name);
        }
        self.property_by_id(crate::property::PropertyId::parse(name)?)
    }
    pub fn property_by_id(&self, id: crate::property::PropertyId) -> Option<&'static PropertyDecl> {
        // Vocabulary construction enumerates properties directly, without
        // querying this index. Store only the entries owned by this kind.
        let index = self.index.get_or_init(|| {
            let mut entries: Vec<_> = self
                .properties()
                .filter_map(|p| Some((crate::property::PropertyId::parse(p.name)?, p)))
                .collect();
            entries.sort_unstable_by_key(|(id, _)| id.index());
            entries.into_boxed_slice()
        });
        index
            .binary_search_by_key(&id.index(), |(key, _)| key.index())
            .ok()
            .map(|i| index[i].1)
    }
    pub fn read_only_type(&self, name: &str) -> Option<Type> {
        self.property(name)
            .filter(|p| matches!(p.access, Access::ReadOnly | Access::Output))
            .map(|p| p.ty())
    }
    pub fn event(&self, name: &str) -> Option<&'static EventDecl> {
        self.events.iter().find(|event| event.name == name)
    }
    pub const fn has(&self, cap: Capability) -> bool {
        let mut remaining = self.capabilities;
        while let [first, rest @ ..] = remaining {
            if *first as u8 == cap as u8 {
                return true;
            }
            remaining = rest;
        }
        false
    }
}

/// A capability attaches a family of operations. The compiler and editor
/// use the same membership, including operations with specialized lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Capability {
    Focusable,
    /// Dispatch focus requests to the mounted item and expose its state as an output.
    ForwardFocus,
    Clickable,
    ComboPopup,
    TextEditing,
    SelectableText,
    Clock,
    Window,
    GameActions,
    Navigation,
    ScrollBar,
    Viewport,
    ContentViewport,
    IndexedView,
    RowSelection,
    KeyedView,
    BatchSelection,
    TreeSelection,
    Table,
    Media,
    Sound,
    Dynamic,
    SceneRepeater,
    SceneLoader,
    Spatial,
    Camera,
    Camera2D,
    SceneView,
    WheelChoice,
}

// Optional suffixes describe reads, type resolution and update effects.
macro_rules! properties {
    ($($name:literal : $ty:ident $(($record:literal))? => $access:ident $(as $read:ident)? $(with $rule:ident $(($target:ident))?)? $(affects $effect:ident $(($($owner:ident)|+))?)?),* $(,)?) => {
        &[$(PropertyDecl {
            effect:properties!(@effect $($effect $(($($owner)|+))?)?),
            name:$name,
            ty:|| Type::$ty $(( $record.into() ))?,
            access:Access::$access,
            read:properties!(@read $access $($read)?),
            rule:properties!(@rule $($rule $(($target))?)?),
        }),*]
    };
    (@effect) => { |_| PropertyEffect::Layout };
    (@effect $effect:ident) => { |_| PropertyEffect::$effect };
    (@effect $effect:ident ($($owner:ident)|+)) => { |kind| match kind {
        $(ItemKind::$owner)|+ => PropertyEffect::$effect,
        _ => PropertyEffect::Layout,
    }};
    (@read $access:ident $read:ident) => {Some(ReadKind::$read)};
    (@read Output) => {Some(ReadKind::ReadOnly)};
    (@read ReadOnly) => {Some(ReadKind::ReadOnly)};
    (@read $other:ident) => {None};
    (@rule) => {PropertyType::Fixed};
    (@rule Target($name:ident)) => {PropertyType::Target(BindingTarget::$name)};
    (@rule $rule:ident) => {PropertyType::$rule};
}

macro_rules! events {
    ($($event:literal ($($($label:literal :)? $param:ident),*) $(-> $result:ident)? $(via $route:ident)? $(with $rule:ident)?),* $(,)?) => {
        &[$(EventDecl{
            name:$event,
            parameters:events!(@parameters [$($param),*] $($rule)?),
            labels:&[$($($label,)?)*],
            result:events!(@result $($result)?),
            route:events!(@route $($route)?),
            optional_tail:events!(@optional $($rule)?),
        }),*]
    };
    (@parameters $args:tt ChoiceValue)=>{ EventParameters::ChoiceValue };
    (@parameters $args:tt SceneDelegate)=>{ EventParameters::SceneDelegate };
    (@parameters [$($ty:ident),*] $($flag:ident)?)=>{ EventParameters::Fixed(&[$(Type::$ty),*]) };
    (@optional OptionalLast)=>{1};
    (@optional $($flag:ident)?)=>{0};
    (@result)=>{None};
    (@result $result:ident)=>{Some(Type::$result)};
    (@route)=>{EventRoute::Control};
    (@route $route:ident)=>{EventRoute::$route};
}

macro_rules! builtin_item {
    ($id:ident, [$($group:ident),* $(,)?], [$($cap:ident),* $(,)?],
     properties { $($property:tt)* }
     events { $($event:tt)* }
     $(methods $methods:expr)? ) => {
        pub(crate) static $id: Declaration = Declaration {
            index:std::sync::OnceLock::new(),
            groups:&[$(groups::$group),*],
            local:properties!($($property)*),
            events:events!($($event)*),
            capabilities:&[$(Capability::$cap),*],
            methods:builtin_item!(@methods $($methods)?),
        };
    };
    (@methods)=>{&[]};
    (@methods $methods:expr)=>{$methods};
}

builtin_item!(INTERNAL, [], [], properties {} events {});

mod groups;
pub mod methods;
mod windows;
pub(crate) use windows::*;
mod input;
pub(crate) use input::*;
mod layouts;
pub(crate) use layouts::*;
mod views;
pub(crate) use views::*;
mod pickers;
pub(crate) use pickers::*;
mod graphics;
pub(crate) use graphics::*;
mod controls;
pub(crate) use controls::*;
mod spatial;
pub(crate) use spatial::*;
