//! Language surface of intrinsic items. Each public ItemKind names a declaration.
//! Groups are composed once, without a registry of candidate spellings.
mod behavior;
pub mod fields;
use crate::ast::Type;
use crate::builtins::{BuiltinSignature, ItemKind};
pub use behavior::{ControlBehavior, ControlState};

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
    LayoutItem,
    AccessibleLabel,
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

impl ItemKind {
    pub const fn supports_fixed_children(self) -> bool {
        // These parents measure children with the standard fixed-size rules.
        // Keep specialized controls on their existing invalidation paths.
        matches!(
            self,
            ItemKind::Window
                | ItemKind::ApplicationWindow
                | ItemKind::Rectangle
                | ItemKind::Pane
                | ItemKind::ControlFrame
                | ItemKind::HorizontalLayout
                | ItemKind::VerticalLayout
                | ItemKind::HorizontalBox
                | ItemKind::VerticalBox
                | ItemKind::GridLayout
                | ItemKind::FlexboxLayout
                | ItemKind::FlowLayout
                | ItemKind::Row
        )
    }
}

/// Permissions to skip work for *declared* property families on one item.
/// A plan is a compact set of proofs, never a summary of actual changes.
/// Both snapshots and the current geometry context must still agree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UpdatePlan(u8);

impl UpdatePlan {
    pub const NONE: Self = Self(0);

    /// Native builders know the declaration but cannot prove constant dimensions.
    pub const NATIVE: Self = Self::NONE
        .with(PropertyEffect::Paint)
        .with(PropertyEffect::Accessibility);

    const fn bit(effect: PropertyEffect) -> u8 {
        match effect {
            PropertyEffect::Layout => 0,
            PropertyEffect::Paint => 1,
            PropertyEffect::Accessibility => 2,
            PropertyEffect::FixedText => 4,
            PropertyEffect::FixedImage => 8,
            PropertyEffect::WindowLayer => 16,
        }
    }

    pub const fn with(self, effect: PropertyEffect) -> Self {
        Self(self.0 | Self::bit(effect))
    }

    pub const fn permits(self, effect: PropertyEffect) -> bool {
        self.0 & Self::bit(effect) != 0
    }

    pub const fn shared(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Encoded in generated Rust. Changes to this representation require an ABI bump.
    #[doc(hidden)]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[doc(hidden)]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }
}

/// How a visual binding becomes runtime data. Resolved once at codegen or
/// interpreter load time, independently of change tracking and evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BindingPlan {
    #[default]
    Direct,
    GameActions,
    TileStream,
    Geometry,
    ModelList,
    RandomInstances,
    Settings,
    Material,
    SceneModel,
    PreloadModel,
    PreloadMeshes,
    PreloadTextures,
    Environment,
    SkyboxTexture,
    Sky,
    Scissor,
    Lights,
    Emitters,
    ParticleModels,
    Affectors,
    EmissionTrack,
    PathPoints,
    SectionPlanes,
    FogVolumes,
    Captures,
    Uniforms,
    RenderModels,
    Effects,
    Reflections,
    Canvas,
    Combo,
    Wheel,
}

impl BindingPlan {
    pub fn resolve(kind: Option<ItemKind>, id: crate::property::PropertyId) -> Self {
        kind.and_then(|k| k.declaration().property_by_id(id))
            .map(|p| p.plan)
            .unwrap_or_default()
    }
}

/// The initial value of an input, before binding. An absent value may
/// participate in cascading or intrinsic sizing and is not a zero value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PropertyDefault {
    #[default]
    Absent,
    Bool(bool),
    Number(f64),
    Integer(i64),
    /// Resolved by the control from a model, parent or other inputs.
    Context,
    /// Only observable. There is no corresponding input slot.
    Computed,
}

/// The primitive representation passed across the scene write boundary.
/// More complex bindings use their declared converter (e.g. a prepared mesh).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneInput {
    Bool,
    Integer,
    Number,
    Dimension,
    Color,
    Brush,
    Text,
    ValueRole,
    Choice,
    Projected,
    Computed,
}

pub struct PropertyDecl {
    pub default: PropertyDefault,
    pub plan: BindingPlan,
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
    pub fn scene_input(&self) -> SceneInput {
        if !self.is_visual_binding() {
            return SceneInput::Computed;
        }
        if self.rule == PropertyType::ValueRole {
            return SceneInput::ValueRole;
        }
        if self.plan == BindingPlan::Combo {
            return SceneInput::Choice;
        }
        if self.plan != BindingPlan::Direct {
            return SceneInput::Projected;
        }
        match self.ty() {
            Type::Bool => SceneInput::Bool,
            Type::Int => SceneInput::Integer,
            Type::Float => SceneInput::Number,
            Type::Length => SceneInput::Dimension,
            Type::Color => SceneInput::Color,
            Type::Brush => SceneInput::Brush,
            Type::String => SceneInput::Text,
            _ => SceneInput::Projected,
        }
    }

    pub fn bindable(&self) -> bool {
        matches!(self.access, Access::Binding | Access::TwoWay)
    }
    /// A public scene setter exists only if no framework-owned resource
    /// or binding target has to be prepared first.
    pub fn writable_scene_input(&self) -> bool {
        self.bindable()
            && self.is_visual_binding()
            && matches!(self.plan, BindingPlan::Direct | BindingPlan::Combo)
    }
    /// Ordinary values with a statically known source representation.
    /// Open value roles and model/resource projections have their own codecs.
    pub fn typed_scene_input(&self) -> bool {
        self.writable_scene_input()
            && self.plan == BindingPlan::Direct
            && self.rule != PropertyType::ValueRole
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
    fn argument_type(ty: &Type) -> std::borrow::Cow<'static, str> {
        match ty {
            Type::StyledText => "styled-text".into(),
            Type::PhysicsContact3DList => "[physicscontact3d]".into(),
            Type::StringList => "[string]".into(),
            _ => ty.name(),
        }
    }
    pub fn parameter_labels(&self, types: &[Type]) -> Vec<String> {
        self.labels
            .iter()
            .zip(types)
            .map(|(name, ty)| format!("{name}: {}", Self::argument_type(ty)))
            .collect()
    }

    /// A named signature is shared by hover, snippets and the reference.
    pub fn signature(&self, types: &[Type]) -> String {
        let mut args = self.parameter_labels(types);
        if args.is_empty() {
            args.extend(types.iter().map(|ty| Self::argument_type(ty).into_owned()));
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

// A page holds membership bits for 64 consecutive process-local IDs. The
// number of preceding set bits selects the declaration in the packed array.
#[derive(Clone, Copy, Default)]
struct PropertyPage {
    members: u64,
    start: usize,
}
#[derive(Default)]
struct PropertyIndex {
    pages: Box<[PropertyPage]>,
    fields: Box<[&'static PropertyDecl]>,
}
impl PropertyIndex {
    fn build(decl: &Declaration) -> Self {
        let mut entries: Vec<_> = decl
            .properties()
            .filter_map(|p| Some((crate::property::PropertyId::parse(p.name)?.index(), p)))
            .collect();
        entries.sort_unstable_by_key(|(id, _)| *id);
        let Some(&(last, _)) = entries.last() else {
            return Self::default();
        };
        let mut pages = vec![PropertyPage::default(); last / 64 + 1];
        let mut fields = Vec::with_capacity(entries.len());
        for (id, field) in entries {
            let page = &mut pages[id / 64];
            if page.members == 0 {
                page.start = fields.len();
            }
            let bit = 1u64 << (id % 64);
            assert_eq!(page.members & bit, 0, "duplicate property {}", field.name);
            page.members |= bit;
            fields.push(field);
        }
        Self {
            pages: pages.into_boxed_slice(),
            fields: fields.into_boxed_slice(),
        }
    }

    #[inline]
    fn get(&self, id: usize) -> Option<&'static PropertyDecl> {
        let page = self.pages.get(id / 64)?;
        let bit = 1u64 << (id % 64);
        if page.members & bit == 0 {
            return None;
        }
        let rank = (page.members & (bit - 1)).count_ones() as usize;
        self.fields.get(page.start + rank).copied()
    }
}

pub struct Declaration {
    pub behavior: ControlBehavior,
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
            .chain(
                self.has(Capability::TextEditing)
                    .then_some(groups::EDITOR_STATE)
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
    #[inline]
    pub fn property_by_id(&self, id: crate::property::PropertyId) -> Option<&'static PropertyDecl> {
        self.index
            .get_or_init(|| PropertyIndex::build(self))
            .get(id.index())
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
    RichTextEditing,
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

// Optional suffixes describe reads, type resolution, update effects and binding plans.
macro_rules! properties {
    ($($name:literal : $ty:ident $(($record:literal))? => $access:ident $(as $read:ident)? $(with $rule:ident $(($target:ident))?)? $(affects $effect:ident $(($($owner:ident)|+))?)? $(via $plan:ident)? $(default $default:ident $(($initial:literal))?)?),* $(,)?) => {
        &[$(PropertyDecl {
            default:properties!(@default $access $($default $(($initial))?)?),
            plan:properties!(@plan $($plan)?),
            effect:properties!(@effect $($effect $(($($owner)|+))?)?),
            name:$name,
            ty:|| Type::$ty $(( $record.into() ))?,
            access:Access::$access,
            read:properties!(@read $access $($read)?),
            rule:properties!(@rule $($rule $(($target))?)?),
        }),*]
    };
    (@default $access:ident $default:ident $(($initial:literal))?) => { PropertyDefault::$default $(($initial))? };
    (@default Output) => { PropertyDefault::Computed };
    (@default $access:ident) => { PropertyDefault::Absent };
    (@plan) => {BindingPlan::Direct};
    (@plan $plan:ident) => {BindingPlan::$plan};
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
    ($id:ident => $behavior:ident, [$($group:ident),* $(,)?], [$($cap:ident),* $(,)?],
     properties { $($property:tt)* }
     events { $($event:tt)* }
     $(methods $methods:expr)? ) => {
        pub(crate) static $id: Declaration = Declaration {
            index:std::sync::OnceLock::new(),
            behavior:ControlBehavior::$behavior,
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

builtin_item!(INTERNAL => Internal, [], [], properties {} events {});

mod groups;
mod parts;
pub use parts::ControlPart;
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
