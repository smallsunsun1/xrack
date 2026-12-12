use crate::{
    repeat::{Model, RepeatState, RowScope},
    *,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Weak,
};
use xrack_runtime::ItemKind;
use xrack_runtime::scene3d::{SceneLoaderTransform, SceneModel, SceneMountPlacement};
use xrack_runtime::{
    Brush, CallbackSlot, Component, ComponentLifetime, ControlAction, DragEvent, EffectfulCallback,
    EventResult, FocusEvent, GradientStop, ImagePlaybackSlot, InputProperty, InputRoute, Length,
    ListModel, Property, RangeAction, RoutedEvent, StateTiming,
};

use xrack_syntax::ast::PropertyMode;
use xrack_syntax::builtins::GAMEPAD_CHANGED;

fn read_canvas_source(
    row: &RecordValue,
) -> Option<xrack_runtime::CanvasSnapshotSource<RecordValue>> {
    let length = |name| match row.field(name)? {
        Value::Length(value) => Some(*value),
        _ => None,
    };
    let (Value::String(name), Value::Brush(background), Value::RecordList(commands)) = (
        row.field("name")?,
        row.field("background")?,
        row.field("commands")?,
    ) else {
        return None;
    };
    let item_bounds = match row.field("item-bounds") {
        Some(Value::Record(bounds)) => match (
            bounds.field("valid"),
            bounds.field("width"),
            bounds.field("height"),
            bounds.field("clip"),
        ) {
            (
                Some(Value::Bool(true)),
                Some(Value::Length(width)),
                Some(Value::Length(height)),
                Some(Value::Bool(clip)),
            ) => Some(([*width, *height], *clip)),
            _ => None,
        },
        _ => None,
    };
    let follows_layout = |name| {
        matches!(row.field("layout-axes"), Some(Value::Record(axes))
            if matches!(axes.field(name), Some(Value::Bool(true))))
    };
    Some(xrack_runtime::CanvasSnapshotSource {
        name: name.clone(),
        width: length("width")?,
        height: length("height")?,
        item_bounds,
        viewport_follows_layout: ["viewport-width", "viewport-height"].map(follows_layout),
        content_follows_layout: ["content-width", "content-height"].map(follows_layout),
        resource_directory: match row.field("resource-directory") {
            Some(Value::String(value)) => value.clone(),
            _ => String::new(),
        },
        viewport_id: match row.field("viewport-id") {
            Some(Value::String(value)) => value.clone(),
            _ => String::new(),
        },
        content_width: length("content-width")?,
        content_height: length("content-height")?,
        view_x: length("view-x")?,
        view_y: length("view-y")?,
        background: background.clone(),
        border_radius: length("border-radius")?,
        no_antialias: matches!(row.field("no-antialias"), Some(Value::Bool(true))),
        commands: commands.model().clone(),
    })
}

fn read_canvas_command(row: &RecordValue) -> Option<xrack_runtime::CanvasCommandData> {
    macro_rules! field {
        ($row:expr, $name:literal, $variant:ident) => {
            match $row.field($name)? {
                Value::$variant(value) => value.clone(),
                _ => return None,
            }
        };
    }
    let tag = |name| {
        let Value::Record(value) = row.field(name)? else {
            return None;
        };
        usize::try_from(crate::host::enum_index(value)?).ok()
    };
    let paint = |name| {
        let Value::Record(paint) = row.field(name)? else {
            return None;
        };
        let tag = field!(paint, "mode", Record);
        let mode = usize::try_from(crate::host::enum_index(&tag)?).ok()?;
        if mode == 0 {
            return Some(None);
        }
        let source = match paint.field("source")? {
            Value::Image(source) => source.clone(),
            Value::ImageAsset(source) => match source.frame(0) {
                xrack_runtime::ImageAsset::Embedded(image) => image,
                xrack_runtime::ImageAsset::Loaded(image) => xrack_runtime::Image::Loaded(image),
                xrack_runtime::ImageAsset::Animated(_) => return None,
            },
            _ => return None,
        };
        Some(Some(Box::new(xrack_runtime::CanvasPaintData {
            mode,
            brush: field!(paint, "brush", Brush),
            source,
            pixels: field!(paint, "pixels", TextureData2D),
            hatch: usize::try_from(crate::host::enum_index(&field!(paint, "hatch", Record))?)
                .ok()?,
            x: field!(paint, "x", Length),
            y: field!(paint, "y", Length),
            end_x: field!(paint, "end-x", Length),
            end_y: field!(paint, "end-y", Length),
            inner_radius: field!(paint, "inner-radius", Length),
            outer_radius: field!(paint, "outer-radius", Length),
            angle: field!(paint, "angle", Float),
        })))
    };
    let clip = field!(row, "clip", Record);
    let source = field!(row, "source-region", Record);
    let sample = field!(row, "source-sample", Record);
    let source_sample = if field!(sample, "enabled", Bool) {
        Some([
            field!(sample, "x", Float),
            field!(sample, "y", Float),
            field!(sample, "width", Float),
            field!(sample, "height", Float),
        ])
    } else {
        None
    };
    let mut inputs = xrack_runtime::CanvasCommandInputs::default();
    let dashes = match row.field("dashes")? {
        Value::IntList(values) => xrack_runtime::VecModel::from(values.clone()),
        Value::IntModel(model) => {
            inputs.track(model);
            model.clone()
        }
        _ => return None,
    };
    let clip_paths = match row.field("clip-paths")? {
        Value::StringList(values) => values.clone().into(),
        Value::StringModel(model) => {
            inputs.track(model);
            model.clone()
        }
        _ => return None,
    };
    let Value::RecordList(dash_lengths) = row.field("dash-lengths")? else {
        return None;
    };
    inputs.track(dash_lengths.model());
    let dash_lengths = dash_lengths
        .model()
        .snapshot()
        .iter()
        .map(|dash| match dash.field("length")? {
            Value::Length(length) => Some(length.0),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(xrack_runtime::CanvasCommandData {
        inputs,
        shape: tag("shape")?,
        source_sample,
        x: field!(row, "x", Length),
        y: field!(row, "y", Length),
        width: field!(row, "width", Length),
        height: field!(row, "height", Length),
        end_x: field!(row, "end-x", Length),
        end_y: field!(row, "end-y", Length),
        radius: field!(row, "radius", Length),
        fill: field!(row, "fill", Brush),
        fill_paint: paint("fill-paint")?,
        stroke_paint: paint("stroke-paint")?,
        stroke: field!(row, "stroke", Brush),
        stroke_width: field!(row, "stroke-width", Length),
        line_cap: tag("line-cap")?,
        line_join: tag("line-join")?,
        blend: tag("blend")?,
        miter_limit: field!(row, "miter-limit", Float),
        dashes,
        dash_lengths,
        dash_offset: field!(row, "dash-offset", Length),
        even_odd: field!(row, "even-odd", Bool),
        path: field!(row, "path", String),
        path_in_canvas_space: matches!(row.field("path-in-canvas-space"), Some(Value::Bool(true))),
        text: field!(row, "text", String),
        text_color: field!(row, "text-color", Color),
        font_size: field!(row, "font-size", Length),
        font_family: field!(row, "font-family", String),
        font_weight: field!(row, "font-weight", Int),
        font_italic: field!(row, "font-italic", Bool),
        font_small_caps: matches!(row.field("font-small-caps"), Some(Value::Bool(true))),
        font_oblique: matches!(row.field("font-oblique"), Some(Value::Bool(true))),
        text_outline_color: field!(row, "text-outline-color", Color),
        text_align: tag("text-align")?,
        text_baseline: tag("text-baseline")?,
        source: scene_value(row.field("source")?.clone()),
        natural_image_size: field!(row, "natural-image-size", Bool),
        pixel_data: field!(row, "pixel-data", TextureData2D),
        pixel_region: field!(row, "pixel-region", Bool),
        texture_input: field!(row, "texture-input", String),
        source_region: [
            field!(source, "x", Int),
            field!(source, "y", Int),
            field!(source, "width", Int),
            field!(source, "height", Int),
        ],
        sampling: field!(row, "sampling", ImageRendering),
        transform: field!(row, "transform", Transform2D),
        opacity: field!(row, "opacity", Float),
        clip_paths,
        shadow_color: field!(row, "shadow-color", Color),
        shadow_blur: field!(row, "shadow-blur", Length),
        shadow_x: field!(row, "shadow-x", Length),
        shadow_y: field!(row, "shadow-y", Length),
        clip: field!(clip, "enabled", Bool).then_some([
            field!(clip, "x", Length),
            field!(clip, "y", Length),
            field!(clip, "width", Length),
            field!(clip, "height", Length),
        ]),
    })
}

pub(crate) type Globals = RefCell<BTreeMap<String, Instance>>;

pub(crate) enum GlobalContext {
    Owner(Rc<Globals>),
    Member(Weak<Globals>),
}

impl GlobalContext {
    pub(crate) fn registry(&self) -> Result<Rc<Globals>> {
        match self {
            Self::Owner(registry) => Ok(registry.clone()),
            Self::Member(registry) => registry
                .upgrade()
                .ok_or_else(|| evaluation("global component tree was released")),
        }
    }
}

#[cfg(all(feature = "live-reload", unix))]
type TraceSlot = Rc<OnceCell<Rc<live_trace::Trace>>>;

pub(crate) struct State {
    #[cfg(all(feature = "live-reload", unix))]
    trace: TraceSlot,
    pub(crate) binding_lifetime: ComponentLifetime,
    program: Program,
    pub(crate) globals: GlobalContext,
    name: String,
    row: Option<RowScope>,
    repeats: RefCell<BTreeMap<String, Rc<RepeatState>>>,
    loaders: RefCell<BTreeMap<String, Rc<xrack_runtime::LoaderSlot>>>,
    external_loaders: RefCell<BTreeMap<String, Rc<xrack_runtime::ExternalLoader>>>,
    mesh_loaders: RefCell<BTreeMap<String, xrack_runtime::MeshLoader3D>>,
    dynamic_children: RefCell<BTreeMap<String, Rc<xrack_runtime::DynamicChildren>>>,
    splits: RefCell<BTreeMap<String, Rc<xrack_runtime::SplitState>>>,
    stacks: RefCell<BTreeMap<String, Rc<xrack_runtime::StackState>>>,
    timers: BTreeMap<String, xrack_runtime::TimerSlot>,
    focus: BTreeMap<String, xrack_runtime::FocusHandle>,
    button_presses: BTreeMap<String, xrack_runtime::ButtonPressHandle>,
    combo_popups: BTreeMap<String, xrack_runtime::ComboPopupHandle>,
    range_positions: BTreeMap<String, xrack_runtime::RangePositionHandle>,
    hover: RefCell<BTreeMap<String, xrack_runtime::HoverHandle>>,
    swipe_previews: RefCell<BTreeMap<String, xrack_runtime::SwipePreviewHandle>>,
    gestures: gesture::Handles,
    pointers: RefCell<BTreeMap<String, xrack_runtime::PointerHandle>>,
    pub(crate) actions: BTreeMap<String, xrack_runtime::ActionKey>,
    pub(crate) native_dialogs: BTreeMap<String, native_dialog::State>,
    pub(crate) window: Rc<xrack_runtime::WindowLifecycle>,
    pub(crate) secondary_windows: Option<secondary_window::State>,
    split_input: Cell<Option<xrack_runtime::SplitHandleInput>>,
    calendar_input: Cell<Option<xrack_runtime::CalendarCell>>,
    section_input: RefCell<Option<xrack_runtime::ListSectionInput>>,
    combo_option_input: RefCell<Option<xrack_runtime::ComboOptionInput>>,
    combo_option_renderers: RefCell<BTreeMap<String, xrack_runtime::ComboOptionRenderer>>,
    calendars: RefCell<BTreeMap<String, Rc<calendar::State>>>,
    pickers: RefCell<BTreeMap<String, Rc<picker::State>>>,
    locale: xrack_runtime::LocaleBinding,
    system_appearance: xrack_runtime::SystemAppearanceBinding,
    incoming: BTreeMap<Member, Rc<BoundInput>>,
    children: OnceCell<BTreeMap<String, Instance>>,
    values: PropertyBindings,
    selectors: Vec<SelectorState>,
    visual_cache: RefCell<VisualCache>,
    action_flags: RefCell<ActionFlagCache>,
    callbacks: BTreeMap<Member, CallbackSlot<CallbackBinding>>,
    callback_defaults: BTreeMap<Member, Property<Option<Value>>>,
    controls: BTreeMap<Member, Property<Option<Value>>>,
    pub(crate) layout: viewport::Handles,
    combo_items: RefCell<BTreeMap<String, Rc<Property<xrack_runtime::ComboItems>>>>,
    image_playback: RefCell<BTreeMap<String, Rc<ImagePlaybackSlot>>>,
    media: RefCell<BTreeMap<String, Rc<xrack_runtime::MediaSlot>>>,
    table_columns: OnceCell<Property<xrack_runtime::TableColumnWindow>>,
    scene: Property<Rc<Node>>,
    placed_scene: RefCell<Option<PlacedScene>>,
    pub(crate) error: Rc<Cell<Option<Error>>>,
    pub(crate) check_groups: RefCell<BTreeMap<String, Rc<Property<xrack_runtime::CheckState>>>>,
    pub(crate) radio_choices: RefCell<BTreeMap<String, Rc<Property<Option<(usize, usize)>>>>>,
    pub(crate) navigation_choices: RefCell<BTreeMap<String, Rc<Property<Option<usize>>>>>,
}

struct PlacedScene {
    source: Weak<Node>,
    node: Node,
}

struct CachedVisual {
    property: Rc<Property<Value>>,
    #[cfg(test)]
    group: Option<VisualCacheGroup>,
}

enum VisualCache {
    Component(Vec<Option<CachedVisual>>),
    // Each row can use a small subset of the definition's global indexes.
    Row(BTreeMap<usize, CachedVisual>),
}

impl VisualCache {
    fn new(row: bool) -> Self {
        if row {
            Self::Row(BTreeMap::new())
        } else {
            Self::Component(Vec::new())
        }
    }

    fn property(&mut self, slot: VisualSlot) -> Rc<Property<Value>> {
        let create = || CachedVisual {
            property: Rc::new(Property::default()),
            #[cfg(test)]
            group: slot.group,
        };
        let cached = match self {
            Self::Component(slots) => {
                if slot.index >= slots.len() {
                    slots.resize_with(slot.index + 1, || None);
                }
                slots[slot.index].get_or_insert_with(create)
            }
            Self::Row(slots) => slots.entry(slot.index).or_insert_with(create),
        };
        cached.property.clone()
    }

    #[cfg(test)]
    fn state(&self) -> BTreeMap<VisualCacheGroup, bool> {
        let mut state = BTreeMap::new();
        let record = |cached: &CachedVisual| {
            if let Some(group) = cached.group {
                state.insert(group, cached.property.is_dirty());
            }
        };
        match self {
            Self::Component(slots) => slots.iter().flatten().for_each(record),
            Self::Row(slots) => slots.values().for_each(record),
        }
        state
    }
}

#[derive(Default)]
struct SelectorState {
    binding: Property<i64>,
    rendered: Cell<Option<i64>>,
}

struct RenderedSelection<'a> {
    slot: &'a Cell<Option<i64>>,
    previous: Option<i64>,
}

impl Drop for RenderedSelection<'_> {
    fn drop(&mut self) {
        self.slot.set(self.previous);
    }
}

#[derive(Clone, Copy)]
struct TargetRoute<'a> {
    follow_row: bool,
    #[cfg(all(feature = "live-reload", unix))]
    inspect_instance: bool,
    input: Option<xrack_runtime::InputRoute<'a>>,
}

struct LocatedTarget<'a, 'p> {
    owner: Instance,
    element: &'a Element,
    remaining: &'p [usize],
    visibility_overridden: bool,
}

impl<'a> LocatedTarget<'a, '_> {
    fn exact(self) -> Option<(Instance, &'a Element)> {
        self.remaining
            .is_empty()
            .then_some((self.owner, self.element))
    }
}

// A declaration, its local value, and any connected input stay together
// for the lifetime of a mounted scope. Reads share the same property cell
// with named writes and with the live inspector.
struct PropertyBinding {
    definition: Rc<PropertyDef>,
    value: Property<Value>,
    input: Option<Rc<BoundInput>>,
    shadowed_by_control: bool,
}

struct PropertyBindings {
    entries: Vec<(Member, PropertyBinding)>,
    root_offset: usize,
}

impl PropertyBindings {
    fn get(&self, member: &Member) -> Option<&PropertyBinding> {
        self.get_named(&member.owner, &member.name)
    }

    fn get_named(&self, owner: &str, name: &str) -> Option<&PropertyBinding> {
        let index = self
            .entries
            .binary_search_by(|(key, _)| {
                (key.owner.as_str(), key.name.as_str()).cmp(&(owner, name))
            })
            .ok()?;
        self.entries.get(index).map(|(_, binding)| binding)
    }

    fn root_at(&self, index: usize, member: &Member) -> Option<&PropertyBinding> {
        let (key, binding) = self.entries.get(self.root_offset + index)?;
        (key == member).then_some(binding)
    }
}

type BoundInput = InputProperty<Result<Value>>;
type InstanceInputs = BTreeMap<Vec<Member>, BoundInput>;
type CallbackBinding = Rc<dyn Fn(&[Value]) -> Result<Option<Value>>>;
type InstanceCallbacks = BTreeMap<Vec<Member>, CallbackBinding>;
type ActionFlagCache = BTreeMap<Member, Rc<Property<Option<Value>>>>;

fn dynamic_handle(component: &str, id: i64) -> Value {
    Value::Record(xrack_runtime::RecordValue::new(
        format!("{component}Handle"),
        BTreeMap::from([("id".into(), Value::Int(id))]),
    ))
}

fn evaluation(message: impl Into<String>) -> Error {
    Error::Evaluation(message.into())
}

fn host_callback_arguments(args: &[Value]) -> Vec<Value> {
    args.iter()
        .map(|arg| match arg {
            Value::StringModel(model) => Value::StringList(model.snapshot_untracked()),
            Value::IntModel(model) => Value::IntList(model.snapshot_untracked()),
            Value::DateModel(model) => Value::DateList(model.snapshot_untracked()),
            Value::Hit3DList(model) => Value::Hit3DList(model.snapshot_untracked().into()),
            Value::PhysicsContact3DList(model) => {
                Value::PhysicsContact3DList(model.snapshot_untracked().into())
            }
            Value::PhysicsHit3DList(model) => {
                Value::PhysicsHit3DList(model.snapshot_untracked().into())
            }
            value => value.clone(),
        })
        .collect()
}

#[derive(Default)]
struct AllocationScope {
    row: Option<RowScope>,
    locale: Option<xrack_runtime::LocaleContext>,
}

impl Program {
    pub(crate) fn allocate_root(
        &self,
        name: &str,
        locale: Option<xrack_runtime::LocaleContext>,
    ) -> Result<Instance> {
        self.allocate_scope(
            name,
            None,
            Default::default(),
            &self.definition(name)?.root,
            AllocationScope { row: None, locale },
            &mut Vec::new(),
        )
    }

    pub(crate) fn allocate(
        &self,
        name: &str,
        parent: Option<Weak<State>>,
        incoming: InstanceInputs,
        callbacks: InstanceCallbacks,
        stack: &mut Vec<String>,
    ) -> Result<Instance> {
        let definition = self.definition(name)?;
        self.allocate_scope(
            name,
            parent,
            (incoming, callbacks),
            &definition.root,
            AllocationScope::default(),
            stack,
        )
    }

    pub(crate) fn validate_dependencies(
        &self,
        name: &str,
        visited: &mut BTreeSet<String>,
    ) -> Result<()> {
        if !visited.insert(name.to_owned()) {
            return Ok(());
        }
        self.definition(name)?
            .root
            .validate_dependencies(self, visited)
    }

    fn definition(&self, name: &str) -> Result<&Definition> {
        self.components
            .get(name)
            .ok_or_else(|| Error::Invalid(format!("unknown component {name}")))?
            .as_ref()
            .map_err(Clone::clone)
    }

    fn allocate_scope(
        &self,
        name: &str,
        parent: Option<Weak<State>>,
        (incoming, mut callbacks): (InstanceInputs, InstanceCallbacks),
        root: &Element,
        AllocationScope {
            row,
            locale: initial_locale,
        }: AllocationScope,
        stack: &mut Vec<String>,
    ) -> Result<Instance> {
        if stack.iter().any(|entry| entry == name) {
            return Err(Error::Invalid(format!("recursive component {name}")));
        }
        let definition = self.definition(name)?;
        let initialize_once = self.initialize_once && stack.is_empty();
        let visual_cache = VisualCache::new(row.is_some());
        let mut keys = BTreeSet::new();
        root.scope_keys(&mut keys);
        if row.is_none() {
            keys.insert("root");
        }
        let mut controls = BTreeMap::new();
        root.allocate_controls(&mut controls);
        let mut local = BTreeMap::new();
        let mut forwarded = BTreeMap::new();
        for (mut path, input) in incoming {
            if path.len() > 1 {
                forwarded.insert(path, input);
                continue;
            }
            let endpoint = path
                .pop()
                .ok_or_else(|| evaluation("empty instance input endpoint"))?;
            if !definition.properties.contains_key(&endpoint) && !controls.contains_key(&endpoint) {
                return Err(Error::Invalid(format!(
                    "unknown input target {}.{}",
                    endpoint.owner, endpoint.name
                )));
            }
            local.insert(endpoint, Rc::new(input.protect_binding()));
        }
        let owner = row
            .as_ref()
            .map(|scope| &scope.owner)
            .or(parent.as_ref())
            .and_then(Weak::upgrade);
        let registry = owner
            .as_ref()
            .map_or_else(|| Ok(Rc::default()), |owner| owner.globals.registry())?;
        let global = self.globals.contains_key(name);
        let globals = if global {
            GlobalContext::Member(Rc::downgrade(&registry))
        } else {
            GlobalContext::Owner(registry.clone())
        };
        let locale = owner
            .as_ref()
            .map_or_else(xrack_runtime::LocaleBinding::default, |owner| {
                owner.locale.clone()
            });
        if let Some(context) = initial_locale {
            locale.set_context(context);
        }
        let system_appearance = owner
            .as_ref()
            .map_or_else(xrack_runtime::SystemAppearanceBinding::default, |owner| {
                owner.system_appearance.clone()
            });
        let window = match (&row, &owner) {
            (Some(_), Some(owner)) => owner.window.clone(),
            _ => Rc::default(),
        };
        #[cfg(all(feature = "live-reload", unix))]
        let trace = owner
            .as_ref()
            .map_or_else(TraceSlot::default, |owner| owner.trace.clone());
        let error = owner.map_or_else(Rc::default, |owner| owner.error.clone());
        let layout = viewport::Handles::new(definition, &keys);
        let entries: Vec<_> = definition
            .properties
            .iter()
            .filter(|(member, _)| keys.contains(member.owner.as_str()))
            .map(|(member, definition)| {
                (
                    member.clone(),
                    PropertyBinding {
                        definition: Rc::clone(definition),
                        value: Property::default(),
                        input: local.get(member).cloned(),
                        shadowed_by_control: controls.contains_key(member),
                    },
                )
            })
            .collect();
        let root_offset = entries.partition_point(|(member, _)| member.owner.as_str() < "root");
        let values = PropertyBindings {
            entries,
            root_offset,
        };
        let instance = Instance(
            Rc::new(State {
                #[cfg(all(feature = "live-reload", unix))]
                trace,
                binding_lifetime: ComponentLifetime::default(),
                program: self.clone(),
                globals,
                name: name.into(),
                row,
                repeats: RefCell::default(),
                loaders: RefCell::default(),
                external_loaders: RefCell::default(),
                mesh_loaders: RefCell::default(),
                dynamic_children: RefCell::default(),
                splits: RefCell::default(),
                stacks: RefCell::default(),
                timers: definition
                    .timer_order
                    .iter()
                    .filter(|(key, _)| keys.contains(key.as_str()))
                    .map(|(key, frame_clock)| {
                        let slot = if *frame_clock {
                            xrack_runtime::TimerSlot::frame()
                        } else {
                            Default::default()
                        };
                        (key.clone(), slot)
                    })
                    .collect(),
                range_positions: definition
                    .range_position_targets
                    .iter()
                    .filter(|key| keys.contains(key.as_str()))
                    .cloned()
                    .map(|key| (key, Default::default()))
                    .collect(),
                button_presses: definition
                    .button_press_targets
                    .iter()
                    .filter(|key| keys.contains(key.as_str()))
                    .map(|key| {
                        let handle = if definition.button_animation_targets.contains(key) {
                            xrack_runtime::ButtonPressHandle::animated()
                        } else {
                            Default::default()
                        };
                        (key.clone(), handle)
                    })
                    .collect(),
                combo_popups: definition
                    .combo_popup_targets
                    .iter()
                    .map(|target| (target.clone(), xrack_runtime::ComboPopupHandle::default()))
                    .collect(),
                focus: definition
                    .focus_targets
                    .iter()
                    .filter(|key| keys.contains(key.as_str()))
                    .map(|key| {
                        let selection = definition.text_selection_targets.contains(key);
                        let commands = definition.text_command_targets.contains(key);
                        let handle =
                            xrack_runtime::FocusHandle::with_text_state(selection, commands);
                        (key.clone(), handle)
                    })
                    .collect(),
                actions: definition
                    .action_keys
                    .iter()
                    .filter(|key| keys.contains(key.as_str()))
                    .cloned()
                    .map(|key| (key, Default::default()))
                    .collect(),
                native_dialogs: definition
                    .native_dialog_keys
                    .iter()
                    .filter(|key| keys.contains(key.as_str()))
                    .cloned()
                    .map(|key| (key, Default::default()))
                    .collect(),
                window,
                secondary_windows: secondary_window::State::new(&root.secondary_windows),
                hover: RefCell::default(),
                swipe_previews: RefCell::default(),
                gestures: gesture::Handles::default(),
                pointers: RefCell::default(),
                split_input: Cell::default(),
                calendar_input: Cell::default(),
                section_input: RefCell::default(),
                combo_option_input: RefCell::default(),
                combo_option_renderers: RefCell::default(),
                calendars: RefCell::default(),
                pickers: RefCell::default(),
                locale,
                system_appearance,
                incoming: local,
                children: OnceCell::new(),
                values,
                selectors: definition
                    .selectors
                    .iter()
                    .map(|_| SelectorState::default())
                    .collect(),
                visual_cache: RefCell::new(visual_cache),
                action_flags: RefCell::default(),
                callbacks: definition
                    .callbacks
                    .keys()
                    .filter(|member| keys.contains(member.owner.as_str()))
                    .cloned()
                    .map(|member| (member, CallbackSlot::default()))
                    .collect(),
                callback_defaults: definition
                    .callbacks
                    .iter()
                    .filter(|(member, function)| {
                        function.cache_default && keys.contains(member.owner.as_str())
                    })
                    .map(|(member, _)| (member.clone(), Property::default()))
                    .collect(),
                controls,
                layout,
                combo_items: RefCell::default(),
                image_playback: RefCell::default(),
                media: RefCell::default(),
                table_columns: OnceCell::new(),
                scene: Property::default(),
                placed_scene: RefCell::default(),
                check_groups: RefCell::default(),
                radio_choices: RefCell::default(),
                navigation_choices: RefCell::default(),
                error,
            }),
            None,
        );
        for (path, member) in &definition.callback_defaults {
            if keys.contains(member.owner.as_str()) {
                callbacks.entry(path.clone()).or_insert_with(|| {
                    instance.bind_callback(definition.callbacks[member].clone())
                });
            }
        }
        let build = xrack_runtime::LoaderBuild::current();
        let pending_children = build
            .as_ref()
            .map(|_| Rc::<RefCell<BTreeMap<String, Instance>>>::default());
        let mut children = BTreeMap::new();
        stack.push(name.into());
        let sampling_navigation_page = instance.0.row.as_ref().is_some_and(|row| row.sampled)
            && matches!(
                root.visual,
                Visual::Builtin(ItemKind::SwipePage | ItemKind::Tab | ItemKind::StackItem)
            );
        let result = if sampling_navigation_page {
            Ok(())
        } else {
            root.visit_child_allocations(
                &instance,
                &mut forwarded,
                &mut callbacks,
                &mut |key, component, incoming, handlers| {
                    let parent = Rc::downgrade(&instance.0);
                    if let (Some(build), Some(pending)) = (&build, &pending_children) {
                        let program = self.clone();
                        let key = key.to_owned();
                        let component = component.to_owned();
                        let pending = pending.clone();
                        let mut stack = stack.clone();
                        build.enqueue(move || {
                            if parent.strong_count() != 0 {
                                let child = program
                                    .allocate(
                                        &component,
                                        Some(parent),
                                        incoming,
                                        handlers,
                                        &mut stack,
                                    )
                                    .map_err(|error| error.to_string())?;
                                pending.borrow_mut().insert(key, child);
                            }
                            Ok(())
                        });
                    } else {
                        let child =
                            self.allocate(component, Some(parent), incoming, handlers, stack)?;
                        children.insert(key.to_owned(), child);
                    }
                    Ok(())
                },
            )
        };
        stack.pop();
        result?;
        if let Some((path, _)) = forwarded.first_key_value() {
            let member = &path[0];
            return Err(Error::Invalid(format!(
                "unknown input target {}.{}",
                member.owner, member.name
            )));
        }
        let deferred = build.is_some();
        if let (Some(build), Some(pending)) = (build, pending_children) {
            let parent = Rc::downgrade(&instance.0);
            build.complete(move || {
                if let Some(parent) = parent.upgrade() {
                    assert!(parent.children.set(pending.take()).is_ok());
                    if initialize_once {
                        Instance::from_state(parent)
                            .initialize_allocated_graph()
                            .map_err(|error| error.to_string())?;
                    }
                }
                Ok(())
            });
        } else {
            assert!(instance.0.children.set(children).is_ok());
        }
        for (mut path, callback) in callbacks {
            let member = path
                .pop()
                .ok_or_else(|| evaluation("empty instance callback endpoint"))?;
            if !path.is_empty() {
                return Err(evaluation(format!(
                    "unknown callback instance {}",
                    path[0].owner
                )));
            }
            let slot = instance.0.callbacks.get(&member).ok_or_else(|| {
                evaluation(format!("unknown callback {}.{}", member.owner, member.name))
            })?;
            slot.set(callback);
        }
        root.bind_viewport_offsets(&instance);
        if global {
            registry.borrow_mut().insert(name.into(), instance.clone());
        }
        if initialize_once && !deferred {
            instance.initialize_allocated_graph()?;
        }
        Ok(instance)
    }
}

impl Element {
    fn validate_dependencies(
        &self,
        program: &Program,
        visited: &mut BTreeSet<String>,
    ) -> Result<()> {
        if let Visual::Instance { component, .. } = &self.visual {
            program.validate_dependencies(component, visited)?;
        }
        for child in self.owned_children() {
            child.validate_dependencies(program, visited)?;
        }
        Ok(())
    }

    pub(crate) fn owned_children(&self) -> impl Iterator<Item = &Self> {
        self.children
            .iter()
            .chain(&self.timers)
            .chain(&self.sound_effects)
            .chain(&self.commands)
            .chain(&self.native_dialogs)
            .chain(&self.secondary_windows)
            .chain(&self.scene_repeaters)
            .chain(&self.scene_loaders)
            .chain(&self.mesh_loaders)
            .chain(self.day_cell.as_deref())
    }

    fn scope_keys<'a>(&'a self, keys: &mut BTreeSet<&'a str>) {
        keys.insert(&self.key);
        for child in self.owned_children().filter(|child| child.repeat.is_none()) {
            child.scope_keys(keys);
        }
    }

    fn visit_child_allocations(
        &self,
        parent: &Instance,
        forwarded: &mut InstanceInputs,
        callbacks: &mut InstanceCallbacks,
        allocate: &mut impl FnMut(&str, &str, InstanceInputs, InstanceCallbacks) -> Result<()>,
    ) -> Result<()> {
        if let Visual::Instance { component, inputs } = &self.visual {
            let incoming = self.child_inputs(parent, inputs, forwarded);
            let mut handlers: InstanceCallbacks = self
                .instance_handlers
                .iter()
                .map(|(path, function)| (path.clone(), parent.bind_callback(function.clone())))
                .collect();
            for (mut path, callback) in
                callbacks.extract_if(.., |path, _| path.len() > 1 && path[0].owner == self.key)
            {
                path.remove(0);
                handlers.insert(path, callback);
            }
            allocate(&self.key, component, incoming, handlers)?;
        }
        for element in self.owned_children().filter(|child| child.repeat.is_none()) {
            element.visit_child_allocations(parent, forwarded, callbacks, allocate)?;
        }
        Ok(())
    }

    fn child_inputs(
        &self,
        parent: &Instance,
        inputs: &BTreeMap<String, Input>,
        forwarded: &mut InstanceInputs,
    ) -> InstanceInputs {
        let mut bindings: InstanceInputs = inputs
            .values()
            .filter_map(|input| {
                let source = input.source.as_ref()?;
                Some((input.endpoint.clone(), parent.bind_input(source)))
            })
            .collect();
        for (mut path, input) in forwarded.extract_if(.., |path, _| path[0].owner == self.key) {
            path.remove(0);
            bindings.insert(path, input);
        }
        for input in inputs.values().filter(|input| !input.cases.is_empty()) {
            let key = input.endpoint.clone();
            let base = bindings.remove(&key).unwrap_or_default();
            let cases = input.cases.clone();
            let owner = Rc::downgrade(&parent.0);
            let state = base.with_state(move || {
                let owner = owner.upgrade()?;
                owner.binding_lifetime.track();
                match Instance(owner, None).state_value(&cases) {
                    Ok(value) => value.map(Ok),
                    Err(error) => Some(Err(error)),
                }
            });
            bindings.insert(key, state.protect_binding());
        }
        bindings
    }

    pub(crate) fn selection_property(&self) -> &'static str {
        if self.links.contains_key("current-value")
            || self
                .bindings
                .iter()
                .any(|binding| binding.name == "current-value")
        {
            "current-value"
        } else {
            "current-index"
        }
    }

    fn has_check_state(&self) -> bool {
        self.row_links.contains_key("check-state")
            || self.links.contains_key("check-state")
            || self
                .bindings
                .iter()
                .any(|binding| matches!(binding.name, "check-state" | "tristate"))
    }

    fn control(&self, name: &str) -> Option<&Control> {
        self.controls.iter().find(|control| control.name == name)
    }

    fn allocate_controls(&self, controls: &mut BTreeMap<Member, Property<Option<Value>>>) {
        for control in &self.controls {
            controls.insert(Member::new(&self.key, control.name), Property::default());
        }
        for child in self.owned_children().filter(|child| child.repeat.is_none()) {
            child.allocate_controls(controls);
        }
    }
}

impl Instance {
    /// Access the language context shared by this instance and its children.
    #[doc(hidden)]
    pub fn locale_context(&self) -> xrack_runtime::LocaleContext {
        self.0.locale.context()
    }

    #[cfg(all(feature = "live-reload", unix))]
    pub(crate) fn trace(&self) -> Option<&Rc<live_trace::Trace>> {
        self.0.trace.get()
    }

    #[cfg(all(feature = "live-reload", unix))]
    pub(crate) fn attach_trace(&self, trace: Rc<live_trace::Trace>) {
        let _ = self.0.trace.set(trace);
    }

    #[cfg(all(feature = "live-reload", unix))]
    pub(crate) fn cached_property(&self, member: &Member) -> Option<Value> {
        self.0.values.get(member)?.value.cached_value()
    }

    /// The name of this component's definition.
    pub fn component_name(&self) -> &str {
        &self.0.name
    }

    pub(super) fn program(&self) -> &Program {
        &self.0.program
    }

    #[expect(
        clippy::expect_used,
        reason = "allocate_scope validates this definition before constructing an Instance"
    )]
    pub(crate) fn definition(&self) -> &Definition {
        self.0.program.components[&self.0.name]
            .as_ref()
            .expect("validated instance definition")
    }

    pub(crate) fn allocate_row(&self, template: &Element, row: RowScope) -> Result<Self> {
        self.0.program.allocate_scope(
            &self.0.name,
            None,
            (BTreeMap::new(), BTreeMap::new()),
            template,
            AllocationScope {
                row: Some(row),
                locale: None,
            },
            &mut Vec::new(),
        )
    }

    /// Get the current declared candidate of a Loader in this component.
    pub fn loader_item(&self, id: &str) -> Option<xrack_runtime::LoaderItem<Self>> {
        fn find<'a>(element: &'a Element, id: &str) -> Option<&'a Element> {
            if matches!(
                element.visual,
                Visual::Builtin(ItemKind::Loader | ItemKind::Loader3D)
            ) && (element.id.as_ref() == id || element.key == "root" && id == "root")
            {
                return Some(element);
            }
            element
                .children
                .iter()
                .filter(|child| child.repeat.is_none())
                .find_map(|child| find(child, id))
        }
        let loader = find(&self.definition().root, id)?;
        if let Some(slot) = self.0.external_loaders.borrow().get(&loader.key) {
            return slot.item();
        }
        let slot = self.0.loaders.borrow().get(&loader.key)?.clone();
        for candidate in &loader.children {
            let Some(repeat) = candidate.repeat.as_ref() else {
                continue;
            };
            let Some((_, index)) = repeat.loader else {
                continue;
            };
            let Some(state) = slot.get::<RepeatState>(index) else {
                continue;
            };
            let key = xrack_runtime::ListModel::row_key(&1i64, 0);
            let row = self
                .capture_result(state.row(self, repeat, 0, key, false))
                .flatten()?;
            return slot.item(index, row.children().get(&candidate.key)?.as_weak());
        }
        None
    }

    fn dynamic_children(&self, owner: &str) -> Rc<xrack_runtime::DynamicChildren> {
        self.0
            .dynamic_children
            .borrow_mut()
            .entry(owner.into())
            .or_default()
            .clone()
    }

    fn dynamic_expression(
        &self,
        owner: &str,
        names: &[String],
        values: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let [verb, component, members @ ..] = names else {
            return Err(evaluation("invalid dynamic component operation"));
        };
        let arg = |index| {
            values
                .get(index)
                .ok_or_else(|| evaluation("missing dynamic argument"))
                .and_then(|value| self.evaluate(value, args))
        };
        let owner_element = self.definition().root.find_key(owner);
        let scene_loader = owner_element
            .is_some_and(|element| matches!(element.visual, Visual::Builtin(ItemKind::Loader3D)));
        let argument_count = values
            .len()
            .checked_sub(usize::from(scene_loader))
            .ok_or_else(|| evaluation("missing Loader3D selection"))?;
        let loader = scene_loader.then(|| self.loader_slot(owner));
        let selected = || {
            let Value::Int(selected) = arg(argument_count)? else {
                return Err(evaluation("expected Loader3D selection"));
            };
            Ok(selected)
        };
        if verb == "item"
            && let Some(slot) = &loader
        {
            let selected = selected()?;
            let id = usize::try_from(selected)
                .ok()
                .and_then(|index| self.mounted_loader_child(owner, index))
                .filter(|child| child.0.name == *component)
                .map_or(0, |_| slot.mounted_handle(selected));
            return Ok(dynamic_handle(component, id));
        }
        let repeater = owner_element
            .filter(|element| matches!(element.visual, Visual::Builtin(ItemKind::Repeater3D)))
            .map(|element| -> Result<_> {
                let template = element
                    .children
                    .first()
                    .ok_or_else(|| evaluation("missing Repeater3D delegate"))?;
                let repeat = template
                    .repeat
                    .as_ref()
                    .ok_or_else(|| evaluation("missing Repeater3D model"))?;
                let state = self.repeat_state(template);
                let model = state.row_model(self, repeat)?;
                Ok((template, state, model))
            })
            .transpose()?;
        if let Some((_, state, model)) = &repeater {
            if verb == "count" {
                return Ok(Value::Int(
                    xrack_runtime::ListModel::row_count(model.as_ref()) as i64,
                ));
            }
            if verb == "object-at" {
                let Value::Int(index) = arg(0)? else {
                    return Err(evaluation("expected a delegate index"));
                };
                return Ok(dynamic_handle(
                    component,
                    state.scene_handle_at(model, index),
                ));
            }
        }
        let children =
            (repeater.is_none() && loader.is_none()).then(|| self.dynamic_children(owner));
        if verb == "mount-url" {
            let children = children.ok_or_else(|| evaluation("expected DynamicContainer"))?;
            let Value::String(source) = arg(0)? else {
                return Err(evaluation("expected component URL"));
            };
            let id = children.mount_url_with_system_appearance(source, &self.0.system_appearance);
            return Ok(dynamic_handle("ExternalComponent", id));
        }
        if matches!(verb.as_str(), "mount" | "mount-async") {
            let children = children.ok_or_else(|| evaluation("expected DynamicContainer"))?;
            let initial = values
                .iter()
                .map(|value| self.evaluate(value, args))
                .collect::<Result<Vec<_>>>()?;
            let members = members.to_vec();
            let target = component.clone();
            let program = self.0.program.clone();
            let parent = Rc::downgrade(&self.0);
            let create = move || {
                let incoming = members
                    .iter()
                    .zip(initial)
                    .map(|(member, value)| {
                        let input = BoundInput::default();
                        input.set_if_changed_by(Ok(value), |_, _| false);
                        (vec![Member::root(member)], input)
                    })
                    .collect();
                let item = program.allocate(
                    &target,
                    Some(parent),
                    incoming,
                    BTreeMap::new(),
                    &mut Vec::new(),
                )?;
                let weak = item.as_weak();
                Ok::<_, Error>((item, weak))
            };
            let id = if verb == "mount-async" {
                children.prepare(move || {
                    let (item, weak) = create().map_err(|error| error.to_string())?;
                    Ok(xrack_runtime::LoadedExternal::new(item, weak))
                })
            } else {
                let (item, weak) = create()?;
                children.mount(item, weak)
            };
            return Ok(dynamic_handle(component, id));
        }
        let Value::Record(handle) = arg(0)? else {
            return Err(evaluation("expected a component handle"));
        };
        let Some(Value::Int(id)) = handle.field("id") else {
            return Err(evaluation("invalid component handle"));
        };
        let id = *id;
        let writes_row = verb == "set"
            && repeater.as_ref().is_some_and(|(template, ..)| {
                matches!((&template.visual, members), (Visual::Instance { inputs, .. }, [member])
                if inputs.get(member.as_str()).is_some_and(|input| {
                    matches!(input.source, Some(InputSource::RowLink(_)))
                }))
            });
        if writes_row && !self.scene_model_write_allowed(owner)? {
            return Ok(Value::Bool(false));
        }
        let item = || -> Result<Option<Self>> {
            let candidate = if let Some(slot) = &loader {
                let selected = selected()?;
                slot.matches_handle(selected, id)
                    .then(|| self.mounted_loader_child(owner, usize::try_from(selected).ok()?))
                    .flatten()
            } else if let Some((template, state, model)) = &repeater {
                state.scene_handle_item(model, template, id, writes_row)
            } else {
                children
                    .as_ref()
                    .and_then(|children| children.get::<Self>(id))
            };
            Ok(candidate.filter(|child| child.0.name == *component))
        };
        match (verb.as_str(), members) {
            ("is-mounted", []) => Ok(Value::Bool(if let Some(children) = &children {
                children.contains(id)
            } else {
                item()?.is_some()
            })),
            ("status", []) => Ok(Value::String(
                children
                    .as_ref()
                    .map_or("null", |children| children.status(id))
                    .into(),
            )),
            ("remove", []) => Ok(Value::Bool(
                children
                    .as_ref()
                    .is_some_and(|children| children.remove(id)),
            )),
            ("move", []) => {
                let Value::Int(index) = arg(1)? else {
                    return Err(evaluation("expected index"));
                };
                Ok(Value::Bool(
                    children
                        .as_ref()
                        .is_some_and(|children| children.move_to(id, index)),
                ))
            }
            ("get", [member]) => match item()? {
                Some(ui) => ui.get(member),
                None => arg(1),
            },
            ("set", [member]) => {
                let Some(ui) = item()? else {
                    return Ok(Value::Bool(false));
                };
                ui.set(member, arg(1)?)?;
                Ok(Value::Bool(true))
            }
            ("call" | "call-value", [member]) => {
                let has_value = verb == "call-value";
                let Some(ui) = item()? else {
                    return if has_value {
                        arg(1)
                    } else {
                        Ok(Value::Bool(false))
                    };
                };
                let first = if has_value { 2 } else { 1 };
                let arguments = (first..argument_count)
                    .map(arg)
                    .collect::<Result<Vec<_>>>()?;
                let value = ui.invoke(member, &arguments)?;
                if has_value {
                    value.ok_or_else(|| evaluation("dynamic callback returned no value"))
                } else {
                    Ok(Value::Bool(true))
                }
            }
            _ => Err(evaluation("invalid dynamic component operation")),
        }
    }

    fn external_loader(&self, owner: &str) -> Rc<xrack_runtime::ExternalLoader> {
        self.0
            .external_loaders
            .borrow_mut()
            .entry(owner.into())
            .or_insert_with(|| {
                let loader = Rc::new(xrack_runtime::ExternalLoader::default());
                loader.inherit_system_appearance(&self.0.system_appearance);
                loader
            })
            .clone()
    }

    fn loader_slot(&self, owner: &str) -> Rc<xrack_runtime::LoaderSlot> {
        let mut loaders = self.0.loaders.borrow_mut();
        if let Some(slot) = loaders.get(owner) {
            return slot.clone();
        }
        let slot = Rc::default();
        loaders.insert(owner.into(), Rc::clone(&slot));
        slot
    }

    fn mounted_loader_child(&self, owner: &str, index: usize) -> Option<Self> {
        let state = self.loader_slot(owner).read_mounted::<RepeatState>(index)?;
        let loader = self.definition().root.find_key(owner)?;
        let (element, repeat) = loader.children.iter().find_map(|element| {
            let repeat = element.repeat.as_ref()?;
            (repeat.loader.as_ref()?.1 == index).then_some((element, repeat))
        })?;
        let key = xrack_runtime::ListModel::row_key(&1i64, 0);
        let row = self
            .capture_result(state.row(self, repeat, 0, key, false))
            .flatten()?;
        row.children().get(&element.key).cloned()
    }

    fn mounted_loader_scene(
        &self,
        owner: &str,
        index: usize,
    ) -> Option<(Arc<SceneModel>, Option<xrack_runtime::LoaderMount>)> {
        let instance = self.mounted_loader_child(owner, index)?;
        let scene = instance.exported_scene3d()?;
        let loader = self.definition().root.find_key(owner)?;
        let mount = matches!(loader.visual, Visual::Builtin(ItemKind::Loader3D))
            .then(|| instance.0.binding_lifetime.loader_mount().clone());
        Some((scene, mount))
    }

    fn scene_mount_placement(
        &self,
        placement: &SceneMountArguments,
        args: &[Value],
    ) -> Result<SceneMountPlacement> {
        let [position, orientation, scale, pivot] = &placement.transform;
        let (
            Value::Point3D(position),
            Value::Quaternion3D(orientation),
            Value::Vector3D(scale),
            Value::Point3D(pivot),
        ) = (
            self.evaluate(position, args)?,
            self.evaluate(orientation, args)?,
            self.evaluate(scale, args)?,
            self.evaluate(pivot, args)?,
        )
        else {
            return Err(evaluation("invalid 3D scene transform"));
        };
        let (opacity, visible) = if let Some([opacity, visible]) = &placement.appearance {
            let (Value::Float(opacity), Value::Bool(visible)) =
                (self.evaluate(opacity, args)?, self.evaluate(visible, args)?)
            else {
                return Err(evaluation("invalid 3D scene appearance"));
            };
            (opacity, visible)
        } else {
            (1.0, true)
        };
        Ok(SceneMountPlacement {
            transform: SceneLoaderTransform {
                position,
                orientation,
                scale,
                pivot,
            },
            opacity,
            visible,
        })
    }

    pub(crate) fn repeat_state(&self, template: &Element) -> Rc<RepeatState> {
        self.0
            .repeats
            .borrow_mut()
            .entry(template.key.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn row_owner(&self) -> Option<Self> {
        self.0.row.as_ref()?.owner.upgrade().map(Self::from_state)
    }

    pub(crate) fn row_template(&self) -> Option<&str> {
        self.0.row.as_ref().map(|row| row.root_key.as_str())
    }

    fn in_row(&self, element: &Element) -> bool {
        self.0
            .row
            .as_ref()
            .is_some_and(|row| row.root_key == element.key)
    }

    fn row_parameter(&self, name: &str) -> Result<Value> {
        if let Some(row) = &self.0.row {
            if row.item == name {
                return Ok(row.context.item());
            }
            if row.index.as_deref() == Some(name) {
                return Ok(Value::Int(row.context.index()));
            }
        }
        self.row_owner()
            .ok_or_else(|| evaluation(format!("unknown row parameter {name}")))?
            .row_parameter(name)
    }

    #[expect(
        clippy::expect_used,
        reason = "allocate_scope initializes children before publishing the instance"
    )]
    pub(crate) fn children(&self) -> &BTreeMap<String, Instance> {
        self.0
            .children
            .get()
            .expect("initialized instance children")
    }

    fn with_row_model<R>(
        &self,
        field: &RowField,
        identity_read: bool,
        action: impl FnOnce(&Self, &RowScope, &Model, bool) -> Result<R>,
    ) -> Result<R> {
        let row = self
            .0
            .row
            .as_ref()
            .ok_or_else(|| evaluation("row binding has no row scope"))?;
        let owner = self
            .row_owner()
            .ok_or_else(|| evaluation("row binding has no live model owner"))?;
        if row.item != field.item {
            return owner.with_row_model(field, identity_read, action);
        }
        let template = owner
            .definition()
            .root
            .find_key(&row.root_key)
            .ok_or_else(|| evaluation("row template is missing"))?;
        let repeat = template
            .repeat
            .as_ref()
            .ok_or_else(|| evaluation("row model is missing"))?;
        let scene = repeat.scene_repeater.is_some();
        let state = owner.repeat_state(template);
        let model = if scene && identity_read {
            state.scene_row_model(&owner, repeat)?
        } else {
            state.row_model(&owner, repeat)?
        };
        action(&owner, row, &model, scene)
    }

    fn read_row_field_from(
        field: &RowField,
        row: &RowScope,
        model: &Model,
    ) -> Result<Option<Value>> {
        Ok(match model {
            Model::Records(records) => row
                .context
                .read_from(records.model(), |record| {
                    if field.path.is_empty() {
                        Some(Value::Record(record.clone()))
                    } else {
                        record.field_path(&field.path).cloned()
                    }
                })
                .flatten(),
            Model::Strings(strings) if field.path.is_empty() => row
                .context
                .read_from(strings, |text| Value::String(text.clone())),
            _ => return Err(evaluation("invalid row link")),
        })
    }

    fn scene_model_write_allowed(&self, owner: &str) -> Result<bool> {
        use xrack_syntax::builtins::{SCENE_REPEATER_MODEL_ACCESS, SCENE_REPEATER_READ_WRITE};
        let access = Member::new(owner, SCENE_REPEATER_MODEL_ACCESS);
        if !self.definition().properties.contains_key(&access) {
            return Ok(true);
        }
        Ok(
            matches!(self.read(&access)?, Value::String(value) if value == SCENE_REPEATER_READ_WRITE),
        )
    }

    fn read_row_field(&self, field: &RowField) -> Result<Option<Value>> {
        self.with_row_model(field, true, |_, row, model, scene| {
            if let Some(snapshot) = row.context.detached_item() {
                return Ok(if field.path.is_empty() {
                    Some(snapshot)
                } else if let Value::Record(record) = snapshot {
                    record.field_path(&field.path).cloned()
                } else {
                    None
                });
            }
            if !scene {
                return Self::read_row_field_from(field, row, model);
            }
            Ok(match model {
                Model::Records(records) => row
                    .context
                    .read_live_scene_row(records.model(), |record| {
                        if field.path.is_empty() {
                            Some(Value::Record(record.clone()))
                        } else {
                            record.field_path(&field.path).cloned()
                        }
                    })
                    .flatten(),
                Model::Strings(strings) if field.path.is_empty() => row
                    .context
                    .read_live_scene_row(strings, |text| Value::String(text.clone())),
                _ => return Err(evaluation("invalid Repeater3D row link")),
            })
        })
    }

    fn edit_field_matches(
        field: &RowField,
        model: &Model,
        index: usize,
        key: xrack_runtime::RowKey,
        expected: &Value,
    ) -> bool {
        match model {
            Model::Records(records) => records.model().row_matches(index, key, |record| {
                record.field_path(&field.path) == Some(expected)
            }),
            Model::Strings(strings) if field.path.is_empty() => strings.row_matches(
                index,
                key,
                |text| matches!(expected, Value::String(value) if value == text),
            ),
            _ => false,
        }
    }

    fn write_row_field(
        &self,
        field: &RowField,
        expected: Option<&Value>,
        value: Value,
    ) -> Result<bool> {
        self.prepare_row_field_write(
            field,
            expected,
            value,
            || Ok(true),
            |_, _, _, _, history| history().map(Some),
        )
    }

    pub(crate) fn prepare_row_field_write(
        &self,
        field: &RowField,
        expected: Option<&Value>,
        value: Value,
        available: impl FnOnce() -> Result<bool>,
        prepare: impl FnOnce(
            &Self,
            Option<&Element>,
            &Model,
            &dyn Fn() -> bool,
            &dyn Fn() -> Result<bool>,
        ) -> Result<Option<bool>>,
    ) -> Result<bool> {
        self.with_row_model(field, false, |owner, row, model, _| {
            if let Some(scene) = owner
                .definition()
                .root
                .find_key(&row.root_key)
                .and_then(|template| template.repeat.as_ref())
                .and_then(|repeat| repeat.scene_repeater.as_deref())
                && !owner.scene_model_write_allowed(scene)?
            {
                return Ok(false);
            }
            let field_current = || {
                expected.is_none_or(|expected| {
                    model
                        .index_of_source_key(row.context.key(), row.context.index() as usize)
                        .is_some_and(|index| {
                            Self::edit_field_matches(
                                field,
                                model,
                                index,
                                row.context.key(),
                                expected,
                            )
                        })
                })
            };
            let view = owner
                .definition()
                .root
                .editor_view_for_template(&row.root_key);
            let table = view.filter(|view| view.table.is_some());
            let target;
            let (model, state, history) = if let Some(table) = table {
                let record_history = table.table_history_configured();
                let rows = || {
                    owner
                        .editable_table_view_model(table)?
                        .map(|model| model.table_rows())
                        .transpose()
                };
                let prepare = || {
                    prepare(owner, view, model, &field_current, &|| {
                        Ok(record_history && owner.table_history_enabled(table)?)
                    })
                };
                let edit = if let Some(expected) = expected {
                    row.context.try_table_edit_target_matching(
                        rows,
                        |target| {
                            Self::edit_field_matches(
                                field,
                                target.rows.source(),
                                target.index,
                                target.key,
                                expected,
                            )
                        },
                        available,
                        prepare,
                    )?
                } else {
                    row.context.try_table_edit_target_for_field(
                        rows,
                        |target| Self::read_row_field_from(field, row, target.rows.source()),
                        || if available()? { prepare() } else { Ok(None) },
                    )?
                };
                let Some((resolved, history)) = edit else {
                    return Ok(false);
                };
                target = resolved;
                (
                    target.rows.source(),
                    record_history.then(|| owner.repeat_state(table)),
                    history,
                )
            } else {
                if !field_current()
                    || !available()?
                    || !field_current()
                    || prepare(owner, view, model, &field_current, &|| Ok(false))?.is_none()
                {
                    return Ok(false);
                }
                (model, None, false)
            };
            match (model, value) {
                (Model::Strings(model), Value::String(value)) if field.path.is_empty() => {
                    let update = |text: &String| {
                        if expected.is_none_or(
                            |expected| matches!(expected, Value::String(value) if value == text),
                        ) {
                            Some(value)
                        } else {
                            None
                        }
                    };
                    let project = |text: &String| Value::String(text.clone());
                    if let Some(state) = state {
                        Ok(row.context.update_projected_in_with_history(
                            model,
                            &state.table_state().string_history,
                            history,
                            update,
                            table_edit::capture_string,
                            project,
                        ))
                    } else {
                        Ok(row.context.update_projected_in(model, update, project))
                    }
                }
                (Model::Records(records), value) => {
                    let update = |record: &xrack_runtime::RecordValue| {
                        if expected.is_some() && record.field_path(&field.path) != expected {
                            return None;
                        }
                        if field.path.is_empty() {
                            match value {
                                Value::Record(replacement)
                                    if replacement.name() == record.name() =>
                                {
                                    Some(replacement)
                                }
                                _ => None,
                            }
                        } else {
                            record.with_field(&field.path, value)
                        }
                    };
                    let project =
                        |record: &xrack_runtime::RecordValue| Value::Record(record.clone());
                    if let Some(state) = state {
                        Ok(row.context.update_projected_in_with_history(
                            records.model(),
                            &state.table_state().history,
                            history,
                            update,
                            |before, after, patch| {
                                patch.record_changes_with(before, after, |name| {
                                    self.program().is_enum_record(name)
                                })
                            },
                            project,
                        ))
                    } else {
                        Ok(row
                            .context
                            .update_projected_in(records.model(), update, project))
                    }
                }
                _ => Err(evaluation("invalid row link value")),
            }
        })
    }

    fn bind_input(&self, source: &InputSource) -> BoundInput {
        let owner = Rc::downgrade(&self.0);
        match source {
            InputSource::Binding {
                expression,
                initial,
            } => {
                let expression = expression.clone();
                let read = move || {
                    let owner = owner.upgrade()?;
                    owner.binding_lifetime.track();
                    Some(Instance(owner, None).evaluate(&expression, &[]))
                };
                if *initial {
                    BoundInput::initial_optional(read)
                } else {
                    BoundInput::bound_optional(read).protect_binding()
                }
            }
            InputSource::RowLink(field) => {
                let read_field = field.clone();
                let write_field = field.clone();
                let write_owner = owner.clone();
                BoundInput::linked(
                    move || {
                        let owner = owner.upgrade()?;
                        owner.binding_lifetime.track();
                        Instance(owner, None)
                            .read_row_field(&read_field)
                            .transpose()
                    },
                    move |value| {
                        if let Some(owner) = write_owner.upgrade() {
                            let instance = Instance(owner, None);
                            if let Err(error) = value.and_then(|value| {
                                instance.write_row_field(&write_field, None, value)
                            }) {
                                instance.0.error.set(Some(error));
                            }
                        }
                    },
                )
            }
            InputSource::Linked(target) => {
                let read_target = target.clone();
                let write_target = target.clone();
                let write_owner = owner.clone();
                BoundInput::linked(
                    move || {
                        let owner = owner.upgrade()?;
                        owner.binding_lifetime.track();
                        Some(Instance(owner, None).read(&read_target))
                    },
                    move |value| {
                        if let Some(owner) = write_owner.upgrade() {
                            let instance = Instance(owner, None);
                            if let Err(error) =
                                value.and_then(|value| instance.write(&write_target, value))
                            {
                                instance.0.error.set(Some(error));
                            }
                        }
                    },
                )
            }
        }
    }

    pub(crate) fn shared_global(&self, name: &str) -> Result<Instance> {
        let registry = self.0.globals.registry()?;
        if let Some(instance) = registry.borrow().get(name).cloned() {
            return Ok(instance);
        }
        self.program().allocate(
            name,
            Some(Rc::downgrade(&self.0)),
            BTreeMap::new(),
            BTreeMap::new(),
            &mut Vec::new(),
        )
    }

    fn property(&self, member: &Member) -> Result<&PropertyDef> {
        self.definition()
            .properties
            .get(member)
            .map(Rc::as_ref)
            .ok_or_else(|| evaluation(format!("unknown property {}.{}", member.owner, member.name)))
    }

    pub(crate) fn require_public(&self, member: &Member, write: bool) -> Result<&PropertyDef> {
        let property = self.property(member)?;
        if !property.public {
            return Err(evaluation(format!("property {} is private", member.name)));
        }
        if write && !property.writable {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        Ok(property)
    }

    fn initialize_allocated_graph(&self) -> Result<()> {
        self.initialize_once().inspect_err(|_| {
            if let GlobalContext::Member(registry) = &self.0.globals
                && let Some(registry) = registry.upgrade()
            {
                registry.borrow_mut().remove(&self.0.name);
            }
        })
    }

    fn initialize_once(&self) -> Result<()> {
        for input in self.0.incoming.values() {
            input.freeze_initial_result()?;
        }
        for (_, binding) in &self.0.values.entries {
            let property = &binding.definition;
            if property.mode == PropertyMode::Once
                && let PropertySource::Initial(initial) = &property.source
            {
                binding.value.try_get_once(|| self.evaluate(initial, &[]))?;
            }
        }
        for child in self.children().values() {
            child.initialize_once()?;
        }
        Ok(())
    }

    pub(crate) fn read(&self, member: &Member) -> Result<Value> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self.shared_global(name)?.read(&Member::root(&member.name));
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.read_child_property(&member.name);
        }
        if self.is_check_group(member) {
            return self.check_group_state(&member.owner).map(Value::CheckState);
        }
        if let Some(element) = self.control_element(member) {
            return self
                .control_value(element, &member.name)?
                .map_or_else(|| self.default_control_value(element, &member.name), Ok);
        }
        if let Some(binding) = self.0.values.get(member) {
            self.read_property(binding)
        } else if let Some(owner) = self.row_owner() {
            owner.read(member)
        } else {
            Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )))
        }
    }

    fn read_child_property(&self, name: &str) -> Result<Value> {
        if self.0.row.is_none()
            && name != "check-state"
            && let Some(binding) = self.0.values.get_named("root", name)
            && binding.definition.public
            && !binding.shadowed_by_control
            && self.children().get("root").is_none()
        {
            return self.read_property(binding);
        }
        let member = Member::root(name);
        self.require_public(&member, false)?;
        self.read(&member)
    }

    fn read_root_at(&self, member: &Member, index: usize) -> Result<Value> {
        if self.0.row.is_none()
            && let Some(binding) = self.0.values.root_at(index, member)
            && !binding.shadowed_by_control
            && self.children().get("root").is_none()
        {
            return self.read_property(binding);
        }
        self.read(member)
    }

    fn read_property(&self, binding: &PropertyBinding) -> Result<Value> {
        let property = &binding.definition;
        let initial = match &property.source {
            PropertySource::Initial(initial) => initial,
            PropertySource::Alias(target) => return self.read(target),
        };
        let initial = || self.evaluate(initial, &[]);
        let local = || {
            if property.mode == PropertyMode::Once {
                binding.value.try_get_once(initial)
            } else {
                binding.value.try_get(initial)
            }
        };
        if let Some(input) = &binding.input {
            input.get_result(local)
        } else {
            local()
        }
    }

    pub(crate) fn choose_state(&self, index: usize) -> Result<i64> {
        for (case, condition) in self.definition().selectors[index]
            .conditions
            .iter()
            .enumerate()
        {
            match self.evaluate(condition, &[])? {
                Value::Bool(true) => return Ok(case as i64),
                Value::Bool(false) => {}
                _ => return Err(evaluation("invalid state condition")),
            }
        }
        Ok(-1)
    }

    fn read_state(&self, index: usize) -> Result<i64> {
        self.0.selectors[index]
            .binding
            .try_get(|| self.choose_state(index))
    }

    fn select_state(&self, index: usize) -> Result<i64> {
        if self.definition().selectors[index].persistent {
            self.read_state(index)
        } else {
            self.choose_state(index)
        }
    }

    // Keep the selection stable for this render, even if a binding mutates a predicate input.
    fn render_selection(&self, index: usize) -> Result<RenderedSelection<'_>> {
        Ok(self.scoped_selection(index, self.select_state(index)?))
    }

    fn scoped_selection(&self, index: usize, selected: i64) -> RenderedSelection<'_> {
        let slot = &self.0.selectors[index].rendered;
        RenderedSelection {
            slot,
            previous: slot.replace(Some(selected)),
        }
    }

    fn rendered_state(&self, index: usize) -> Result<i64> {
        self.0.selectors[index]
            .rendered
            .get()
            .map_or_else(|| self.select_state(index), Ok)
    }

    pub(crate) fn state_value(&self, cases: &[StateCase]) -> Result<Option<Value>> {
        self.state_value_with(cases, |selector| {
            if self.0.row.as_ref().is_some_and(|row| row.sampled) {
                // Table projections share a selector across the cells sampled for one row.
                self.read_state(selector)
            } else {
                self.select_state(selector)
            }
        })
    }

    pub(crate) fn input_state_value(&self, cases: &[StateCase]) -> Result<Option<Value>> {
        self.state_value_with(cases, |index| {
            let selector = &self.definition().selectors[index];
            if selector.persistent {
                self.read_state(index)
            } else {
                self.0
                    .binding_lifetime
                    .try_input_state(&selector.owner, || self.choose_state(index))
            }
        })
    }

    fn state_value_with(
        &self,
        cases: &[StateCase],
        select: impl FnOnce(usize) -> Result<i64>,
    ) -> Result<Option<Value>> {
        let Some(first) = cases.first() else {
            return Ok(None);
        };
        let selected = select(first.selector)?;
        cases
            .iter()
            .find(|case| case.index == selected)
            .map(|case| self.evaluate(&case.value, &[]))
            .transpose()
    }

    pub(crate) fn caches_action_flag(
        &self,
        element: &Element,
        name: &str,
        cases: &[StateCase],
    ) -> bool {
        element.action.is_some()
            && matches!(name, "enabled" | "visible")
            && self.definition().selectors[cases[0].selector].persistent
    }

    pub(crate) fn cached_action_flag(
        &self,
        element: &Element,
        name: &str,
        cases: &[StateCase],
    ) -> Result<Option<Value>> {
        let cache = self
            .0
            .action_flags
            .borrow_mut()
            .entry(Member::new(&element.key, name))
            .or_default()
            .clone();
        cache.try_get(|| match self.state_value(cases)? {
            Some(value) => Ok(Some(value)),
            None => self.binding_value(element, name),
        })
    }

    pub(crate) fn write(&self, member: &Member, value: Value) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .write(&Member::root(&member.name), value);
        }
        let value = model_value(value);
        if let Some(child) = self.children().get(&member.owner) {
            let member = Member::root(&member.name);
            child.require_public(&member, true)?;
            return child.write(&member, value);
        }
        if self.is_check_group(member) {
            return self.set_check_group(&member.owner, value);
        }
        if let Some(element) = self.control_element(member) {
            self.set_control_value(element, &member.name, value)?;
            return Ok(());
        }
        let Some(binding) = self.0.values.get(member) else {
            if let Some(owner) = self.row_owner() {
                return owner.write(member, value);
            }
            return Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )));
        };
        let property = &binding.definition;
        if property.mode == PropertyMode::Formula {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        if !property.ty.matches(&value) {
            return Err(evaluation(format!(
                "wrong value type for {}.{}: expected {:?}",
                member.owner, member.name, property.ty
            )));
        }
        if property.mode == PropertyMode::BoundInput {
            return Ok(());
        }
        if let PropertySource::Alias(target) = &property.source {
            return self.write(target, value);
        }
        if let Some(input) = &binding.input {
            input.set_if_changed_by(Ok(value), |left, right| {
                matches!((left, right), (Ok(left), Ok(right)) if left.same_property_value(right))
            });
        } else {
            binding
                .value
                .set_if_changed_by(value, Value::same_property_value);
        }
        Ok(())
    }

    pub(crate) fn reset_member(&self, member: &Member) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .reset_member(&Member::root(&member.name));
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.reset(&member.name);
        }
        if let Some(control) = self.0.controls.get(member) {
            if let Some(input) = self.0.incoming.get(member) {
                input.reset();
            } else {
                control.reset();
            }
            return Ok(());
        }
        let Some(binding) = self.0.values.get(member) else {
            if let Some(owner) = self.row_owner() {
                return owner.reset_member(member);
            }
            return Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )));
        };
        let property = &binding.definition;
        if property.mode == PropertyMode::Formula {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        if property.mode == PropertyMode::Once {
            return Err(evaluation(format!(
                "property {} is initialized only once",
                member.name
            )));
        }
        if property.mode == PropertyMode::BoundInput {
            return Ok(());
        }
        if let PropertySource::Alias(target) = &property.source {
            return self.reset_member(target);
        }
        if let Some(input) = &binding.input {
            input.reset();
        } else {
            binding.value.reset();
        }
        Ok(())
    }

    fn control_element(&self, member: &Member) -> Option<&Element> {
        self.0
            .controls
            .contains_key(member)
            .then(|| self.definition().root.find_key(&member.owner))
            .flatten()
    }

    fn bind_callback(&self, function: Function) -> CallbackBinding {
        let owner = Rc::downgrade(&self.0);
        let records = self.program().records.clone();
        Rc::new(move |args| {
            let Some(owner) = owner.upgrade() else {
                return function
                    .result
                    .as_ref()
                    .map(|ty| load::default_value(&records, ty).map_err(evaluation))
                    .transpose();
            };
            owner.binding_lifetime.track();
            Instance(owner, None).execute(&function, args, None)
        })
    }

    fn callback_definition(&self, member: &Member) -> Result<&Function> {
        self.definition()
            .callbacks
            .get(member)
            .ok_or_else(|| evaluation(format!("unknown callback {}.{}", member.owner, member.name)))
    }

    pub(crate) fn register_callback(&self, member: &Member, callback: Callback) -> Result<()> {
        if self.callback_definition(member)?.pure {
            self.install_callback(
                member,
                Rc::new(move |args| {
                    callback(&host_callback_arguments(args)).map_err(Error::Evaluation)
                }),
            )
        } else {
            self.install_mut_callback(member, move |args| callback(args))
        }
    }

    pub(crate) fn register_mut_callback(
        &self,
        member: &Member,
        callback: impl FnMut(&[Value]) -> std::result::Result<Option<Value>, String> + 'static,
    ) -> Result<()> {
        if self.callback_definition(member)?.pure {
            return Err(evaluation(format!(
                "pure callback {}.{} requires an immutable handler",
                member.owner, member.name
            )));
        }
        self.install_mut_callback(member, callback)
    }

    fn install_mut_callback(
        &self,
        member: &Member,
        callback: impl FnMut(&[Value]) -> std::result::Result<Option<Value>, String> + 'static,
    ) -> Result<()> {
        let handler = EffectfulCallback::new(callback);
        self.install_callback(
            member,
            Rc::new(move |args| {
                handler
                    .try_call(|callback| callback(&host_callback_arguments(args)))
                    .map_err(|error| evaluation(error.to_string()))?
                    .map_err(Error::Evaluation)
            }),
        )
    }

    fn install_callback(&self, member: &Member, callback: CallbackBinding) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .install_callback(&Member::root(&member.name), callback);
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.install_callback(&Member::root(&member.name), callback);
        }
        if !self.0.callbacks.contains_key(member)
            && let Some(owner) = self.row_owner()
        {
            return owner.install_callback(member, callback);
        }
        if let Some(target) = self
            .definition()
            .callbacks
            .get(member)
            .and_then(|function| function.alias.as_ref())
        {
            return self.install_callback(target, callback);
        }
        let slot = self.0.callbacks.get(member).ok_or_else(|| {
            evaluation(format!("unknown callback {}.{}", member.owner, member.name))
        })?;
        slot.set(callback);
        Ok(())
    }

    pub(crate) fn call(&self, member: &Member, arguments: Vec<Value>) -> Result<Option<Value>> {
        self.call_at(member, arguments, None)
    }

    fn call_at(
        &self,
        member: &Member,
        arguments: Vec<Value>,
        _site: Option<&CallSite>,
    ) -> Result<Option<Value>> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self.shared_global(name)?.call_at(
                &Member::root(&member.name),
                arguments,
                _site,
            );
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.call_at(&Member::root(&member.name), arguments, _site);
        }
        if !self.0.callbacks.contains_key(member)
            && let Some(owner) = self.row_owner()
        {
            return owner.call_at(member, arguments, _site);
        }
        let function = self.definition().callbacks.get(member).ok_or_else(|| {
            evaluation(format!("unknown callback {}.{}", member.owner, member.name))
        })?;
        if let Some(target) = &function.alias {
            return self.call_at(target, arguments, _site);
        }
        self.program().validate_callback_arguments(
            &member.name,
            &function.parameters,
            &arguments,
        )?;
        let slot = &self.0.callbacks[member];
        let execute = || {
            let result = if function.cache_default
                && function.pure
                && function.parameters.is_empty()
                && !slot.has_handler()
                && let Some(cache) = self.0.callback_defaults.get(member)
            {
                slot.track();
                cache.try_get(|| self.execute_body(function, &arguments, Some(slot)))?
            } else if function.inline_default
                && !slot.has_handler()
                && let [Statement::Return(expression)] = function.body.as_slice()
            {
                slot.track();
                Some(self.evaluate(expression, &arguments)?)
            } else {
                self.execute_body(function, &arguments, Some(slot))?
            };
            self.program().validate_callback_result(
                &member.name,
                function.result.as_ref(),
                result.as_ref(),
            )?;
            Ok(result)
        };
        #[cfg(all(feature = "live-reload", unix))]
        let result = match self.trace() {
            Some(trace) => trace.record(
                &self.0.name,
                function,
                _site.and_then(|site| site.0.as_deref()),
                &arguments,
                execute,
            )?,
            None => execute()?,
        };
        #[cfg(not(all(feature = "live-reload", unix)))]
        let result = execute()?;
        // A host handler can return its argument. Release the call's copies
        // before deciding whether the returned model is shared.
        drop(arguments);
        Ok(result.map(callback_value))
    }

    fn call_with_operands(
        &self,
        target: &Member,
        operands: &[Expr],
        args: &[Value],
        site: &CallSite,
    ) -> Result<Option<Value>> {
        // A later operand can call the host and edit a model read by an earlier operand.
        let arguments = operands
            .iter()
            .map(|operand| self.evaluate(operand, args).map(callback_value))
            .collect::<Result<Vec<_>>>()?;
        self.call_at(target, arguments, Some(site))
    }

    fn hover_handle(&self, element: &Element) -> xrack_runtime::HoverHandle {
        self.0
            .hover
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    fn pointer_handle(&self, element: &Element) -> xrack_runtime::PointerHandle {
        self.0
            .pointers
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    fn focus_handle(&self, target: &str) -> Result<xrack_runtime::FocusHandle> {
        if let Some(handle) = self.0.focus.get(target) {
            return Ok(handle.clone());
        }
        self.row_owner()
            .ok_or_else(|| evaluation(format!("unmounted focus target {target}")))?
            .focus_handle(target)
    }

    pub(crate) fn execute(
        &self,
        function: &Function,
        args: &[Value],
        slot: Option<&CallbackSlot<CallbackBinding>>,
    ) -> Result<Option<Value>> {
        #[cfg(all(feature = "live-reload", unix))]
        if let Some(trace) = self.trace() {
            return trace.record(&self.0.name, function, None, args, || {
                self.execute_body(function, args, slot)
            });
        }
        self.execute_body(function, args, slot)
    }

    fn execute_body(
        &self,
        function: &Function,
        args: &[Value],
        slot: Option<&CallbackSlot<CallbackBinding>>,
    ) -> Result<Option<Value>> {
        let _frame = self.program().debugger.as_ref().map(|debugger| {
            debugger.enter(
                &self.0.name,
                function.debug_name.as_deref().unwrap_or("callback"),
            )
        });
        if slot.is_none()
            && (args.len() != function.parameters.len()
                || !args
                    .iter()
                    .zip(&function.parameters)
                    .all(|(arg, ty)| ty.matches(arg)))
        {
            return Err(evaluation("callback argument types do not match"));
        }
        if function.pure
            && let Some(slot) = slot
        {
            slot.track();
        }
        let fallback = self.execute_statements(&function.body, args)?;
        let result = match slot.and_then(CallbackSlot::get) {
            Some(callback) => callback(args)?,
            None => fallback
                .map(|(expression, locals)| self.evaluate(expression, &locals))
                .transpose()?,
        };
        if slot.is_some() {
            // Ordinary calls validate the result with the callback's name and schema.
            return Ok(result);
        }
        match (function.result.as_ref(), &result) {
            (None, None) => Ok(result),
            (Some(ty), Some(value)) if ty.matches(value) => Ok(result),
            _ => Err(evaluation("callback return type does not match")),
        }
    }

    fn execute_statements<'body, 'args>(
        &self,
        body: &'body [Statement],
        args: &'args [Value],
    ) -> Result<Option<(&'body Expr, std::borrow::Cow<'args, [Value]>)>> {
        let mut locals = std::borrow::Cow::Borrowed(args);
        for statement in body {
            let args = locals.as_ref();
            let statement = match statement {
                Statement::Located(located) => {
                    if let Some(debugger) = &self.program().debugger {
                        debugger.before(located, args, || {
                            self.0
                                .values
                                .entries
                                .iter()
                                .filter(|(member, _)| member.owner == "root")
                                .take(128)
                                .map(|(member, property)| {
                                    let value = property
                                        .value
                                        .cached_value()
                                        .as_ref()
                                        .map_or_else(|| "<not cached>".into(), debugger::describe);
                                    (member.name.clone(), value)
                                })
                                .collect()
                        });
                    }
                    &located.statement
                }
                statement => statement,
            };
            match statement {
                Statement::Located(_) => unreachable!("locations wrap a single statement"),
                Statement::Local(expression) => {
                    let value = self.evaluate(expression, args)?;
                    locals.to_mut().push(value);
                }
                Statement::If { condition, yes, no } => {
                    let Value::Bool(condition) = self.evaluate(condition, args)? else {
                        return Err(evaluation("if condition must be a bool"));
                    };
                    self.execute_statements(if condition { yes } else { no }, args)?;
                }
                Statement::For {
                    model,
                    indexed,
                    body,
                } => {
                    self.execute_loop(self.evaluate(model, args)?, *indexed, body, args)?;
                }
                Statement::Assign(target, expression) => {
                    self.write(target, self.evaluate(expression, args)?)?;
                }
                Statement::Evaluate(value) => {
                    self.evaluate(value, args)?;
                }
                Statement::Call(target, arguments, site) => {
                    self.call_with_operands(target, arguments, args, site)?;
                }
                Statement::Log {
                    level,
                    message,
                    file,
                    span,
                } => {
                    let Value::LogLevel(level) = self.evaluate(level, args)? else {
                        return Err(evaluation("log level must be a LogLevel"));
                    };
                    let Value::String(message) = self.evaluate(message, args)? else {
                        return Err(evaluation("log message must be a string"));
                    };
                    xrack_runtime::log_ui(
                        level,
                        &message,
                        &self.0.name,
                        file,
                        span.line,
                        span.column,
                    );
                }
                Statement::Scroll(target, command, arguments) => {
                    self.scroll_command(target, *command, &self.arguments(arguments, args)?)?;
                }
                Statement::PositionChild {
                    view,
                    target,
                    alignments,
                } => {
                    let alignment = |expression| match self.evaluate(expression, args)? {
                        Value::ScrollAlignment(alignment) => Ok(alignment),
                        _ => Err(evaluation("invalid child positioning alignment")),
                    };
                    self.position_child(
                        view,
                        target,
                        alignment(&alignments[0])?,
                        alignment(&alignments[1])?,
                    )?;
                }
                Statement::SelectKey(target, key) => {
                    let key = self.int_argument(key, args)?;
                    self.select_view_key(target, key)?;
                }
                Statement::SelectViewKeys(target, keys) => {
                    self.replace_view_selection(target, self.evaluate(keys, args)?)?;
                }
                Statement::SelectSource(target, index, column) => {
                    let index = self.int_argument(index, args)?;
                    let column = column
                        .as_ref()
                        .map(|column| self.int_argument(column, args))
                        .transpose()?;
                    self.select_source(target, index, column)?;
                }
                Statement::ModelEdit(model, method, inputs) => {
                    let model = self.evaluate(model, args)?;
                    repeat::edit_model(model, *method, &self.arguments(inputs, args)?)?;
                }
                Statement::MoveNavigationItem(target, [from, to]) => {
                    let from = self.int_argument(from, args)?;
                    let to = self.int_argument(to, args)?;
                    if let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) {
                        let (owner, element) = self.element_owner(target)?;
                        if let Some(model) = owner.group_option_model(element)? {
                            owner.commit_navigation_move(element, &model, from, to, || true)?;
                        }
                    }
                }
                Statement::Table(target, command, operands) => {
                    self.table_command(target, *command, &self.arguments(operands, args)?)?;
                }
                Statement::SceneTouch(target, operands) => {
                    let values: [Value; 4] = self
                        .arguments(operands, args)?
                        .try_into()
                        .map_err(|_| evaluation("invalid touchpoint arity"))?;
                    let [
                        Value::String(source),
                        Value::Point2D(position),
                        Value::Int(id),
                        Value::Bool(pressed),
                    ] = values
                    else {
                        return Err(evaluation("invalid touchpoint operands"));
                    };
                    self.geometry_value(target, |handle| {
                        handle.request_scene_touch(source, position, id, pressed)
                    })?;
                }
                Statement::SceneHitTouch(target, operands) => {
                    let values: [Value; 3] = self
                        .arguments(operands, args)?
                        .try_into()
                        .map_err(|_| evaluation("invalid hit touchpoint arity"))?;
                    let [Value::Hit3D(hit), Value::Int(id), Value::Bool(pressed)] = values else {
                        return Err(evaluation("invalid hit touchpoint operands"));
                    };
                    self.geometry_value(target, |handle| {
                        handle.request_scene_hit_touch(hit, id, pressed)
                    })?;
                }
                Statement::Focus(target, command, operands) => {
                    let (text, offsets) = if command.uses_text_operand() {
                        let (text, offsets) = operands
                            .split_last()
                            .ok_or_else(|| evaluation("missing text command operand"))?;
                        (Some(text), offsets)
                    } else {
                        (None, operands.as_slice())
                    };
                    let offsets = offsets
                        .iter()
                        .map(|arg| self.int_argument(arg, args))
                        .collect::<Result<Vec<_>>>()?;
                    let handle = self.focus_handle(target)?;
                    if command.edits_text() {
                        let value = if let Some(text) = text {
                            let Value::String(value) = self.evaluate(text, args)? else {
                                return Err(evaluation("expected text command string"));
                            };
                            value
                        } else {
                            String::new()
                        };
                        let replacement = command
                            .replacement(&offsets, value)
                            .ok_or_else(|| evaluation("invalid text edit command arguments"))?;
                        handle.request_text_edit(replacement);
                    } else {
                        let action = command
                            .action(&offsets)
                            .ok_or_else(|| evaluation("invalid focus command arguments"))?;
                        handle.request(action);
                    }
                }
                Statement::ButtonClick(target, animated) => {
                    let (owner, _) = self.element_owner(target)?;
                    let handle = owner
                        .0
                        .button_presses
                        .get(target)
                        .ok_or_else(|| evaluation("missing button activation handle"))?;
                    let render = || owner.render_shared();
                    let route = |scene: &Node, path: &[usize], input: InputRoute<'_>| {
                        owner.dispatch_routed(scene, path, input)
                    };
                    if *animated {
                        handle.try_animate_click(render, route)?;
                    } else {
                        handle.try_click(render, route)?;
                    }
                }
                Statement::ButtonToggle(target) => self.toggle_button(target)?,
                Statement::Tree(target, command, key, depth) => {
                    let key = self.int_argument(key, args)?;
                    let depth = depth
                        .as_ref()
                        .map(|depth| self.int_argument(depth, args))
                        .transpose()?;
                    let action = command
                        .action(key, depth)
                        .ok_or_else(|| Error::Invalid("tree command missing depth".into()))?;
                    self.tree_command(target, action)?;
                }
                Statement::Timer(target, command) => self.timer_command(target, *command)?,
                Statement::Media(target, command) => {
                    let command = command.try_evaluate(|position| {
                        let Value::Float(seconds) = self.evaluate(position, args)? else {
                            return Err(evaluation("MediaPlayer seek requires seconds"));
                        };
                        Ok(seconds)
                    })?;
                    self.media_slot(target).command(command);
                }
                Statement::StackNavigate(target, command, argument) => {
                    let argument = argument
                        .as_ref()
                        .map(|value| self.evaluate(value, args))
                        .transpose()?;
                    self.navigate_stack_command(target, *command, argument)?;
                }
                Statement::SetCheckGroup(target, state) => {
                    self.set_check_group(target, self.evaluate(state, args)?)?;
                }
                Statement::SwipeCancel(target) => {
                    let (owner, element) = self.element_owner(target)?;
                    owner.0.gestures.swipe(&element.key).cancel();
                }
                Statement::SplitRestore(target, state) => {
                    let Value::String(serialized) = self.evaluate(state, args)? else {
                        return Err(evaluation("split state must be a string"));
                    };
                    self.restore_split_state_by_key(target, &serialized)?;
                }
                Statement::Popup(target, open) => {
                    self.set_overlay(target, *open, None)?;
                }
                Statement::NativeDialogOpen(target) => self.open_native_dialog(target)?,
                Statement::WindowClose => self.0.window.request_close(),
                Statement::SecondaryWindow(target, command) => {
                    self.secondary_window_command(target, *command)?;
                }
                Statement::WindowCommand(method, enabled) => {
                    let enabled = enabled
                        .as_ref()
                        .map(|expr| match self.evaluate(expr, args)? {
                            Value::Bool(value) => Ok(value),
                            _ => Err(evaluation("expected a boolean full-screen argument")),
                        })
                        .transpose()?;
                    let command = method
                        .action(enabled)
                        .ok_or_else(|| evaluation("invalid window command arguments"))?;
                    self.0.window.request(command);
                }
                Statement::Return(expression) => return Ok(Some((expression, locals))),
            }
        }
        Ok(None)
    }

    fn execute_loop(
        &self,
        model: Value,
        indexed: bool,
        body: &[Statement],
        args: &[Value],
    ) -> Result<()> {
        let mut iteration = args.to_vec();
        let mut visit = |index, value| {
            iteration.truncate(args.len());
            iteration.push(value);
            if indexed {
                iteration.push(Value::Int(index));
            }
            self.execute_statements(body, &iteration).map(|_| ())
        };
        let items: Box<dyn Iterator<Item = Value>> = match model_value(model) {
            Value::Int(count) => {
                for index in 0..count {
                    visit(index, Value::Int(index))?;
                }
                return Ok(());
            }
            Value::InstanceTable3D(table) => {
                Box::new(table.into_instances().map(Value::Instance3D))
            }
            Value::IntModel(items) => Box::new(items.into_snapshot().into_iter().map(Value::Int)),
            Value::StringModel(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::String))
            }
            Value::DateModel(items) => Box::new(items.into_snapshot().into_iter().map(Value::Date)),
            Value::Hit3DList(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::Hit3D))
            }
            Value::PhysicsContact3DList(items) => Box::new(
                items
                    .into_snapshot()
                    .into_iter()
                    .map(Value::PhysicsContact3D),
            ),
            Value::PhysicsHit3DList(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::PhysicsHit3D))
            }
            Value::RecordList(items) => {
                Box::new(items.into_snapshot().1.into_iter().map(Value::Record))
            }
            Value::TouchPoints(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::TouchPoint))
            }
            _ => return Err(evaluation("for requires a model or an integer count")),
        };
        for (index, item) in items.enumerate() {
            visit(index as i64, item)?;
        }
        Ok(())
    }

    fn borrow_text_argument(&self, expression: &Expr) -> Result<Option<Rc<Value>>> {
        let binding = match expression.as_ref() {
            Expression::Read(member) if member.owner == "root" => self.0.values.get(member),
            Expression::ReadRoot(member, index) => self
                .0
                .values
                .root_at(*index, member)
                .or_else(|| self.0.values.get(member)),
            _ => None,
        };
        if let Some(binding) = binding
            && binding.input.is_none()
            && binding.definition.ty == ValueType::String
            && let PropertySource::Initial(initial) = &binding.definition.source
        {
            binding
                .value
                .try_get_shared(|| self.evaluate(initial, &[]))
                .map(Some)
        } else {
            Ok(None)
        }
    }

    fn arguments(&self, expressions: &[Expr], args: &[Value]) -> Result<Vec<Value>> {
        expressions
            .iter()
            .map(|expr| self.evaluate(expr, args))
            .collect()
    }

    fn media_slot(&self, key: &str) -> Rc<xrack_runtime::MediaSlot> {
        self.0
            .media
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    fn playback_slot(&self, key: &str) -> Rc<ImagePlaybackSlot> {
        self.0
            .image_playback
            .borrow_mut()
            .entry(key.to_owned())
            .or_default()
            .clone()
    }

    fn cached_visual(&self, slot: VisualSlot, value: &Expr, initial: bool) -> Result<Value> {
        // Table commands sample expressions against the row passed to the command.
        if self.0.row.as_ref().is_some_and(|row| row.sampled) {
            return self.evaluate(value, &[]);
        }
        let mut owner = self.clone();
        if slot.uses_component_scope() {
            // Repeated scopes share invariants with their owning component.
            // Component instances inside a row still have independent state.
            while let Some(parent) = owner.row_owner() {
                owner = parent;
            }
        }
        let cache = owner.0.visual_cache.borrow_mut().property(slot);
        if initial {
            cache.try_get_once(|| owner.evaluate(value, &[]))
        } else {
            cache.try_get(|| owner.evaluate(value, &[]))
        }
    }

    #[cfg(test)]
    pub(crate) fn visual_cache_state(&self) -> BTreeMap<VisualCacheGroup, bool> {
        self.0.visual_cache.borrow().state()
    }

    pub(crate) fn evaluate(&self, expression: &Expr, args: &[Value]) -> Result<Value> {
        use Expression::*;
        match expression.as_ref() {
            Literal(value) => Ok(value.clone()),
            CachedVisual(group, value) => self.cached_visual(*group, value, false),
            CachedInitializer(group, value) => self.cached_visual(*group, value, true),
            Read(member) => self.read(member),
            ReadRoot(member, index) => self.read_root_at(member, *index),
            GeometryRead(target, metric) => self.geometry_read(target, *metric),
            ScenePreloadReady(target) => {
                self.geometry_value(target, |handle| handle.preload_ready().into())
            }
            SceneTextureSize(target, axis) => {
                self.geometry_value(target, |handle| handle.scene_texture_size(*axis).into())
            }
            SpatialPoseRead(target, property) if property == "node-reference" => {
                self.geometry_value(target, |handle| handle.spatial_node_reference().into())
            }
            SpatialBoundsRead(target, bounds) => self.geometry_value(target, |handle| {
                Value::Bounds3D(handle.spatial_bounds(*bounds == SpatialBoundsProperty::World))
            }),
            SpatialPoseRead(target, property) => self
                .geometry_value(target, |handle| handle.spatial_pose().read(property))?
                .ok_or_else(|| Error::Invalid(format!("unknown spatial pose property {property}"))),
            CharacterStateRead(target, property) => self.geometry_value(target, |handle| {
                Ok(match property.as_str() {
                    "body-handle" => Value::Int(handle.character_body_handle()),
                    "collisions" => Value::Int(handle.character_collisions()),
                    "grounded" => Value::Bool(handle.character_grounded()),
                    "support-body" => Value::Int(handle.character_support_body()),
                    "carried-motion" => Value::Vector3D(handle.character_carried_motion()),
                    "air-jumps-left" => Value::Int(handle.character_air_jumps_left()),
                    "air-jump-count" => Value::Int(handle.character_air_jump_count()),
                    _ => {
                        return Err(Error::Invalid(format!(
                            "unknown character state property {property}"
                        )));
                    }
                })
            })?,
            Camera2DCenter(target) => {
                self.geometry_value(target, |handle| handle.camera_2d_center().into())
            }
            Trigger3DRead(target, property) => self.geometry_value(target, |handle| {
                Ok(match property.as_str() {
                    "overlap-count" => Value::Int(handle.trigger_overlap_count()),
                    "overlap-handles" => Value::IntModel(handle.trigger_overlap_handles()),
                    _ => return Err(evaluation("unknown Trigger3D occupancy property")),
                })
            })?,
            Camera2DQuery(target, to_world, inputs) => {
                let inputs = self.arguments(inputs, args)?;
                let (point, fallback) = match inputs.as_slice() {
                    [Value::Point2D(point)] => (*point, xrack_runtime::Point2D::default()),
                    [Value::Point2D(point), Value::Point2D(fallback)] => (*point, *fallback),
                    _ => return Err(evaluation("expected one or two Camera2D points")),
                };
                self.geometry_value(target, |handle| {
                    handle.camera_2d_map(point, *to_world, fallback).into()
                })
            }
            SpatialPoseQuery(target, method, inputs) => {
                let inputs = self.arguments(inputs, args)?;
                if xrack_syntax::builtins::camera_viewport_method(method).is_some() {
                    let (point, fallback) = match inputs.as_slice() {
                        [Value::Point3D(point)] => (*point, xrack_runtime::Point3D::default()),
                        [Value::Point3D(point), Value::Point3D(fallback)] => (*point, *fallback),
                        _ => {
                            return Err(evaluation("expected one or two camera coordinate points"));
                        }
                    };
                    let mapped = self.geometry_value(target, |handle| {
                        if method.as_str() == "map-to-viewport" {
                            handle.map_to_viewport(point)
                        } else {
                            handle.map_from_viewport(point)
                        }
                    })?;
                    return Ok(mapped.unwrap_or(fallback).into());
                }
                self.geometry_value(target, |handle| handle.spatial_pose().map(method, &inputs))?
                    .ok_or_else(|| {
                        Error::Invalid(format!("incorrect spatial coordinate conversion {method}"))
                    })
            }
            SceneViewQuery(target, method, inputs) => {
                self.scene_view_query(target, method, &self.arguments(inputs, args)?)
            }
            ViewportRead(target, metric) => Ok(metric.read(&self.viewport(target)?)),
            Dynamic(target, names, values) => self.dynamic_expression(target, names, values, args),
            LoaderExternalStatus(target, source) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader source URL"));
                };
                Ok(Value::String(self.external_loader(target).status(&source)))
            }
            LoaderMounted(target, selection) => Ok(Value::Bool(
                self.loader_slot(target)
                    .is_mounted(self.int_argument(selection, args)?),
            )),
            Loader3DProgress(target, source) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader3D source URL"));
                };
                Ok(Value::Float(self.external_loader(target).progress(&source)))
            }
            LoaderExternalScene(target, source, placement) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader source URL"));
                };
                let loader = self.external_loader(target);
                let scene = if self
                    .definition()
                    .root
                    .find_key(target)
                    .is_some_and(|element| {
                        matches!(element.visual, Visual::Builtin(ItemKind::Loader3D))
                    }) {
                    if let Some((scene, mount)) = loader.mounted_scene(&source) {
                        Some(
                            mount.place_scene_with_appearance(
                                scene,
                                placement
                                    .as_deref()
                                    .map(|placement| self.scene_mount_placement(placement, args))
                                    .transpose()?
                                    .unwrap_or_default(),
                            ),
                        )
                    } else {
                        None
                    }
                } else {
                    loader.scene_model(&source)
                };
                Ok(Value::SceneObjects(scene.unwrap_or_default()))
            }
            Repeater3DScene(target, placement) => {
                let repeater = self
                    .definition()
                    .root
                    .find_key(target)
                    .ok_or_else(|| evaluation("missing Repeater3D"))?;
                let template = repeater
                    .children
                    .first()
                    .ok_or_else(|| evaluation("missing Repeater3D delegate"))?;
                Ok(Value::SceneObjects(
                    self.repeat_state(template).scene_model(
                        self,
                        template,
                        placement
                            .as_deref()
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?,
                    )?,
                ))
            }
            LoaderScene(target, selection, placement) => {
                let model = usize::try_from(self.int_argument(selection, args)?)
                    .ok()
                    .and_then(|index| self.mounted_loader_scene(target, index));
                let scene = match model {
                    Some((scene, Some(mount))) => mount.place_scene_with_appearance(
                        scene,
                        placement
                            .as_deref()
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?
                            .unwrap_or_default(),
                    ),
                    Some((scene, None)) => scene,
                    None => Arc::default(),
                };
                Ok(Value::SceneObjects(scene))
            }
            StackRead(target, read) => Ok(crate::stack::read(
                self.stack_snapshot_by_key(target)?.as_ref(),
                read,
            )),
            SplitSave(target) => self.save_split_state_by_key(target).map(Value::String),
            SplitResizing(target) => self.split_resizing(target).map(Value::Bool),
            TreeQuery(target, query, key) => {
                self.tree_query(target, *query, self.int_argument(key, args)?)
            }
            SelectionKeys(target) => self.selected_view_keys(target),
            ListSelectionRead(owner) => self.selected_list_index(owner).map(Value::Int),
            ListRowSelected(target, row) => {
                let row = self.int_argument(row, args)?;
                let (owner, view) = self.element_owner(target)?;
                Ok(Value::Bool(owner.list_selection_info(view, row)?.1))
            }
            ViewCount { owner, source } => self
                .view_count(owner, *source)
                .map(|count| Value::Int(count as i64)),
            ViewIndex(target, index, direction) => {
                let index = self.int_argument(index, args)?;
                direction
                    .try_query(index, |index, direction| {
                        self.view_index(target, index, direction)
                    })
                    .map(Value::Int)
            }
            ViewIndexForKey(target, key) => {
                let key = self.int_argument(key, args)?;
                let (owner, view) = self.element_owner(target)?;
                owner
                    .index_for_business_key(view, &owner.view_model(view)?, key)
                    .map(Value::Int)
            }
            TableRead(target, read) => self.table_read(target, *read),
            ScrollControlRead(member) => self.scroll_control_read(member),
            ImageDimension(input, axis) => {
                let source = image_asset(self.evaluate(input, args)?)?;
                Ok(Value::Int(i64::from(source.size()[*axis])))
            }
            NineSlice(input, edges) => {
                let source = image_asset(self.evaluate(input, args)?)?;
                source
                    .with_nine_slice(*edges)
                    .map(Value::ImageAsset)
                    .map_err(|error| evaluation(error.to_string()))
            }
            TextAccepts(target) => {
                let (owner, element) = self.element_owner(target)?;
                owner.text_acceptance(element).map(Value::Bool)
            }
            TextValidity(target) => {
                let (owner, element) = self.element_owner(target)?;
                let Some(text) = owner.text_validation_draft(element)? else {
                    return Ok(Value::InputValidity(xrack_runtime::InputValidity::Invalid));
                };
                owner
                    .check_text_validity(element, &text)
                    .map(Value::InputValidity)
            }
            MediaRead(member) => self
                .media_slot(&member.owner)
                .read(&member.name)
                .ok_or_else(|| evaluation("invalid MediaPlayer state property")),
            ImagePlaybackRead(member) => {
                let slot = self.playback_slot(&member.owner);
                let metric = match member.name.as_str() {
                    "current-frame" => slot.current_frame(),
                    "frame-count" => slot.frame_count(),
                    _ => return Err(evaluation("invalid image playback metric")),
                };
                Ok(Value::Int(metric))
            }
            Param(index) => args
                .get(*index)
                .map(callback_parameter)
                .ok_or_else(|| evaluation("unbound parameter")),
            RowParam(name) => self.row_parameter(name),
            SplitHandleParam(parameter) => self
                .0
                .split_input
                .get()
                .map(|input| parameter.value(input))
                .ok_or_else(|| evaluation("split handle parameter outside a handle")),
            CalendarCellParam(parameter) => self
                .0
                .calendar_input
                .get()
                .map(|cell| parameter.read(cell))
                .ok_or_else(|| evaluation("calendar cell parameter outside a DayCell")),
            ListSectionParam(parameter) => self
                .0
                .section_input
                .borrow()
                .as_ref()
                .map(|input| parameter.read(input))
                .ok_or_else(|| evaluation("section parameter outside a SectionHeader")),
            ComboOptionParam(parameter) => self
                .0
                .combo_option_input
                .borrow()
                .as_ref()
                .map(|input| parameter.read(input))
                .ok_or_else(|| evaluation("option parameter outside a choice template")),
            Unary(operator, operand) => {
                let value = self.evaluate(operand, args)?;
                match (operator, value) {
                    (UnaryOperator::Not, Value::Bool(v)) => Ok(Value::Bool(!v)),
                    (UnaryOperator::Negate, Value::Int(v)) => Ok(Value::Int(v.wrapping_neg())),
                    (UnaryOperator::Negate, Value::Float(v)) => Ok(Value::Float(-v)),
                    (UnaryOperator::Negate, Value::Length(Length(v))) => {
                        Ok(Value::Length(Length(-v)))
                    }
                    _ => Err(evaluation("invalid unary operand")),
                }
            }
            Concat(parts) => {
                enum Fragment<'a> {
                    Static(&'a str),
                    Owned(String),
                    Shared(Rc<Value>),
                }
                impl AsRef<str> for Fragment<'_> {
                    fn as_ref(&self) -> &str {
                        match self {
                            Self::Static(text) => text,
                            Self::Owned(text) => text,
                            Self::Shared(value) => match value.as_ref() {
                                Value::String(text) => text,
                                _ => {
                                    unreachable!("string type checked when preparing the fragment")
                                }
                            },
                        }
                    }
                }

                let parts = parts
                    .iter()
                    .map(|part| match part {
                        crate::TextPart::Static(text) => Ok(Fragment::Static(text.as_ref())),
                        crate::TextPart::Dynamic(expression) => {
                            let Some(value) = self.borrow_text_argument(expression)? else {
                                return match self.evaluate(expression, args)? {
                                    Value::String(text) => Ok(Fragment::Owned(text)),
                                    _ => Err(evaluation("string concatenation requires strings")),
                                };
                            };
                            if !matches!(value.as_ref(), Value::String(_)) {
                                return Err(evaluation("string concatenation requires strings"));
                            }
                            Ok(Fragment::Shared(value))
                        }
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Value::String(xrack_runtime::concat_text(parts)))
            }
            Binary(operator, lhs, rhs) => {
                let left = self.evaluate(lhs, args)?;
                if (*operator == BinaryOperator::And && left == Value::Bool(false))
                    || (*operator == BinaryOperator::Or && left == Value::Bool(true))
                {
                    return Ok(left);
                }
                binary(self.program(), *operator, left, self.evaluate(rhs, args)?)
            }
            EnumMatch {
                name,
                subject,
                cases,
            } => {
                let value = self.evaluate(subject, args)?;
                self.program().validate_host_value(
                    &ValueType::Record(name.clone()),
                    &value,
                    "match scrutinee",
                )?;
                let Value::Record(record) = value else {
                    return Err(evaluation("enum match requires a record value"));
                };
                let case = crate::host::enum_index(&record)
                    .and_then(|index| cases.get(index))
                    .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
                if case.fields.is_empty() {
                    return self.evaluate(&case.result, args);
                }
                let mut locals = Vec::with_capacity(args.len() + case.fields.len());
                locals.extend_from_slice(args);
                for field in &case.fields {
                    let value = record
                        .field(field)
                        .ok_or_else(|| evaluation("missing enum payload value"))?;
                    locals.push(value.clone());
                }
                self.evaluate(&case.result, &locals)
            }
            MatchEnum(discriminant, arms) => {
                let Value::Int(discriminant) = self.evaluate(discriminant, args)? else {
                    return Err(evaluation("enum discriminant must be an int"));
                };
                let arm = usize::try_from(discriminant)
                    .ok()
                    .and_then(|index| arms.get(index))
                    .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
                self.evaluate(arm, args)
            }
            Select(condition, yes, no) => match self.evaluate(condition, args)? {
                Value::Bool(true) => self.evaluate(yes, args),
                Value::Bool(false) => self.evaluate(no, args),
                _ => Err(evaluation("invalid condition")),
            },
            Cast(input) => match self.evaluate(input, args)? {
                Value::Int(v) => Ok(Value::Float(v as f64)),
                Value::Percent(v) => Ok(Value::Float(v.0)),
                _ => Err(evaluation("invalid cast operand")),
            },
            MathFunction(kind, inputs) => math_function(*kind, &self.arguments(inputs, args)?),
            PhysicsFunction(kind, inputs) => physics_function(
                *kind,
                &self.arguments(inputs, args)?,
                self.program(),
                &self.0.binding_lifetime,
            ),
            GeometryFunction(kind, inputs) => {
                geometry_function(*kind, &self.arguments(inputs, args)?, self.program())
            }
            StringFunction(kind, inputs) => {
                let mut owned = [None, None, None];
                let mut shared = [None, None, None];
                let mut refs = [&Value::Bool(false); 3];
                if inputs.len() > refs.len() {
                    return Err(evaluation("invalid string function arity"));
                }
                for (index, input) in inputs.iter().enumerate() {
                    if let Some(value) = self.borrow_text_argument(input)? {
                        shared[index] = Some(value);
                    } else {
                        owned[index] = Some(self.evaluate(input, args)?);
                    }
                }
                for index in 0..inputs.len() {
                    refs[index] = shared[index]
                        .as_deref()
                        .or(owned[index].as_ref())
                        .unwrap_or(&Value::Bool(false));
                }
                string_function(*kind, &refs[..inputs.len()])
            }
            SceneMeasurePath(scene, points) => {
                use xrack_runtime::scene3d::{MeasurePoint3D, measure_path};
                let (Value::SceneObjects(scene), Value::RecordList(rows)) =
                    (self.evaluate(scene, args)?, self.evaluate(points, args)?)
                else {
                    return Err(evaluation("invalid scene measurement path"));
                };
                let measured = measure_path(
                    &scene,
                    rows.model(),
                    |row| match (
                        row.field("follow"),
                        row.field("position"),
                        row.field("anchor"),
                    ) {
                        (Some(Value::Bool(true)), _, Some(Value::SurfaceAnchor3D(anchor))) => {
                            MeasurePoint3D::Surface(anchor.clone())
                        }
                        (Some(Value::Bool(false)), Some(Value::Point3D(point)), _) => {
                            MeasurePoint3D::Fixed(*point)
                        }
                        _ => MeasurePoint3D::Surface(Default::default()),
                    },
                    |row, measured| {
                        row.with_overrides(vec![
                            ("position", Value::Point3D(measured.position)),
                            ("valid", Value::Bool(measured.valid)),
                            ("segment", Value::Float(measured.segment)),
                            ("distance", Value::Float(measured.distance)),
                        ])
                    },
                );
                Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                    rows.name(),
                    measured,
                )))
            }
            ModelProjection {
                model,
                field,
                option,
                filter,
                exact,
            } => {
                let Value::RecordList(rows) = self.evaluate(model, args)? else {
                    return Err(evaluation("model projection requires a record model"));
                };
                fn read_field<'a>(
                    row: &'a xrack_runtime::RecordValue,
                    field: &[String],
                ) -> Option<&'a str> {
                    match row.field_path(field) {
                        Some(Value::String(text)) => Some(text.as_str()),
                        _ => None,
                    }
                }
                let projected = match self.evaluate(option, args)? {
                    Value::String(query) if *filter => {
                        if *exact {
                            let path = field.clone();
                            rows.model()
                                .lookup_text(&field.join("."), &query, move |row| {
                                    read_field(row, &path)
                                })
                        } else {
                            let path = field.clone();
                            rows.model()
                                .filter_text_indexed(&field.join("."), &query, move |row| {
                                    read_field(row, &path)
                                })
                        }
                    }
                    Value::Bool(descending) if !*filter => {
                        let model = rows.model();
                        if model
                            .inspect_rows(0, 1, |row| read_field(row, field).is_some())
                            .1
                            == [true]
                        {
                            let path = field.clone();
                            return Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                                rows.name(),
                                model.sorted_text_indexed(
                                    &field.join("."),
                                    descending,
                                    move |row| read_field(row, &path),
                                ),
                            )));
                        }
                        model.sorted(descending, |a, b| {
                            match (a.field_path(field), b.field_path(field)) {
                                (Some(Value::String(a)), Some(Value::String(b))) => a.cmp(b),
                                (Some(Value::Int(a)), Some(Value::Int(b))) => a.cmp(b),
                                _ => std::cmp::Ordering::Equal,
                            }
                        })
                    }
                    _ => return Err(evaluation("invalid model projection argument")),
                };
                Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                    rows.name(),
                    projected,
                )))
            }
            ModelCount(input) | ModelIsEmpty(input) => {
                let count = match self.evaluate(input, args)? {
                    Value::StringList(rows) => rows.len(),
                    Value::StringModel(rows) => rows.len(),
                    Value::IntList(rows) => rows.len(),
                    Value::IntModel(rows) => rows.len(),
                    Value::InstanceTable3D(table) => table.len(),
                    Value::Hit3DList(rows) => rows.len(),
                    Value::PhysicsContact3DList(rows) => rows.len(),
                    Value::PhysicsHit3DList(rows) => rows.len(),
                    Value::DateList(rows) => rows.len(),
                    Value::DateModel(rows) => rows.len(),
                    Value::RecordList(rows) => rows.model().len(),
                    _ => return Err(evaluation("model count requires a model")),
                };
                Ok(if matches!(expression.as_ref(), ModelIsEmpty(_)) {
                    Value::Bool(count == 0)
                } else {
                    Value::Int(count as i64)
                })
            }
            ModelSumPrefix {
                model,
                field,
                end,
                sign,
            } => {
                let (Value::RecordList(rows), Value::Int(end), Value::Int(sign)) = (
                    self.evaluate(model, args)?,
                    self.evaluate(end, args)?,
                    self.evaluate(sign, args)?,
                ) else {
                    return Err(evaluation("invalid model sum arguments"));
                };
                Ok(Value::Float(rows.model().sum_prefix(end, sign, |row| {
                    field.read(row, |rows, path| {
                        rows.model()
                            .sum_prefix(i64::MAX, sign, |item| model_number(item, path))
                    })
                })))
            }
            ModelNumericBound {
                model,
                field,
                fallback,
                upper,
            } => {
                let (Value::RecordList(rows), Value::Float(fallback), Value::Bool(upper)) = (
                    self.evaluate(model, args)?,
                    self.evaluate(fallback, args)?,
                    self.evaluate(upper, args)?,
                ) else {
                    return Err(evaluation("invalid model bound arguments"));
                };
                let bound = rows.model().numeric_bound(upper, |row| {
                    field.read(row, |rows, path| {
                        rows.model()
                            .numeric_bound(upper, |item| model_number(item, path))
                    })
                });
                Ok(Value::Float(if bound.is_finite() {
                    bound
                } else {
                    fallback
                }))
            }
            ModelNearestIndex(model, field, target) => {
                let (Value::RecordList(rows), Value::Float(target)) =
                    (self.evaluate(model, args)?, self.evaluate(target, args)?)
                else {
                    return Err(evaluation("invalid model nearest index arguments"));
                };
                Ok(Value::Int(rows.model().nearest_index(target, |row| {
                    field.read(row, |_, _| f64::NAN)
                })))
            }
            ModelIndexOf(model, field, key) => {
                let (Value::RecordList(rows), Value::String(key)) =
                    (self.evaluate(model, args)?, self.evaluate(key, args)?)
                else {
                    return Err(evaluation("invalid model index arguments"));
                };
                Ok(Value::Int(rows.model().first_index(|row| {
                    matches!(row.field_path(field), Some(Value::String(text)) if text == &key)
                })))
            }
            ModelAt(model, index, fallback) => {
                let model = self.evaluate(model, args)?;
                let Value::Int(index) = self.evaluate(index, args)? else {
                    return Err(evaluation("model row index requires an int"));
                };
                let row = match model {
                    Value::StringList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .cloned()
                        .map(Value::String),
                    Value::StringModel(rows) => rows.row_at(index).map(Value::String),
                    Value::IntList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .copied()
                        .map(Value::Int),
                    Value::IntModel(rows) => rows.row_at(index).map(Value::Int),
                    Value::DateList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .copied()
                        .map(Value::Date),
                    Value::DateModel(rows) => rows.row_at(index).map(Value::Date),
                    Value::InstanceTable3D(table) => table.row_at(index).map(Value::Instance3D),
                    Value::Hit3DList(rows) => rows.row_at(index).map(Value::Hit3D),
                    Value::PhysicsContact3DList(rows) => {
                        rows.row_at(index).map(Value::PhysicsContact3D)
                    }
                    Value::PhysicsHit3DList(rows) => rows.row_at(index).map(Value::PhysicsHit3D),
                    Value::RecordList(rows) => {
                        self.program().record_at(&rows, index)?.map(Value::Record)
                    }
                    _ => return Err(evaluation("model row requires a model")),
                };
                row.map_or_else(|| self.evaluate(fallback, args), Ok)
            }
            ColorFunction(kind, inputs) => color_function(*kind, &self.arguments(inputs, args)?),
            Locale => Ok(Value::String(
                self.0.locale.locale(self.0.program.translations.as_deref()),
            )),
            SystemAppearance(property) => {
                use xrack_syntax::builtins::SystemAppearanceProperty::*;
                let appearance = &self.0.system_appearance;
                Ok(match property {
                    ColorScheme => Value::ColorScheme(appearance.color_scheme()),
                    LayoutDirection => Value::LayoutDirection(appearance.layout_direction()),
                    IncreasedContrast => Value::Bool(appearance.increased_contrast()),
                    ReduceMotion => Value::Bool(appearance.reduce_motion()),
                })
            }
            FormatNumber(input, decimals) => {
                let input = self.evaluate(input, args)?;
                let Value::Int(decimals) = self.evaluate(decimals, args)? else {
                    return Err(evaluation("number format precision requires an int"));
                };
                let locale = &self.0.locale;
                let catalog = self.0.program.translations.as_deref();
                let text = match input {
                    Value::Int(value) => locale.format_number_int(catalog, value, decimals),
                    Value::Float(value) => locale.format_number_float(catalog, value, decimals),
                    _ => return Err(evaluation("number format requires an int or float")),
                };
                Ok(Value::String(text))
            }
            ParseNumber(input, fallback) => {
                let Value::String(input) = self.evaluate(input, args)? else {
                    return Err(evaluation("number parsing requires a string"));
                };
                let Value::Float(fallback) = self.evaluate(fallback, args)? else {
                    return Err(evaluation("number parsing fallback requires a float"));
                };
                Ok(Value::Float(self.0.locale.parse_number(
                    self.0.program.translations.as_deref(),
                    &input,
                    fallback,
                )))
            }
            FormatFixed(input, precision) => {
                Ok(Value::String(match self.evaluate(input, args)? {
                    Value::Int(value) => xrack_runtime::format_fixed_int(value, *precision),
                    Value::Float(value) => xrack_runtime::format_fixed_float(value, *precision),
                    _ => return Err(evaluation("fixed precision requires an int or float")),
                }))
            }
            Round(input) => match self.evaluate(input, args)? {
                Value::Float(value) => Ok(Value::Int(xrack_runtime::round_to_int(value))),
                _ => Err(evaluation("round requires a float operand")),
            },
            Stringify(input) => Ok(Value::String(match self.evaluate(input, args)? {
                Value::Int(v) => v.to_string(),
                Value::Float(v) => v.to_string(),
                Value::Bool(v) => v.to_string(),
                Value::Date(v) => v.to_string(),
                Value::Time(v) => v.to_string(),
                _ => return Err(evaluation("invalid stringify operand")),
            })),
            SolidBrush(input) => match self.evaluate(input, args)? {
                Value::Color(color) => Ok(Value::Brush(Brush::Solid(color))),
                _ => Err(evaluation("invalid brush operand")),
            },
            Gradient {
                angle,
                stops,
                cache,
            } => {
                let build = || {
                    let angle_degrees = angle
                        .as_ref()
                        .map(|angle| match self.evaluate(angle, args)? {
                            Value::Float(degrees) => Ok(degrees),
                            _ => Err(evaluation("invalid gradient angle")),
                        })
                        .transpose()?;
                    let stops = stops
                        .iter()
                        .map(|(color, offset)| {
                            let Value::Color(color) = self.evaluate(color, args)? else {
                                return Err(evaluation("invalid gradient stop color"));
                            };
                            let Value::Float(offset) = self.evaluate(offset, args)? else {
                                return Err(evaluation("invalid gradient stop offset"));
                            };
                            Ok(GradientStop { color, offset })
                        })
                        .collect::<Result<Vec<_>>>()?
                        .into();
                    let brush = if let Some(angle_degrees) = angle_degrees {
                        Brush::Linear {
                            angle_degrees,
                            stops,
                        }
                    } else {
                        Brush::Radial { stops }
                    };
                    Ok(Value::Brush(brush))
                };
                if let Some(cache) = cache {
                    cache.get_or_init(build).clone()
                } else {
                    build()
                }
            }
            StateSelect(index) => self.select_state(*index).map(Value::Int),
            Translate { id, arguments } => {
                use xrack_runtime::TranslationValue;
                let catalog = self
                    .0
                    .program
                    .translations
                    .as_ref()
                    .ok_or_else(|| evaluation("missing translation catalog"))?;
                let args = arguments
                    .iter()
                    .map(|(name, expr)| {
                        let value = match self.evaluate(expr, args)? {
                            Value::Int(value) => TranslationValue::from(value),
                            Value::Float(value) => TranslationValue::from(value),
                            Value::String(value) => TranslationValue::from(value),
                            _ => return Err(evaluation("invalid translation argument")),
                        };
                        Ok((name.as_str(), value))
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Value::String(catalog.translate(&self.0.locale, id, &args)))
            }
            Record { name, fields, base } => {
                let values = fields
                    .iter()
                    .map(|(field, value)| Ok((field.as_str(), self.evaluate(value, args)?)))
                    .collect::<Result<Vec<_>>>()?;
                if let Some(base) = base {
                    let Value::Record(base) = self.evaluate(base, args)? else {
                        return Err(evaluation("record update requires a record base"));
                    };
                    return Ok(Value::Record(base.with_overrides(values)));
                }
                Ok(Value::Record(RecordValue::new(
                    name.clone(),
                    values
                        .into_iter()
                        .map(|(field, value)| (field.to_owned(), value))
                        .collect(),
                )))
            }
            RecordArray(name, items) => {
                let mut rows = Vec::with_capacity(items.len());
                let mut invalid_row = false;
                for item in items {
                    match self.evaluate(item, args)? {
                        Value::Record(row) if row.name() == name.as_ref() => rows.push(row),
                        _ => invalid_row = true,
                    }
                }
                // Evaluate later operands even if an earlier item has the wrong type.
                if invalid_row {
                    return Err(evaluation("invalid record list item"));
                }
                Ok(Value::RecordList(xrack_runtime::RecordList::new(
                    name.clone(),
                    rows,
                )))
            }
            ActionGroupRead(target) => self.action_group_value(target),
            MeshLoaderRead(target, field, placement) => {
                let loader = self.mesh_loader(target);
                Ok(match field.as_str() {
                    "asset" => loader.asset().into(),
                    "bounds" => loader.bounds().into(),
                    "scene-model" | "world-bounds" => {
                        let placement = placement
                            .as_deref()
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?
                            .unwrap_or_default();
                        if field == "scene-model" {
                            loader.scene_model_placed(placement).into()
                        } else {
                            loader.world_bounds(placement).into()
                        }
                    }
                    "status" => loader.status().into(),
                    "error" => loader.error().into(),
                    "request-revision" => loader.request_revision().into(),
                    _ => return Err(evaluation("invalid MeshLoader3D output")),
                })
            }
            NativeDialogRead(target, field) => self.native_dialog_read(target, *field),
            WindowRead(metric) => Ok(self.0.window.get(*metric).into()),
            WindowGeometryRead(xrack_runtime::WindowGeometryProperty::KeyboardVisible) => {
                Ok(self.0.window.keyboard_visible().into())
            }
            WindowGeometryRead(property) => Ok(self.0.window.geometry_length(*property).into()),
            WindowApplicationState => Ok(self.0.window.application_state().into()),
            HoverRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(read.read(&owner.hover_handle(element)))
            }
            GestureRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(owner.0.gestures.read(&element.key, *read))
            }
            PointerRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(read.read(&owner.pointer_handle(element)))
            }
            PointerButtons(items) => {
                let buttons = self
                    .arguments(items, args)?
                    .into_iter()
                    .map(|value| match value {
                        Value::PointerButton(button) => Ok(button),
                        _ => Err(evaluation("expected a pointer button")),
                    })
                    .collect::<Result<xrack_runtime::PointerButtons>>()?;
                Ok(Value::PointerButtons(buttons))
            }
            TextSelectionRead(member) => {
                let handle = self.focus_handle(&member.owner)?;
                Ok(match member.name.as_str() {
                    "cursor-offset" => Value::Int(handle.cursor_offset()),
                    "selection-start-offset" => Value::Int(handle.selection_start_offset()),
                    "selection-end-offset" => Value::Int(handle.selection_end_offset()),
                    "selected-text" => Value::String(handle.selected_text()),
                    _ => return Err(evaluation("invalid text selection property")),
                })
            }
            TextCommandAvailable(member) => {
                let handle = self.focus_handle(&member.owner)?;
                Ok(Value::Bool(match member.name.as_str() {
                    "can-undo" => handle.can_undo(),
                    "can-redo" => handle.can_redo(),
                    "can-cut" => handle.can_cut(),
                    "can-copy" => handle.can_copy(),
                    _ => return Err(evaluation("invalid text command property")),
                }))
            }
            FocusRead(target, within) => {
                let handle = self.focus_handle(target)?;
                Ok(Value::Bool(if *within {
                    handle.focus_within()
                } else {
                    handle.has_focus()
                }))
            }
            GameClockTick(target) => self.game_clock_tick(target).map(Value::Int),
            Area2DRead(target, property) => {
                let mounts = self.0.binding_lifetime.item_mounts();
                Ok(match property.as_str() {
                    "overlap-count" => Value::Int(mounts.area_2d_overlap_count(target)),
                    "overlap-handles" => Value::IntModel(mounts.area_2d_overlap_handles(target)),
                    "overlap-tags" => Value::StringModel(mounts.area_2d_overlap_tags(target)),
                    _ => {
                        return Err(Error::Invalid(format!(
                            "unknown Area2D occupancy property {property}"
                        )));
                    }
                })
            }
            GameActionRead(target, method, operands) => {
                let handle = self.focus_handle(target)?;
                let inputs = self.arguments(operands, args)?;
                match (method.as_str(), inputs.as_slice()) {
                    ("action-pressed", [Value::String(action)]) => {
                        Ok(handle.action_pressed(action).into())
                    }
                    ("action-press-count", [Value::String(action)]) => {
                        Ok(handle.action_press_count(action).into())
                    }
                    ("action-release-count", [Value::String(action)]) => {
                        Ok(handle.action_release_count(action).into())
                    }
                    ("action-axis", [Value::String(negative), Value::String(positive)]) => {
                        Ok(handle.action_axis(negative, positive).into())
                    }
                    _ => Err(evaluation("invalid game action query")),
                }
            }
            ComboPopupRead(target, open) => {
                let handle = self
                    .0
                    .combo_popups
                    .get(target)
                    .ok_or_else(|| evaluation("missing ComboBox popup target"))?;
                Ok(if *open {
                    Value::Bool(handle.popup_open())
                } else {
                    Value::Int(handle.highlighted_index())
                })
            }
            ButtonChecked(target) => self.read_button_checked(target).map(Value::Bool),
            RadioChecked { target, group } => self.radio_checked(target, group).map(Value::Bool),
            NavigationActive { target, group } => {
                self.navigation_active(target, group).map(Value::Bool)
            }
            NavigationCount(group) => {
                let (owner, group) = self.element_owner(group)?;
                let count = if let Some(page) = group.children.first()
                    && let Some(repeat) = &page.repeat
                {
                    if repeat.empty {
                        0
                    } else {
                        owner
                            .repeat_state(page)
                            .row_model(&owner, repeat)?
                            .row_count()
                            .min(4096)
                    }
                } else {
                    group.children.len()
                };
                Ok(Value::Int(count as i64))
            }
            NavigationIndex(group) => {
                let (owner, group) = self.element_owner(group)?;
                Ok(Value::Int(
                    owner
                        .navigation_choice(group)?
                        .map_or(-1, |index| index as i64),
                ))
            }
            ToggleStateRead(member) => {
                let (owner, control) = self.element_owner(&member.owner)?;
                let state = owner.toggle_check_state(control)?;
                Ok(if member.name == "checked" {
                    Value::Bool(state == xrack_runtime::CheckState::Checked)
                } else {
                    Value::CheckState(state)
                })
            }
            NumericValueRead(member) => {
                let (owner, control) = self.element_owner(&member.owner)?;
                Ok(owner
                    .control_value(control, &member.name)?
                    .unwrap_or_else(|| {
                        if matches!(control.visual, Visual::Builtin(ItemKind::SpinBox)) {
                            Value::Int(0)
                        } else {
                            Value::Float(0.0)
                        }
                    }))
            }
            RangePositionRead(member) => self.read_range_position(member).map(Value::Float),
            ComboStateRead(member, fallback) => self.read_combo_state(member, fallback),
            ButtonPressed(target) => {
                let (owner, element) = self.element_owner(target)?;
                let handle = owner
                    .0
                    .button_presses
                    .get(&element.key)
                    .ok_or_else(|| evaluation("missing button press state"))?;
                Ok(Value::Bool(handle.pressed()))
            }
            RecordField(input, name) => {
                let value = match self.evaluate(input, args)? {
                    Value::Record(record) => record.field(name).cloned(),
                    _ => None,
                };
                value.ok_or_else(|| evaluation(format!("unknown record field {name}")))
            }
            BuiltinField(input, field) => field
                .read(self.evaluate(input, args)?)
                .ok_or_else(|| evaluation("invalid built-in field operand")),
            MakeWalkResult3D([position, crossings]) => {
                let position = self.evaluate(position, args)?;
                let crossings = self.evaluate(crossings, args)?;
                match (position, crossings) {
                    (Value::Point3D(position), Value::Hit3DList(crossings)) => {
                        Ok(xrack_runtime::WalkResult3D {
                            position,
                            crossings,
                            collision_contacts: None,
                            support: xrack_runtime::Hit3D::default(),
                            grounded: false,
                            hit_wall: false,
                            hit_ceiling: false,
                        }
                        .into())
                    }
                    _ => Err(evaluation("invalid walk result operands")),
                }
            }
            MakeDate([year, month, day]) => Ok(Value::Date(xrack_runtime::Date {
                year: self.int_argument(year, args)?,
                month: self.int_argument(month, args)?,
                day: self.int_argument(day, args)?,
            })),
            DateIsValid(date) => Ok(Value::Bool(self.date_argument(date, args)?.valid())),
            DateWeekday(date) => Ok(Value::Int(
                self.date_argument(date, args)?.weekday().unwrap_or(0),
            )),
            DateMonths(from, to) => {
                let from = self.date_argument(from, args)?;
                let to = self.date_argument(to, args)?;
                Ok(Value::DateModel(from.months_through(to)))
            }
            DateMonthIndex(from, to, date) => {
                let from = self.date_argument(from, args)?;
                let to = self.date_argument(to, args)?;
                let date = self.date_argument(date, args)?;
                Ok(Value::Int(from.month_index(to, date)))
            }
            DateParseIso(text, fallback) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("date parsing requires a string"));
                };
                xrack_runtime::Date::parse_iso(&text).map_or_else(
                    || self.evaluate(fallback, args),
                    |date| Ok(Value::Date(date)),
                )
            }
            DateIsSelectable(inputs) => {
                let inputs = self
                    .arguments(inputs, args)?
                    .into_iter()
                    .map(model_value)
                    .collect::<Vec<_>>();
                let [
                    Value::Date(date),
                    Value::Date(minimum),
                    Value::Date(maximum),
                    Value::IntModel(weekdays),
                    Value::DateModel(dates),
                ] = inputs.as_slice()
                else {
                    return Err(evaluation(
                        "date constraints require dates and weekday and date models",
                    ));
                };
                Ok(Value::Bool(
                    date.is_selectable(*minimum, *maximum, weekdays, dates),
                ))
            }
            DateAddDays(date, offset, fallback) | DateAddMonths(date, offset, fallback) => {
                let date = self.date_argument(date, args)?;
                let offset = self.int_argument(offset, args)?;
                let shifted = if matches!(expression.as_ref(), DateAddDays(..)) {
                    date.add_days(offset)
                } else {
                    date.add_months_clamped(offset)
                };
                match shifted {
                    Some(date) => Ok(Value::Date(date)),
                    None => self.evaluate(fallback, args),
                }
            }
            TimeParseIso(text, fallback) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("time parsing requires a string"));
                };
                xrack_runtime::Time::parse_iso(&text).map_or_else(
                    || self.evaluate(fallback, args),
                    |time| Ok(Value::Time(time)),
                )
            }
            TimeIsValidIso(text) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("time validation requires a string"));
                };
                Ok(Value::Bool(xrack_runtime::Time::parse_iso(&text).is_some()))
            }
            TimeFormatIso(time, show_seconds) => {
                let (Value::Time(time), Value::Bool(show_seconds)) = (
                    self.evaluate(time, args)?,
                    self.evaluate(show_seconds, args)?,
                ) else {
                    return Err(evaluation("time formatting requires a Time and a boolean"));
                };
                Ok(Value::String(time.format_iso(show_seconds)))
            }
            TimeInRange(time, minimum, maximum) => {
                let (Value::Time(time), Value::Time(minimum), Value::Time(maximum)) = (
                    self.evaluate(time, args)?,
                    self.evaluate(minimum, args)?,
                    self.evaluate(maximum, args)?,
                ) else {
                    return Err(evaluation("time bounds require Time values"));
                };
                Ok(Value::Bool(time.in_range(minimum, maximum)))
            }
            MakeTime([hour, minute, second]) => Ok(Value::Time(
                xrack_runtime::Time {
                    hour: self.int_argument(hour, args)?,
                    minute: self.int_argument(minute, args)?,
                    second: self.int_argument(second, args)?,
                }
                .normalized(),
            )),
            MakeFont(fields) => {
                let values = self.arguments(fields, args)?;
                let [
                    Value::String(family),
                    Value::Length(size),
                    Value::Int(weight),
                    Value::Bool(italic),
                ] = values.as_slice()
                else {
                    return Err(evaluation("invalid font constructor arguments"));
                };
                Ok(Value::Font(xrack_runtime::Font {
                    family: family.clone(),
                    size: *size,
                    weight: *weight,
                    italic: *italic,
                }))
            }
            Hit3DArray(items) => Ok(Value::Hit3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::Hit3D(hit) => Ok(hit),
                        _ => Err(evaluation("hit list item requires hit3d")),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            PhysicsContact3DArray(items) => Ok(Value::PhysicsContact3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::PhysicsContact3D(contact) => Ok(contact),
                        _ => Err(evaluation(
                            "physics contact list item requires physicscontact3d",
                        )),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            PhysicsHit3DArray(items) => Ok(Value::PhysicsHit3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::PhysicsHit3D(contact) => Ok(contact),
                        _ => Err(evaluation("physics hit list item requires physicshit3d")),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            DateArray(items) => Ok(Value::DateModel(
                items
                    .iter()
                    .map(|item| self.date_argument(item, args))
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            IntArray(items) => Ok(Value::IntModel(
                items
                    .iter()
                    .map(|item| self.int_argument(item, args))
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            Array(items) => Ok(Value::StringModel(xrack_runtime::VecModel::from(
                self.arguments(items, args)?
                    .into_iter()
                    .map(|item| match item {
                        Value::String(text) => Ok(text),
                        _ => Err(evaluation("invalid string list item")),
                    })
                    .collect::<Result<Vec<_>>>()?,
            ))),
            Call(target, arguments, site) => self
                .call_with_operands(target, arguments, args, site)?
                .ok_or_else(|| evaluation("expression callback must return a value")),
        }
    }

    fn date_argument(&self, expression: &Expr, args: &[Value]) -> Result<xrack_runtime::Date> {
        match self.evaluate(expression, args)? {
            Value::Date(date) => Ok(date),
            _ => Err(evaluation("date argument requires a Date")),
        }
    }

    fn int_argument(&self, expression: &Expr, args: &[Value]) -> Result<i64> {
        let Value::Int(value) = self.evaluate(expression, args)? else {
            return Err(evaluation("expected integer argument"));
        };
        Ok(value)
    }

    fn mesh_loader(&self, key: &str) -> xrack_runtime::MeshLoader3D {
        self.0
            .mesh_loaders
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    fn configure_mesh_loader(&self, element: &Element) -> Result<()> {
        let source = match self.binding_value(element, "source")? {
            Some(Value::String(source)) => source,
            _ => String::new(),
        };
        let active = self.binding_value(element, "active")? != Some(Value::Bool(false));
        let revision = match self.binding_value(element, "revision")? {
            Some(Value::Int(revision)) => revision,
            _ => 0,
        };
        let automatic_lod = self.binding_value(element, "auto-lod")? == Some(Value::Bool(true));
        let lightmap_uv = self.binding_value(element, "lightmap-uv")? == Some(Value::Bool(true));
        let loader = self.mesh_loader(&element.key);
        loader.configure(
            element.media_source_file.as_deref().unwrap_or_default(),
            &source,
            active,
            revision,
            xrack_runtime::scene3d::MeshImportOptions {
                automatic_lod,
                lightmap_uv,
            },
        );
        let table = match self.binding_value(element, "instance-table")? {
            Some(Value::InstanceTable3D(table)) => table,
            _ => Default::default(),
        };
        loader.set_instance_table(table);
        Ok(())
    }

    fn prepare_scene_loaders(
        &self,
        element: &Element,
        registrations: &mut Vec<(String, xrack_runtime::SceneLoaderRegistration)>,
    ) -> Result<()> {
        if !element.has_scene_loaders {
            return Ok(());
        }
        for loader in &element.scene_loaders {
            let mut registration = xrack_runtime::SceneLoaderRegistration::default();
            if let Some(source) = loader
                .bindings
                .iter()
                .find(|binding| binding.name == "source-url")
            {
                let Value::String(source) = self.evaluate(&source.expression, &[])? else {
                    return Err(evaluation("expected Loader3D source URL"));
                };
                registration = self.external_loader(&loader.key).prepare_scene(&source);
            } else {
                let slot = self.loader_slot(&loader.key);
                for (candidate, template) in loader.children.iter().enumerate() {
                    let Some(repeat) = &template.repeat else {
                        continue;
                    };
                    let mode = self.int_argument(&repeat.model, &[])?;
                    if mode <= 0 {
                        slot.clear(candidate);
                        continue;
                    }
                    registration = slot.try_prepare_scene::<RepeatState, _>(
                        candidate,
                        mode == 2,
                        |state| state.prepare_scene_loader(self, template),
                        |state| {
                            let key = xrack_runtime::ListModel::row_key(&1i64, 0);
                            let row = state.row(self, repeat, 0, key, false)?;
                            Ok(row.and_then(|row| {
                                row.children()
                                    .get(&template.key)
                                    .map(|child| child.0.binding_lifetime.loader_mount().clone())
                            }))
                        },
                        evaluation,
                    )?;
                }
            }
            registrations.push((loader.key.clone(), registration));
        }
        for child in element
            .children
            .iter()
            .filter(|child| child.repeat.is_none() && matches!(child.visual, Visual::Builtin(_)))
        {
            self.prepare_scene_loaders(child, registrations)?;
        }
        Ok(())
    }

    fn attach_scene_loaders(
        &self,
        node: &mut Node,
        registrations: Vec<(String, xrack_runtime::SceneLoaderRegistration)>,
    ) {
        for (key, registration) in registrations {
            let owner = self.as_weak();
            let observed = self
                .definition()
                .root
                .find_key(&key)
                .is_some_and(|loader| loader.handlers.contains_key("loaded"));
            registration.attach(
                node,
                observed.then_some(move || {
                    if let Some(owner) = owner.upgrade()
                        && let Some(loader) = owner.definition().root.find_key(&key)
                    {
                        owner.capture_result(owner.handler(loader, "loaded", &[]));
                    }
                }),
            );
        }
    }

    fn append_scene_delegate_commits(&self, element: &Element, node: &mut Node) {
        for repeater in &element.scene_repeaters {
            if !xrack_syntax::builtins::SCENE_REPEATER_EVENTS
                .iter()
                .any(|event| repeater.handlers.contains_key(*event))
            {
                continue;
            }
            let Some(template) = repeater.children.first() else {
                continue;
            };
            let Visual::Instance { component, .. } = &template.visual else {
                continue;
            };
            let owner = self.as_weak();
            let key = repeater.key.clone();
            let component = component.clone();
            if let Some(commit) = self
                .repeat_state(template)
                .scene_delegate_commit(move |event| {
                    let Some(owner) = owner.upgrade() else {
                        return;
                    };
                    let Some(element) = owner.definition().root.find_key(&key) else {
                        return;
                    };
                    let name = if event.added {
                        "object-added"
                    } else {
                        "object-removed"
                    };
                    owner.capture_result(owner.handler(
                        element,
                        name,
                        &[
                            Value::Int(event.index),
                            dynamic_handle(&component, event.handle),
                        ],
                    ));
                })
            {
                node.push_scene_delegate_commit(commit);
            }
        }
        for child in element
            .children
            .iter()
            .filter(|child| child.repeat.is_none() && matches!(child.visual, Visual::Builtin(_)))
        {
            self.append_scene_delegate_commits(child, node);
        }
    }

    pub(crate) fn render_scene(&self) -> Result<Rc<Node>> {
        self.0.scene.try_get(|| {
            let root = &self.definition().root;
            for loader in &root.mesh_loaders {
                self.configure_mesh_loader(loader)?;
            }
            let mut registrations = Vec::new();
            self.prepare_scene_loaders(root, &mut registrations)?;
            let mut node = self.render_element(root)?;
            self.attach_scene_loaders(&mut node, registrations);
            self.bind_button_groups(&mut node)?;
            self.append_scene_delegate_commits(root, &mut node);
            node.set_loaded_fonts(self.0.program.fonts.clone());
            Ok(Rc::new(node))
        })
    }

    pub(crate) fn render_template(
        &self,
        template: &Element,
        columns: &xrack_runtime::TableColumnWindow,
    ) -> Result<Node> {
        if matches!(template.visual, Visual::Builtin(ItemKind::TableRow)) {
            self.0
                .table_columns
                .get_or_init(Default::default)
                .set_if_changed(columns.clone());
        }
        if template
            .repeat
            .as_ref()
            .is_some_and(|repeat| !repeat.uses_row_identity || repeat.scene_cache.is_some())
        {
            return self.render_element(template);
        }
        self.0
            .scene
            .try_get(|| self.render_element(template).map(Rc::new))
            .map(|node| node.as_ref().clone())
    }

    fn record_combo_model(&self, combo: &RecordCombo) -> Result<xrack_runtime::RecordList> {
        let Value::RecordList(model) = self.evaluate(&combo.model, &[])? else {
            return Err(evaluation("expected a record ComboBox model"));
        };
        self.program().validate_live_record_list(&model)?;
        Ok(model)
    }

    pub(crate) fn combo_items(
        &self,
        element: &Element,
        combo: &RecordCombo,
    ) -> Result<xrack_runtime::ComboItems> {
        let cache = self
            .0
            .combo_items
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone();
        cache.try_get(|| {
            let model = self.record_combo_model(combo)?.model().clone();
            let label = combo.label.clone();
            let value = combo.value.clone();
            let enabled = combo.enabled.clone();
            Ok(xrack_runtime::ComboItems::with_enabled(
                model,
                move |record| match record.field_path(&label) {
                    Some(Value::String(text)) => text.as_str(),
                    _ => "",
                },
                move |record| {
                    record
                        .field_path(&value)
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new()))
                },
                move |record| {
                    enabled
                        .as_ref()
                        .is_none_or(|path| record.field_path(path) == Some(&Value::Bool(true)))
                },
            ))
        })
    }

    fn render_combo(&self, element: &Element, combo: &RecordCombo, node: &mut Node) -> Result<()> {
        let items = self.combo_items(element, combo)?;
        if matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView) {
            items.populate_tumbler(node);
        } else {
            items.populate_scene(node);
        }
        Ok(())
    }

    fn combo_state_model(&self, element: &Element) -> Result<xrack_runtime::ComboStateModel> {
        use xrack_runtime::{ComboStateModel, VecModel};
        let model = if let Some(combo) = &element.record_combo {
            let items = self.combo_items(element, combo)?;
            if matches!(
                element.visual,
                Visual::Builtin(ItemKind::Tumbler | ItemKind::PathView)
            ) {
                ComboStateModel::Tumbler(items)
            } else {
                ComboStateModel::Records(items)
            }
        } else {
            ComboStateModel::Strings(match self.binding_value(element, "model")? {
                Some(Value::StringModel(model)) => model,
                Some(Value::StringList(items)) => VecModel::from(items),
                None => VecModel::default(),
                _ => return Err(evaluation("expected a string ComboBox model")),
            })
        };
        Ok(model)
    }

    fn read_combo_state(&self, member: &Member, fallback: &Value) -> Result<Value> {
        let (owner, element) = self.element_owner(&member.owner)?;
        let property = member.name.as_str();
        if property == "edit-text"
            && let Some(draft) = owner.control_value(element, "edit-text")?
        {
            return Ok(draft);
        }
        let stored = element.selection_property();
        if property == "current-value" && stored == "current-value" {
            return Ok(owner
                .control_value(element, stored)?
                .unwrap_or_else(|| fallback.clone()));
        }
        let model = owner.combo_state_model(element)?;
        if property == "count" {
            return Ok(Value::Int(model.count() as i64));
        }
        let selection = owner.control_value(element, stored)?;
        let index = if stored == "current-value" {
            model.selected_index(0, selection.as_ref())
        } else {
            let raw = match selection {
                Some(Value::Int(index)) => index,
                _ => 0,
            };
            model.selected_index(raw, None)
        };
        Ok(match property {
            "current-index" => Value::Int(index.map_or(-1, |index| index as i64)),
            "current-value" => index
                .and_then(|index| model.value_at(index))
                .unwrap_or_else(|| fallback.clone()),
            _ => Value::String(
                index
                    .and_then(|index| model.text_at(index))
                    .unwrap_or_default(),
            ),
        })
    }

    fn animation(&self, spec: &AnimationSpec) -> Result<Option<Animation>> {
        if let Some(enabled) = &spec.enabled
            && self.evaluate(enabled, &[])? == Value::Bool(false)
        {
            return Ok(None);
        }
        Ok(Some(spec.timing))
    }

    pub(crate) fn timer_slot(&self, key: &str) -> Result<&xrack_runtime::TimerSlot> {
        self.0
            .timers
            .get(key)
            .ok_or_else(|| evaluation(format!("unknown timer {key}")))
    }

    fn reload_root_values(&self) -> impl Iterator<Item = (&Member, &ValueType, Value)> {
        self.definition()
            .properties
            .iter()
            .filter(|(member, property)| {
                member.owner == "root" && property.public && property.writable
            })
            .filter_map(|(member, property)| {
                let binding = &self.0.values.get(member)?.value;
                let value = binding.explicit_value().or_else(|| {
                    // Model commands mutate the owned list without overriding its property.
                    // An edited literal is state. Computed lists and aliases retain their bindings.
                    let PropertySource::Initial(initial) = &property.source else {
                        return None;
                    };
                    let value = binding.cached_value()?;
                    let revision = match (initial.as_ref(), &value) {
                        (Expression::RecordArray(..), Value::RecordList(rows)) => {
                            rows.model().edit_stamp().1
                        }
                        (Expression::Array(_), Value::StringModel(rows)) => rows.edit_stamp().1,
                        (Expression::IntArray(_), Value::IntModel(rows)) => rows.edit_stamp().1,
                        (Expression::DateArray(_), Value::DateModel(rows)) => rows.edit_stamp().1,
                        (Expression::Hit3DArray(_), Value::Hit3DList(rows)) => rows.edit_stamp().1,
                        (
                            Expression::PhysicsContact3DArray(_),
                            Value::PhysicsContact3DList(rows),
                        ) => rows.edit_stamp().1,
                        (Expression::PhysicsHit3DArray(_), Value::PhysicsHit3DList(rows)) => {
                            rows.edit_stamp().1
                        }
                        _ => return None,
                    };
                    (revision != 0).then_some(value)
                })?;
                Some((member, &property.ty, value))
            })
    }

    fn restore_mesh_loaders(&self, previous: &Instance) {
        let current = previous.0.mesh_loaders.borrow();
        let restored = self
            .definition()
            .root
            .mesh_loaders
            .iter()
            .filter_map(|loader| {
                current
                    .get(&loader.key)?
                    .copy_completed()
                    .map(|slot| (loader.key.clone(), slot))
            });
        self.0.mesh_loaders.borrow_mut().extend(restored);
    }

    /// Restore the interactions of the same component in the editor preview.
    /// Properties added, removed or retyped in the editor use the new declaration.
    #[doc(hidden)]
    pub fn restore_preview_state(&self, previous: &Instance) -> Result<()> {
        if self.0.name != previous.0.name {
            return Ok(());
        }
        let properties = &self.definition().properties;
        for (member, previous_type, value) in previous.reload_root_values() {
            if let Some(property) = properties.get(member)
                && property.public
                && property.writable
                && &property.ty == previous_type
                && self
                    .program()
                    .validate_host_value(
                        &property.ty,
                        &value,
                        format_args!("property {}", member.name),
                    )
                    .is_ok()
            {
                self.write(member, value)?;
            }
        }
        self.restore_mesh_loaders(previous);
        Ok(())
    }

    pub(crate) fn reloaded_instance(&self, program: &Program) -> Result<Instance> {
        let next = program.create(&self.0.name)?;
        let purity = |instance: &Instance| {
            instance
                .definition()
                .callbacks
                .iter()
                .filter(|(member, _)| member.owner == "root")
                .map(|(_, function)| function.pure)
                .collect::<Vec<_>>()
        };
        if self.properties().ne(next.properties())
            || self.callbacks().ne(next.callbacks())
            || purity(self) != purity(&next)
        {
            return Err(Error::Invalid(format!(
                "public interface of {} changed; rebuild the application",
                self.0.name
            )));
        }
        for (member, _, value) in self.reload_root_values() {
            next.set(&member.name, value)?;
        }
        // Remember explicit starts and stops, including completion of a named
        // one-shot timer. Untouched timers use the new declaration's bindings.
        for key in self.0.timers.keys() {
            let Some(timer) = self.definition().root.find_key(key) else {
                continue;
            };
            if timer.id.is_empty() || !next.0.timers.contains_key(key) {
                continue;
            }
            let running = Member::new(key, "running");
            if let Some(value) = self
                .0
                .controls
                .get(&running)
                .and_then(Property::explicit_value)
                && let Some(slot) = next.0.controls.get(&running)
                && next
                    .definition()
                    .root
                    .find_key(key)
                    .is_some_and(|timer| !timer.links.contains_key("running"))
            {
                slot.set(value);
            }
        }
        next.restore_mesh_loaders(self);
        Ok(next)
    }

    pub(crate) fn split_state(&self, key: &str) -> Rc<xrack_runtime::SplitState> {
        self.0
            .splits
            .borrow_mut()
            .entry(key.to_owned())
            .or_default()
            .clone()
    }

    pub(crate) fn render_split_handle(
        &self,
        template: &Element,
        input: xrack_runtime::SplitHandleInput,
    ) -> Result<Node> {
        let previous = self.0.split_input.replace(Some(input));
        let result = self.render_element(template);
        self.0.split_input.set(previous);
        result
    }

    pub(crate) fn render_section_header(
        &self,
        template: &Element,
        input: xrack_runtime::ListSectionInput,
    ) -> Result<Node> {
        let previous = self.0.section_input.replace(Some(input));
        let result = self.render_element(template);
        self.0.section_input.replace(previous);
        result
    }

    pub(crate) fn stack_state(&self, element: &Element) -> Rc<xrack_runtime::StackState> {
        self.0
            .stacks
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn calendar_state(&self, element: &Element) -> Rc<calendar::State> {
        self.0
            .calendars
            .borrow_mut()
            .entry(element.key.clone())
            .or_insert_with(|| {
                Rc::new(match element.visual {
                    Visual::Builtin(ItemKind::MonthGrid) => {
                        calendar::State::Cells(Default::default())
                    }
                    Visual::Builtin(ItemKind::Tumbler | ItemKind::PathView) => {
                        calendar::State::Tumbler(Default::default())
                    }
                    _ => unreachable!("calendar control"),
                })
            })
            .clone()
    }

    pub(crate) fn picker_state(&self, element: &Element) -> Rc<picker::State> {
        self.0
            .pickers
            .borrow_mut()
            .entry(element.key.clone())
            .or_insert_with(|| Rc::new(picker::State::new(element)))
            .clone()
    }

    pub(crate) fn render_calendar_cell(
        &self,
        template: &Element,
        cell: xrack_runtime::CalendarCell,
    ) -> Result<Node> {
        let previous = self.0.calendar_input.replace(Some(cell));
        let result = self.render_element(template);
        self.0.calendar_input.set(previous);
        result
    }

    pub(crate) fn render_element(&self, element: &Element) -> Result<Node> {
        self.render_element_with_content(element, true)
    }

    fn render_element_with_content(
        &self,
        element: &Element,
        include_children: bool,
    ) -> Result<Node> {
        if include_children && let Some(cache) = &element.static_subtree {
            return cache
                .get_or_init(|| {
                    self.render_element_or_repeat(element, true)
                        .map(|mut node| {
                            node.clear_item_mounts();
                            node.into_shared()
                        })
                })
                .clone();
        }
        self.render_element_or_repeat(element, include_children)
    }

    fn render_element_or_repeat(&self, element: &Element, include_children: bool) -> Result<Node> {
        if let Some(repeat) = &element.repeat
            && !self.in_row(element)
        {
            if repeat.empty {
                return Ok(Node::hidden());
            }
            if let Some(count) = repeat.static_count {
                let mut template = self.render_element_body(element, include_children, None)?;
                template.clear_item_mounts();
                return Ok(xrack_runtime::static_repeat_scene(
                    template,
                    count,
                    repeat.positioned,
                ));
            }
            if let Some((owner, candidate)) = &repeat.loader {
                let slot = self.loader_slot(owner);
                let mode = self.int_argument(&repeat.model, &[])?;
                if mode <= 0 {
                    slot.clear(*candidate);
                    return Ok(Node::hidden());
                }
                return slot.try_render::<RepeatState, _>(
                    *candidate,
                    mode == 2,
                    |state| state.prepare_loader(self, element),
                    |state| {
                        Ok(xrack_runtime::loader_candidate_scene(state.render(
                            self,
                            element,
                            0..1,
                        )?))
                    },
                    evaluation,
                );
            }
            let children = self.repeat_state(element).render(self, element, 0..4096)?;
            return Ok(xrack_runtime::repeat_scene(children, repeat.positioned));
        }
        self.render_element_body(element, include_children, None)
    }

    fn render_element_body(
        &self,
        element: &Element,
        include_children: bool,
        deferred_selection: Option<&mut Option<i64>>,
    ) -> Result<Node> {
        let include_plan = include_children || deferred_selection.is_some();
        let is_instance = matches!(element.visual, Visual::Instance { .. });
        let picker_value = picker::property(element);
        let hidden = element.conditions.iter().try_fold(
            element.static_hidden,
            |hidden, guard| -> Result<bool> {
                Ok(hidden || self.evaluate(guard, &[])? == Value::Bool(false))
            },
        )?;
        if hidden {
            if picker_value.is_some()
                && let Some(state) = self.0.pickers.borrow().get(&element.key)
            {
                state.close();
            }
            return Ok(Node::hidden());
        }
        let mut placement_cache = None;
        let mut node = match element.visual {
            Visual::Builtin(kind) => {
                let (kind, application_window) = xrack_resources::visual::scene_element(kind);
                let mut node = Node::new(kind, None);
                node.application_window = application_window;
                node
            }
            Visual::Instance { .. } => {
                let child = &self.children()[&element.key];
                // Observe the child's scene even when its placement can be reused.
                let source = child.render_scene()?;
                if element.fixed_instance_placement
                    && include_children
                    && deferred_selection.is_none()
                    && self.0.row.is_none()
                {
                    let cache = &child.0.placed_scene;
                    if let Some(placed) = cache
                        .borrow()
                        .as_ref()
                        .filter(|placed| placed.source.as_ptr() == Rc::as_ptr(&source))
                    {
                        return Ok(placed.node.clone());
                    }
                    placement_cache = Some((cache, Rc::downgrade(&source)));
                }
                let mut node = source.as_ref().clone();
                if element
                    .repeat
                    .as_ref()
                    .is_some_and(|repeat| repeat.item == "_")
                {
                    node.set_loader_mount(child.0.binding_lifetime.loader_mount().clone());
                }
                node
            }
        };
        if !element.id.is_empty() || node.element_id().is_some() {
            node.set_owned_id((!element.id.is_empty()).then(|| element.id.clone()));
        }
        if let Some(source) = &element.action_source {
            node.set_action_source(source.clone());
        }
        if (node.kind.is_spatial() || node.kind == ItemKind::SceneView3D)
            && let Some((file, line, column)) = &element.spatial_editor_source
        {
            node.properties
                .insert("__xr-editor-file", Value::from(file.as_ref().to_owned()));
            node.properties
                .insert("__xr-editor-line", Value::Int(*line as i64));
            node.properties
                .insert("__xr-editor-column", Value::Int(*column as i64));
        }
        if self.0.row.as_ref().is_none_or(|row| row.mounted) {
            node.set_item_mount(self.0.binding_lifetime.item_mounts(), &element.key);
        }
        let selection = element
            .render_selector
            .map(|index| self.render_selection(index))
            .transpose()?;
        if let Some(deferred) = deferred_selection {
            *deferred = selection
                .as_ref()
                .and_then(|selection| selection.slot.get());
        }
        self.populate_layout_handles(element, &mut node)?;
        match element.visual {
            Visual::Builtin(ItemKind::TouchArea | ItemKind::CustomItem) => {
                node.set_pointer_handle(Some(self.pointer_handle(element)));
                if element.handlers.contains_key("hit-test") {
                    let weak = self.as_weak();
                    let key = element.key.clone();
                    node.set_pointer_hit_test(xrack_runtime::PointerHitTest::new(move |point| {
                        let Some(owner) = weak.upgrade() else {
                            return false;
                        };
                        let Some(handler) = owner
                            .definition()
                            .root
                            .find_key(&key)
                            .and_then(|element| element.handlers.get("hit-test"))
                        else {
                            return false;
                        };
                        matches!(
                            owner.execute(handler, &[Value::Point2D(point)], None),
                            Ok(Some(Value::Bool(true)))
                        )
                    }));
                }
                node.scroll_event_handler = node.kind == ItemKind::CustomItem
                    || element.handlers.contains_key("scroll-event");
                if node.kind == ItemKind::CustomItem {
                    node.key_handlers = xrack_runtime::KeyPhase::Pressed.mask()
                        | xrack_runtime::KeyPhase::Released.mask();
                    node.observe_custom_item_updates();
                }
            }
            Visual::Builtin(ItemKind::HoverHandler) => {
                node.set_hover_handle(Some(self.hover_handle(element)))
            }
            Visual::Builtin(ItemKind::SwipeGestureHandler) => {
                node.set_swipe_handle(Some(self.0.gestures.swipe(&element.key)));
            }
            Visual::Builtin(ItemKind::ScaleRotateGestureHandler) => {
                node.set_scale_rotate_handle(Some(self.0.gestures.scale_rotate(&element.key)));
            }
            _ => {}
        }
        if matches!(element.visual, Visual::Builtin(_))
            && element.handlers.contains_key("press-and-hold")
        {
            node.press_and_hold_handler = true;
        }
        if let Some(handle) = self.0.focus.get(&element.key) {
            node.set_focus_handle(handle);
        }
        if let Some(handle) = self.0.button_presses.get(&element.key) {
            node.set_button_press_handle(Some(handle.clone()));
        }
        if let Some(handle) = self.0.combo_popups.get(&element.key) {
            node.set_combo_popup_handle(Some(handle.clone()));
        }
        if let Some(handle) = self.0.range_positions.get(&element.key) {
            node.set_range_position_handle(Some(handle.clone()));
        }
        if let Some(target) = &element.initial_focus {
            node.set_initial_focus(&self.focus_handle(target)?);
        }
        if matches!(
            element.visual,
            Visual::Builtin(ItemKind::FocusScope | ItemKind::CustomItem)
        ) {
            node.key_handlers |= xrack_runtime::KeyPhase::ALL
                .iter()
                .filter(|phase| element.handlers.contains_key(phase.handler()))
                .fold(0, |mask, phase| mask | phase.mask());
        }
        if element.delegate {
            node.properties.insert("__item-delegate", Value::Bool(true));
        }
        let action_enabled = element
            .action
            .as_deref()
            .map(|action| self.present_action(action, &mut node))
            .transpose()?;
        let mut follow_authored_model = false;
        let mut canvas_commands = None;
        let mut canvas_request_commands = None;
        let mut canvas_request_sources = None;
        let mut canvas_image_requests = None;
        if let Some(literals) = &element.literal_properties {
            if node.properties.is_empty() {
                node.properties.clone_from(&literals.values);
            } else {
                node.properties.extend(
                    literals
                        .values
                        .iter()
                        .map(|(&name, value)| (name, value.clone())),
                );
            }
            for &name in &literals.paint_only {
                node.mark_paint_only(name);
            }
        }
        for binding in &element.bindings {
            if binding.prepared_literal {
                continue;
            }
            let name = binding.name;
            if xrack_syntax::builtins::item_text_submission_rule(node.kind, name)
                || element.state_bindings.contains_key(name)
                || element.control(name).is_some()
            {
                continue;
            }
            if matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView) && name == "model" {
                if let Some(items) = self.tumbler_items(element)? {
                    node.set_tumbler_items(items);
                }
                continue;
            }
            xrack_runtime::update_profile::visual_binding(&element.id, name);
            let value = self.evaluate(&binding.expression, &[])?;
            if matches!(
                name,
                "canvas-commands"
                    | "canvas-request-commands"
                    | "canvas-request-sources"
                    | "canvas-image-requests"
            ) {
                let Value::RecordList(commands) = value else {
                    return Err(evaluation("expected Canvas command model"));
                };
                match name {
                    "canvas-commands" => canvas_commands = Some(commands),
                    "canvas-request-commands" => canvas_request_commands = Some(commands),
                    "canvas-request-sources" => canvas_request_sources = Some(commands),
                    _ => canvas_image_requests = Some(commands),
                }
            } else if is_instance {
                node.set_instance_layout_property(name, scene_value(value));
            } else if node.kind == ItemKind::ComboBox && name == "model" {
                let Value::StringModel(model) = value else {
                    return Err(evaluation("expected a string ComboBox model"));
                };
                node.set_string_combo_model(model);
            } else if node.kind == ItemKind::Model3D
                && matches!(
                    name,
                    "animation-layers"
                        | "animation-node-overrides"
                        | "skin-joints"
                        | "imported-camera-overrides"
                        | "imported-light-overrides"
                )
            {
                let Value::RecordList(records) = value else {
                    return Err(evaluation("expected Model3D record list"));
                };
                let prepared = xrack_runtime::scene3d::prepare_spatial_model_list(name, &records)
                    .ok_or_else(|| evaluation("unknown Model3D record-list property"))?;
                node.properties.insert(name, prepared);
            } else if node.kind == ItemKind::Model3D && name == "random-instances" {
                let Value::Record(settings) = value else {
                    return Err(evaluation("expected Model3D random instance settings"));
                };
                let table = xrack_runtime::InstanceTable3D::from_random(
                    xrack_runtime::scene3d::SceneRandomInstances::from_record(&settings),
                );
                node.properties.insert(name, Value::InstanceTable3D(table));
            } else if node.kind == ItemKind::Model3D && name == "geometry" {
                let Value::Record(record) = value else {
                    return Err(evaluation("expected Model3D geometry record"));
                };
                let fonts = self.program().fonts.as_ref().map_or(
                    xrack_runtime::scene3d::SceneTextFonts::System,
                    xrack_runtime::scene3d::SceneTextFonts::Loaded,
                );
                let geometry = xrack_runtime::scene3d::record_scene_geometry(
                    &record,
                    &xrack_runtime::scene3d::SceneMeshInputs::default(),
                    true,
                    fonts,
                )
                .and_then(xrack_runtime::scene3d::SceneGeometryInput::into_spatial);
                node.properties
                    .insert(name, Value::SpatialGeometry(geometry));
            } else if node.kind == ItemKind::Model3D
                && matches!(name, "material" | "material-slots")
                || matches!(node.kind, ItemKind::Path3D | ItemKind::Decal3D) && name == "material"
            {
                let style = if name == "material" {
                    Value::SpatialMaterial(self.program().material_style(&value).map(Arc::new))
                } else {
                    let Value::Record(record) = value else {
                        return Err(evaluation("expected a material slots record"));
                    };
                    let assets = &self.program().scene_assets;
                    Value::SpatialMaterialSlots(
                        xrack_runtime::scene3d::SceneMaterialBinding::palette_from_record(
                            &record,
                            &|key| assets.textures.get(key).cloned(),
                            &|key| assets.material_shaders.get(key).cloned(),
                            &|key| assets.environments.get(key).cloned(),
                        )
                        .into(),
                    )
                };
                node.properties.insert(name, style);
            } else if node.kind == ItemKind::SceneView3D && name == "model" {
                let model = match value {
                    Value::RecordList(model) => {
                        follow_authored_model = true;
                        self.program().prepare_scene(&model, true)
                    }
                    Value::SceneObjects(scene) => scene,
                    _ => {
                        return Err(evaluation(
                            "expected scene object records or a prepared scene model",
                        ));
                    }
                };
                node.properties.insert(name, Value::SceneObjects(model));
            } else if node.kind == ItemKind::SceneView3D && name == "lights" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a scene light record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneLights(xrack_runtime::scene3d::record_lights(&model)),
                );
            } else if matches!(
                node.kind,
                ItemKind::SceneView3D | ItemKind::ParticleSystem3D
            ) && name == "particle-emitters"
            {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a particle emitter record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneParticleEmitters(xrack_runtime::scene3d::record_particles(
                        &model,
                        &self.program().scene_projections,
                        |key| self.program().scene_assets.meshes.get(key).cloned(),
                        |key, scale| {
                            let program = self.program();
                            program
                                .scene_projections
                                .particle_surface(key, scale, |key| {
                                    program.scene_assets.meshes.get(key).cloned()
                                })
                        },
                        |key, scale, shuffle| {
                            let program = self.program();
                            program
                                .scene_projections
                                .particle_points(key, scale, shuffle, |key| {
                                    program.scene_assets.point_clouds.get(key).cloned()
                                })
                        },
                        |key| {
                            let program = self.program();
                            program.scene_projections.particle_model(key, |key| {
                                program.scene_assets.meshes.get(key).cloned()
                            })
                        },
                    )),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "particle-instance-models" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a particle instance model record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneParticleInstanceModels(
                        self.program()
                            .scene_projections
                            .record_particle_instance_models(&model),
                    ),
                );
            } else if matches!(
                node.kind,
                ItemKind::SceneView3D | ItemKind::ParticleSystem3D
            ) && name == "particle-affectors"
            {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a particle affector record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneParticleAffectors(
                        xrack_runtime::scene3d::record_particle_affectors(
                            &model,
                            |key, scale| {
                                let program = self.program();
                                program
                                    .scene_projections
                                    .particle_surface(key, scale, |key| {
                                        program.scene_assets.meshes.get(key).cloned()
                                    })
                            },
                            |key, scale, shuffle| {
                                let program = self.program();
                                program.scene_projections.particle_points(
                                    key,
                                    scale,
                                    shuffle,
                                    |key| program.scene_assets.point_clouds.get(key).cloned(),
                                )
                            },
                        ),
                    ),
                );
            } else if node.kind == ItemKind::Path3D && name == "path-points" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a path waypoint record list"));
                };
                node.properties.insert(
                    name,
                    Value::ScenePathPoints(xrack_runtime::scene3d::ScenePathPoints::from_records(
                        &model,
                    )),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "section-planes" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a section plane record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneSectionPlanes(Arc::new(
                        xrack_runtime::scene3d::SectionPlanes::from_records(&model),
                    )),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "fog-volumes" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a fog volume record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneFogVolumes(xrack_runtime::scene3d::record_fog_volumes(&model)),
                );
            } else if name == "preload-meshes" {
                let Value::StringModel(sources) = value else {
                    return Err(evaluation("expected a mesh source list"));
                };
                let program = self.program();
                let meshes = program.scene_projections.preload_meshes(&sources, |key| {
                    program.scene_assets.meshes.get(key).cloned()
                });
                node.properties
                    .insert(name, Value::ScenePreloadMeshes(meshes));
            } else if name == "preload-textures" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a texture preload record list"));
                };
                node.properties.insert(
                    name,
                    Value::ScenePreloadTextures(
                        xrack_runtime::scene_effect::record_preload_textures(&model, &|key| {
                            self.program().scene_assets.textures.get(key).cloned()
                        }),
                    ),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "render-models" {
                let Value::Record(record) = value else {
                    return Err(evaluation("expected a viewport model selection record"));
                };
                node.properties.insert(
                    name,
                    Value::SceneRenderModels(
                        xrack_runtime::scene_effect::CaptureModels::from_view_record(&record),
                    ),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "scene-captures" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a scene capture record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneCaptures(xrack_runtime::scene_effect::record_captures(
                        &model,
                        |key| self.program().scene_assets.textures.get(key).cloned(),
                        |key| {
                            self.program()
                                .scene_assets
                                .material_shaders
                                .get(key)
                                .cloned()
                        },
                        |key| self.program().scene_assets.environments.get(key).cloned(),
                    )),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "scene-effects" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a 3D effect pass record list"));
                };
                node.properties.insert(
                    name,
                    Value::SceneEffects(xrack_runtime::scene_effect::record_passes(
                        &model,
                        |key| self.program().scene_assets.textures.get(key).cloned(),
                    )),
                );
            } else if node.kind == ItemKind::SceneView3D && name == "reflection-probes" {
                let Value::RecordList(model) = value else {
                    return Err(evaluation("expected a reflection probe record list"));
                };
                let assets = &self.program().scene_assets;
                let probes = xrack_runtime::scene3d::record_reflections(
                    &model,
                    |key| assets.environments.get(key).cloned(),
                    |key| assets.textures.get(key).cloned(),
                );
                node.properties
                    .insert(name, Value::SceneReflections(probes));
            } else if node.kind == ItemKind::SceneView3D
                && matches!(name, "environment-sky" | "skybox-sky")
            {
                let Value::Record(record) = value else {
                    return Err(evaluation("expected a sky record"));
                };
                let assets = &self.program().scene_assets;
                let sky = xrack_runtime::scene3d::prepare_sky_record(
                    record,
                    |key| assets.sky_shaders.get(key).cloned(),
                    |record| match record.field("shader-textures") {
                        Some(Value::RecordList(inputs)) => {
                            xrack_runtime::scene_effect::record_buffer_inputs(
                                inputs,
                                xrack_runtime::material_shader::MAX_TEXTURES,
                                &|key| assets.textures.get(key).cloned(),
                            )
                        }
                        _ => Vec::new(),
                    },
                );
                node.properties.insert(name, sky);
            } else if node.kind == ItemKind::SceneView3D
                && matches!(name, "environment" | "skybox-source")
            {
                let Value::String(key) = value else {
                    return Err(evaluation("expected an environment key"));
                };
                let probe = self.program().scene_assets.environments.get(&key).cloned();
                node.properties.insert(name, Value::SceneEnvironment(probe));
            } else if node.kind == ItemKind::SceneView3D && name == "skybox-texture" {
                let Value::String(key) = value else {
                    return Err(evaluation("expected a skybox texture key"));
                };
                let cube = self
                    .program()
                    .scene_assets
                    .textures
                    .get(&key)
                    .cloned()
                    .and_then(xrack_runtime::scene3d::TextureAsset3D::into_cubemap);
                node.properties.insert(name, Value::SceneCubemap(cube));
            } else {
                node.properties.insert(name, scene_value(value));
            }
            if binding.paint_only {
                node.mark_paint_only(name);
            }
            if let Some(path) = &binding.vector_path {
                node.set_loaded_vector_path(path.clone());
            }
        }
        for (&name, field) in &element.row_links {
            let value = self
                .read_row_field(field)?
                .ok_or_else(|| evaluation("row field no longer exists"))?;
            node.properties.insert(name, scene_value(value));
            if !element.delegate {
                let flag = if name == "text" {
                    "editable"
                } else {
                    "table-editor"
                };
                node.properties.insert(flag, true.into());
            }
        }
        for control in &element.controls {
            let name = control.name;
            if picker_value == Some(name) || node.properties.contains_key(name) {
                continue;
            }
            if let Some(value) = self.control_value(element, name)? {
                node.properties.insert(name, scene_value(value));
            }
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::StandardButton)) {
            node.properties
                .entry("kind")
                .or_insert(xrack_runtime::StandardButtonKind::Ok.into());
        }
        if let Some(combo) = &element.record_combo {
            self.render_combo(element, combo, &mut node)?;
        }
        if element.combo_option.is_some() {
            let renderer = self
                .0
                .combo_option_renderers
                .borrow_mut()
                .entry(element.key.clone())
                .or_insert_with(|| {
                    let owner = Rc::downgrade(&self.0);
                    let key = element.key.clone();
                    xrack_runtime::ComboOptionRenderer::new(move |input| {
                        let owner = owner.upgrade().map(Instance::from_state)?;
                        let combo = owner.definition().root.find_key(&key)?;
                        let template = combo.combo_option.as_deref()?;
                        let previous = owner.0.combo_option_input.replace(Some(input));
                        let result = owner.render_element(template);
                        owner.0.combo_option_input.replace(previous);
                        owner.capture_result(result)
                    })
                })
                .clone();
            node.set_combo_option_renderer(renderer);
        }
        for (&name, cases) in &element.state_bindings {
            let selected = self.rendered_state(cases[0].selector)?;
            let value = match node.action_state_override(name) {
                Some(value) => Some(value),
                None if self.caches_action_flag(element, name, cases) => {
                    self.cached_action_flag(element, name, cases)?
                }
                None => match cases.iter().find(|case| case.index == selected) {
                    Some(case) => Some(self.evaluate(&case.value, &[])?),
                    None => self.binding_value(element, name)?,
                },
            };
            if let Some(value) = value {
                if is_instance {
                    node.set_instance_layout_property(name, scene_value(value));
                } else {
                    node.properties.insert(name, scene_value(value));
                }
            }
        }
        for (&name, specs) in &element.state_timings {
            let case = self.rendered_state(specs[0].selector)?;
            let timing = |enter| {
                specs
                    .iter()
                    .find(|spec| spec.index == case && spec.enter == enter)
                    .map(|spec| self.animation(&spec.animation))
                    .transpose()
                    .map(Option::flatten)
            };
            node.set_state_timing(
                name,
                StateTiming {
                    case,
                    enter: timing(true)?,
                    exit: timing(false)?,
                },
            );
        }
        if is_instance {
            if let Some((cache, source)) = placement_cache {
                *cache.borrow_mut() = Some(PlacedScene {
                    source,
                    node: node.clone(),
                });
            }
            return Ok(node);
        }
        if let Some(enabled) = action_enabled {
            let enabled = enabled && node.boolean("enabled", true);
            node.properties.insert("enabled", enabled.into());
        }
        let canvas_notifications = element.handlers.contains_key("canvas-frame-result");
        let has_window_registrations = canvas_notifications
            || element.media_source_file.is_some()
            || matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage))
            || !element.sound_effects.is_empty()
            || !element.timers.is_empty()
            || !element.native_dialogs.is_empty();
        let mut registrations = xrack_runtime::WindowRegistrations::default();
        if canvas_notifications {
            let state = Rc::downgrade(&self.0);
            let key = element.key.clone();
            registrations.canvas =
                xrack_runtime::CanvasFrameRegistration::new(&node, move |result| {
                    let Some(state) = state.upgrade() else {
                        return false;
                    };
                    let owner = Instance(state, None);
                    let Some(handler) = owner
                        .definition()
                        .root
                        .find_key(&key)
                        .and_then(|element| element.handlers.get("canvas-frame-result"))
                    else {
                        return false;
                    };
                    let args = [
                        result.id.into(),
                        result.pixels.into(),
                        result.data_url.into(),
                        result.width.into(),
                        result.error.into(),
                        result.image.into(),
                    ];
                    owner.handle_result(owner.execute(handler, &args, None).map(|_| true))
                });
            if let Some(canvas) = &mut registrations.canvas
                && let Some(requests) = canvas_image_requests
            {
                for row in requests.model().snapshot() {
                    let (
                        Some(Value::Int(id)),
                        Some(Value::String(source)),
                        Some(Value::Int(width)),
                        Some(Value::Int(height)),
                    ) = (
                        row.field("id"),
                        row.field("source"),
                        row.field("width"),
                        row.field("height"),
                    )
                    else {
                        return Err(evaluation("invalid Canvas image request"));
                    };
                    canvas.add_image_request(xrack_runtime::CanvasImageRequest {
                        id: *id,
                        source: source.clone(),
                        size: [*width, *height],
                    });
                }
            }
            if xrack_runtime::CanvasFrameRegistration::needs_drawing(&node)
                && let Some(canvas) = &mut registrations.canvas
                && let Some(commands) = canvas_request_commands
            {
                canvas.set_drawing(&node, commands.model(), read_canvas_command);
            }
            if xrack_runtime::CanvasFrameRegistration::needs_drawing(&node)
                && let Some(canvas) = &mut registrations.canvas
                && let Some(sources) = canvas_request_sources
            {
                for row in sources.model().snapshot() {
                    let source = read_canvas_source(&row)
                        .ok_or_else(|| evaluation("invalid Canvas snapshot source"))?;
                    canvas.add_source(source, read_canvas_command);
                }
            }
        }
        if let Some(file) = &element.media_source_file {
            registrations.media = Some(self.media_slot(&element.key).populate(&mut node, file));
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage)) {
            let state = Rc::downgrade(&self.0);
            let key = element.key.clone();
            registrations.image_playback =
                Some(self.playback_slot(&key).populate(&mut node, move || {
                    let Some(state) = state.upgrade() else {
                        return false;
                    };
                    let owner = Instance(state, None);
                    let Some(element) = owner.definition().root.find_key(&key) else {
                        return false;
                    };
                    element.handlers.get("finished").is_some_and(|handler| {
                        !handler.body.is_empty()
                            && owner.handle_result(owner.execute(handler, &[], None).map(|_| true))
                    })
                }));
        }
        for &(name, ref spec) in &element.animations {
            if let Some(animation) = self.animation(spec)? {
                node.set_animation(name, animation);
            }
        }
        if node.expander_collapsed() {
            if has_window_registrations {
                node.set_window_registrations(registrations);
            }
            return Ok(node);
        }
        for effect in &element.sound_effects {
            let source = match self.binding_value(effect, "source")? {
                Some(Value::String(value)) => value,
                _ => String::new(),
            };
            let volume = match self.binding_value(effect, "volume")? {
                Some(Value::Float(value)) => value,
                _ => 1.0,
            };
            let muted = self.binding_value(effect, "muted")? == Some(Value::Bool(true));
            let loops = match self.binding_value(effect, "loops")? {
                Some(Value::Int(value)) => value,
                _ => 1,
            };
            let cutoff = match self.binding_value(effect, "low-pass-cutoff")? {
                Some(Value::Float(value)) => value,
                _ => 0.0,
            };
            let spatial = if self.binding_value(effect, "spatial")? == Some(Value::Bool(true)) {
                let mut settings = xrack_runtime::SoundSpatial::default();
                for (name, _) in xrack_syntax::builtins::SOUND_SPATIAL_FIELDS {
                    if let Some(value) = self.binding_value(effect, name)? {
                        settings.set_binding(name, value);
                    }
                }
                Some(settings.stereo_gains())
            } else {
                None
            };
            let file = effect.media_source_file.as_deref().unwrap_or_default();
            registrations.sound_effects.push(
                self.media_slot(&effect.key)
                    .sound_effect(file, &source, volume, muted)
                    .with_sound_loops(loops)
                    .with_sound_spatial(spatial)
                    .with_sound_low_pass(cutoff),
            );
        }
        for timer in &element.timers {
            registrations.timers.extend(self.timer_registration(timer)?);
        }
        for dialog in &element.native_dialogs {
            registrations
                .native_dialogs
                .extend(self.native_dialog_registration(dialog)?);
        }
        if has_window_registrations {
            node.set_window_registrations(registrations);
        }
        if element.is_list_view() {
            self.render_view(element, &mut node)?;
            if matches!(node.kind, ItemKind::TableView | ItemKind::StandardTableView)
                && node.boolean("drag-select", false)
                && node.boolean("multi-select", false)
            {
                for (index, kind) in xrack_syntax::builtins::TABLE_SELECTION_PARTS
                    .iter()
                    .enumerate()
                {
                    if let Some(part) = element.children.iter().find(
                        |child| matches!(child.visual, Visual::Builtin(name) if name == *kind),
                    ) {
                        node.set_table_selection_part(index, self.render_element(part)?);
                    }
                }
            }
            if include_children
                && node.list.is_some_and(|list| list.row_count == 0)
                && let Some(slot) = element.empty_state()
            {
                node.children.push(self.render_element(slot)?);
            }
            return Ok(node);
        }
        if picker_value.is_some() {
            node.properties.entry("open").or_insert(Value::Bool(false));
            self.populate_picker(element, &mut node)?;
            return Ok(node);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::TimePicker)) {
            let time = node.time("time").unwrap_or_default();
            xrack_runtime::TimePickerOptions::from_node(&node).populate(&mut node, time);
            return Ok(node);
        }
        if xrack_runtime::is_window_overlay(node.kind) {
            node.properties.entry("open").or_insert(Value::Bool(false));
            if !node.is_visible() {
                return Ok(node);
            }
        }
        if node.kind == ItemKind::TableRow {
            let columns = self
                .0
                .table_columns
                .get_or_init(Default::default)
                .get(Default::default);
            node.children = columns
                .columns(element.children.len())
                .map(|index| {
                    let cell = &element.children[index];
                    let mut rendered = self.render_element(cell)?;
                    if cell.contains_delegate && rendered.is_visible() {
                        rendered
                            .properties
                            .insert("table-delegate-cell", true.into());
                    }
                    Ok(rendered)
                })
                .collect::<Result<_>>()?;
            node.table_column_window = columns;
            return Ok(node);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::StackPage)) {
            node.properties
                .insert("__stack-route", element.id.to_string().into());
        }
        if element.stack_routes.is_some() {
            node.stack = Some(self.stack_snapshot_for(element)?);
        }
        let eligible_page = !matches!(
            node.kind,
            ItemKind::Tab | ItemKind::SwipePage | ItemKind::StackPage
        ) || node.boolean("visible", true) && node.boolean("enabled", true);
        if include_children
            && eligible_page
            && (!element.children.is_empty()
                || node.kind == ItemKind::DynamicContainer
                || node.kind == ItemKind::Loader && node.text("source-url").is_some())
        {
            node.children.clear();
            self.render_children(element, &mut node)?;
        } else if matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            node.add_range_thumbs();
        }
        if xrack_syntax::builtins::PHYSICS_TRANSITION_EVENTS
            .iter()
            .any(|event| {
                xrack_syntax::builtins::spatial_physics_event(node.kind, event)
                    && element.handlers.contains_key(*event)
            })
        {
            let events: Vec<_> = xrack_syntax::builtins::PHYSICS_TRANSITION_EVENTS
                .iter()
                .copied()
                .filter(|event| element.handlers.contains_key(*event))
                .collect();
            let owner = self.as_weak();
            let key = element.key.clone();
            use xrack_runtime::scene3d::PhysicsEventData;
            node.listen_for_physics_reports(&events, move |signal, body, data| {
                if let Some(owner) = owner.upgrade()
                    && let Some(element) = owner.definition().root.find_key(&key)
                {
                    let result = match data {
                        PhysicsEventData::BodyContacts(contacts) => owner.handler(
                            element,
                            signal,
                            &[
                                Value::Int(body),
                                Value::PhysicsContact3DList(contacts.into()),
                            ],
                        ),
                        PhysicsEventData::ShapeHit(hit) => owner.handler(
                            element,
                            signal,
                            &[
                                Value::Int(body),
                                Value::Point3D(hit.position),
                                Value::Vector3D(hit.impulse),
                                Value::Vector3D(hit.normal),
                            ],
                        ),
                        PhysicsEventData::None => {
                            owner.handler(element, signal, &[Value::Int(body)])
                        }
                    };
                    owner.capture_result(result);
                }
            });
        }
        if node.kind == ItemKind::Area2D {
            if self.definition().area_2d_targets.contains(&element.key) {
                node.observe_area_2d_occupancy();
            }
            let events: Vec<_> = xrack_syntax::builtins::AREA_2D_EVENTS
                .iter()
                .copied()
                .filter(|event| element.handlers.contains_key(*event))
                .collect();
            if !events.is_empty() {
                let owner = self.as_weak();
                let key = element.key.clone();
                node.listen_for_area_2d_events(&events, move |signal, tag, handle, fraction| {
                    if let Some(owner) = owner.upgrade()
                        && let Some(element) = owner.definition().root.find_key(&key)
                    {
                        let event = signal.name();
                        let mut args = vec![tag.to_owned().into(), Value::Int(handle)];
                        if event == "area-crossed"
                            && element
                                .handlers
                                .get(event)
                                .is_some_and(|handler| handler.parameters.len() == 3)
                        {
                            args.push(Value::Float(fraction));
                        }
                        let result = owner.handler(element, event, &args);
                        owner.capture_result(result);
                    }
                });
            }
        }
        if node.kind.is_particle_system_member() {
            let program = self.program();
            node.prepare_particle_item(
                &program.scene_projections,
                |key| program.scene_assets.meshes.get(key).cloned(),
                |key| program.scene_assets.point_clouds.get(key).cloned(),
            );
        }
        if node.kind == ItemKind::SceneView3D {
            let assets = &self.program().scene_assets;
            node.apply_scene_environment_settings(
                |key| assets.environments.get(key).cloned(),
                |key| assets.textures.get(key).cloned(),
            );
            node.prepare_spatial_view(
                follow_authored_model,
                |key| assets.meshes.get(key).cloned(),
                (
                    |key| assets.environments.get(key).cloned(),
                    |key| assets.textures.get(key).cloned(),
                ),
            );
        }
        if let Some(split) = &element.split {
            self.populate_split(element, split, &mut node)?;
        }
        if let Some(template) = &element.day_cell
            && node.is_visible()
        {
            self.populate_calendar_cells(element, template, &mut node)?;
        }
        if include_children && let Some(commands) = canvas_commands {
            xrack_runtime::append_canvas_commands(&mut node, commands.model(), read_canvas_command);
        }
        if include_plan {
            if let Some(grid) = &element.grid_plan {
                node.set_shared_grid(grid.clone());
            }
            if let Some(order) = &element.paint_plan {
                node.set_shared_paint_order(order.clone());
            }
        }
        Ok(node)
    }

    fn render_swipe_pages(&self, element: &Element, node: &mut Node) -> Result<()> {
        let mut selections = Vec::with_capacity(element.children.len());
        for page in &element.children {
            let mut selected = None;
            node.children
                .push(self.render_element_body(page, false, Some(&mut selected))?);
            selections.push(selected);
        }
        node.try_mount_swipe_pages(|index, node| {
            let page = &element.children[index];
            let _selection = page
                .render_selector
                .zip(selections[index])
                .map(|(selector, selected)| self.scoped_selection(selector, selected));
            self.render_children(page, node)
        })
    }

    fn render_children(&self, element: &Element, node: &mut Node) -> Result<()> {
        if node.kind == ItemKind::DynamicContainer {
            node.children
                .extend(self.dynamic_children(&element.key).render());
        }
        if node.kind == ItemKind::Loader
            && let Some(source) = node.text("source-url")
        {
            let child = self.external_loader(&element.key).render(source);
            node.children.push(child);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            node.add_range_thumbs();
        }
        if node.kind == ItemKind::SwipeView {
            let handle = self
                .0
                .swipe_previews
                .borrow_mut()
                .entry(element.key.clone())
                .or_default()
                .clone();
            node.enable_swipe_preview(handle);
        }
        if matches!(
            node.kind,
            ItemKind::SwipeView | ItemKind::TabWidget | ItemKind::StackLayout
        ) && let Some(page) = element.children.first()
            && let Some(repeat) = &page.repeat
        {
            let state = self.repeat_state(page);
            return node.try_append_navigation_pages_with_preview(
                || state.row_model(self, repeat),
                |model, slot| self.describe_navigation_page(page, repeat, model, slot),
                |model, active| {
                    state.render_indices(
                        self,
                        page,
                        model,
                        active.into_iter().flatten(),
                        &Default::default(),
                    )
                },
            );
        }
        if node.kind == ItemKind::SwipeView {
            return self.render_swipe_pages(element, node);
        }
        let options = matches!(node.kind, ItemKind::RadioGroup | ItemKind::TabBar);
        let radio_blocks = node.kind == ItemKind::RadioGroup
            && element.children.iter().any(|child| child.repeat.is_some());
        let active = match node.kind {
            ItemKind::StackView if node.is_visible() => node
                .stack
                .as_ref()
                .and_then(|stack| stack.current())
                .and_then(|route| {
                    element
                        .children
                        .iter()
                        .position(|page| page.id.as_ref() == route)
                }),
            ItemKind::TabWidget if node.text("current-value").is_some() => {
                self.navigation_choice(element)?
            }
            ItemKind::TabWidget => usize::try_from(node.int("current-index").unwrap_or(0)).ok(),
            _ => None,
        };
        for (index, child) in element.children.iter().enumerate() {
            if options && let Some(repeat) = child.live_option_repeat() {
                let state = self.repeat_state(child);
                node.try_append_group_options(
                    || state.row_model(self, repeat),
                    |model| {
                        state.render_indices(
                            self,
                            child,
                            model,
                            0..4096,
                            &xrack_runtime::TableColumnWindow::default(),
                        )
                    },
                )?;
                continue;
            }
            let page = matches!(node.kind, ItemKind::TabWidget | ItemKind::StackView);
            let child_node = if matches!(child.visual, Visual::Builtin(ItemKind::ComboContent))
                && xrack_runtime::combo_editable(node)
            {
                Node::hidden()
            } else {
                self.render_element_with_content(child, !page || Some(index) == active)?
            };
            if options && child.repeat.is_some() {
                node.children.extend(child_node.children.iter().cloned());
            } else {
                node.children.push(child_node);
            }
            if radio_blocks {
                node.record_radio_option_block();
            }
        }
        if node.kind == ItemKind::RadioGroup {
            let selected = xrack_runtime::group_index(node);
            for (index, child) in node.children.iter_mut().enumerate() {
                child
                    .properties
                    .insert("checked", (selected == Some(index)).into());
            }
        }
        Ok(())
    }

    fn locate<'a, 'p>(
        &self,
        program: &'a Program,
        element: &'a Element,
        scene: &Node,
        path: &'p [usize],
        mut route: TargetRoute<'_>,
    ) -> Result<Option<LocatedTarget<'a, 'p>>> {
        if let Some(repeat) = &element.repeat
            && !self.in_row(element)
        {
            let Some((&index, tail)) = path.split_first() else {
                return Ok(None);
            };
            let Some(node) = scene.child_at(index) else {
                return Ok(None);
            };
            let Some(key) = node.row_key else {
                return Ok(None);
            };
            let state = if let Some((owner, candidate)) = &repeat.loader {
                let Some(state) = self.loader_slot(owner).get::<RepeatState>(*candidate) else {
                    return Ok(None);
                };
                state
            } else {
                self.repeat_state(element)
            };
            let Some(row) = state.row(self, repeat, index, key, route.follow_row)? else {
                return Ok(None);
            };
            return row.locate(program, element, node, tail, route);
        }
        let visibility_overridden = route
            .input
            .is_some_and(InputRoute::root_visibility_overridden);
        if let Some(input) = route.input {
            let is_instance = matches!(element.visual, Visual::Instance { .. });
            let mut visible = None;
            let flag = |element, name| self.input_flag_value(element, name);
            if !input.try_available(|| -> Result<bool> {
                if path.is_empty()
                    && scene.is_item_delegate()
                    && self.row_template().is_some()
                    && input
                        .event()
                        .activates_item_delegate(element.action.is_some())
                {
                    return self.item_delegate_available(element);
                }
                if scene.input_requires_enabled(path.is_empty())
                    && flag(element, "enabled")? == Some(false)
                {
                    return Ok(false);
                }
                if !self.element_conditions_met(element)? {
                    return Ok(false);
                }
                visible = if visibility_overridden {
                    Some(true)
                } else {
                    flag(element, "visible")?
                };
                if !visible.unwrap_or(true) {
                    return Ok(false);
                }
                if is_instance {
                    // The instance and its component root share the same scene node.
                    // The root owns the control state that governs its descendants.
                    return Ok(true);
                }
                if let Some((&index, tail)) = path.split_first()
                    && (scene.kind != ItemKind::TabWidget || !tail.is_empty())
                {
                    let active = match scene.kind {
                        ItemKind::TabWidget if element.selection_property() != "current-value" => {
                            usize::try_from(self.current_index(element)?).ok()
                        }
                        ItemKind::TabWidget | ItemKind::SwipeView | ItemKind::StackLayout => {
                            self.navigation_choice(element)?
                        }
                        ItemKind::StackView => self
                            .stack_snapshot_for(element)?
                            .current()
                            .and_then(|route| scene.stack_route_index(route)),
                        _ => Some(index),
                    };
                    if active != Some(index) {
                        return Ok(false);
                    }
                }
                if scene.kind == ItemKind::Expander
                    && !path.is_empty()
                    && self.control_value(element, "expanded")? != Some(Value::Bool(true))
                {
                    return Ok(false);
                }
                scene.try_input_scope_available(
                    path.first().and_then(|&index| scene.child_at(index)),
                    || {
                        Ok(input.can_open_drawer(scene, path.is_empty())
                            || self.control_value(element, "open")? == Some(Value::Bool(true)))
                    },
                    || Ok(flag(element, "checkable")?.unwrap_or(false)),
                    || Ok(self.control_value(element, "checked")? != Some(Value::Bool(false))),
                    || {
                        Ok(match self.control_value(element, "open-side")? {
                            Some(Value::SwipeSide(side)) => side,
                            _ => xrack_runtime::SwipeSide::Closed,
                        })
                    },
                )
            })? {
                return Ok(None);
            }
            if element.table.is_some() || element.tree.is_some() {
                input.record_root_visibility_override(&self.0.binding_lifetime);
            }
            route.input =
                Some(input.with_root_visibility_override(visible.is_some() && is_instance));
        }
        let target = |remaining| LocatedTarget {
            owner: self.clone(),
            element,
            remaining,
            visibility_overridden,
        };
        if let Visual::Instance { component, .. } = &element.visual {
            #[cfg(all(feature = "live-reload", unix))]
            if route.inspect_instance && path.is_empty() {
                return Ok(Some(target(&[])));
            }
            let Some(child) = self.children().get(&element.key) else {
                return Ok(None);
            };
            if element
                .repeat
                .as_ref()
                .is_some_and(|repeat| repeat.item == "_")
                && scene.loader_mount().as_ref() != Some(child.0.binding_lifetime.loader_mount())
            {
                return Ok(None);
            }
            return child.locate(
                program,
                &program.definition(component)?.root,
                scene,
                path,
                route,
            );
        }
        let Some((&index, tail)) = path.split_first() else {
            return Ok(Some(target(&[])));
        };
        let Some(node) = scene.child_at(index) else {
            return Ok(None);
        };
        if picker::property(element).is_some()
            || matches!(element.visual, Visual::Builtin(ItemKind::TimePicker))
        {
            return Ok(Some(target(path)));
        }
        if scene.list.is_some_and(|list| list.row_count == 0) && node.kind == ItemKind::EmptyState {
            let Some(slot) = element.empty_state() else {
                return Ok(None);
            };
            if let Some(input) = route.input
                && !input
                    .try_available(|| self.view_count(&element.key, false).map(|rows| rows == 0))?
            {
                return Ok(None);
            }
            return self.locate(program, slot, node, tail, route);
        }
        if scene.list.is_some() {
            let Some((&0, tail)) = tail.split_first() else {
                return Ok(Some(target(&[])));
            };
            let (Some(template), Some((index, row_key, child))) =
                (element.view_template(), scene.list_event_row(index))
            else {
                return Ok(None);
            };
            let Some(repeat) = &template.repeat else {
                return Ok(None);
            };
            let state = self.repeat_state(template);
            let (model, source) = if route.follow_row {
                (state.row_model(self, repeat)?, Some(index))
            } else if element.tree.is_some() {
                let Some(tree) = &scene.tree else {
                    return Ok(None);
                };
                let (live, model) = self.tree_projection(element)?;
                (model, tree.event_source_index(&live, index, row_key))
            } else {
                let model = self.view_model(element)?;
                let source = xrack_runtime::TableRowPositions::event_source_index_in(
                    model.positions(),
                    scene,
                    index,
                );
                let Some(model) = model.source else {
                    return Ok(None);
                };
                (model, source)
            };
            let Some(source) = source else {
                return Ok(None);
            };
            let Some(row) = state.resolved_row(repeat, &model, source, row_key, route.follow_row)
            else {
                return Ok(None);
            };
            if child.is_item_delegate()
                && template.action.is_some()
                && route
                    .input
                    .is_some_and(|input| input.event().activates_item_delegate(true))
            {
                model.track_item(source);
            }
            return row.locate(program, template, child, tail, route);
        }
        if matches!(
            scene.kind,
            ItemKind::SwipeView | ItemKind::TabWidget | ItemKind::StackLayout
        ) && let Some(template) = element.children.first()
            && let Some(repeat) = &template.repeat
        {
            let Some(key) = node.row_key else {
                return Ok(None);
            };
            let state = self.repeat_state(template);
            let model = state.row_model(self, repeat)?;
            let Some(row) = state.resolved_row(repeat, &model, index, key, false) else {
                return Ok(None);
            };
            return row.locate(program, template, node, tail, route);
        }
        let Some(child) = index
            .checked_sub(element.synthetic_child_count())
            .and_then(|index| element.children.get(index))
        else {
            return Ok(None);
        };
        self.locate(program, child, node, tail, route)
    }

    pub(crate) fn try_target<'a>(
        &'a self,
        scene: &Node,
        path: &[usize],
    ) -> Result<Option<(Self, &'a Element)>> {
        Ok(self
            .locate(
                &self.0.program,
                &self.definition().root,
                scene,
                path,
                TargetRoute {
                    follow_row: false,
                    #[cfg(all(feature = "live-reload", unix))]
                    inspect_instance: false,
                    input: None,
                },
            )?
            .and_then(LocatedTarget::exact))
    }

    #[cfg(all(feature = "live-reload", unix))]
    pub(crate) fn inspect_target<'a>(
        &'a self,
        scene: &Node,
        path: &[usize],
    ) -> Option<(Self, &'a Element)> {
        self.locate(
            &self.0.program,
            &self.definition().root,
            scene,
            path,
            TargetRoute {
                follow_row: false,
                inspect_instance: true,
                input: None,
            },
        )
        .ok()
        .flatten()
        .and_then(LocatedTarget::exact)
    }

    pub(crate) fn input_route_target<'a, 'i>(
        &'a self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'i>,
    ) -> Result<Option<(Self, &'a Element, InputRoute<'i>)>> {
        Ok(self.locate_input(scene, path, input)?.and_then(|target| {
            let input = input.with_root_visibility_override(target.visibility_overridden);
            let (owner, element) = target.exact()?;
            Some((owner, element, input))
        }))
    }

    fn locate_input<'a, 'p>(
        &'a self,
        scene: &Node,
        path: &'p [usize],
        input: InputRoute<'_>,
    ) -> Result<Option<LocatedTarget<'a, 'p>>> {
        self.locate(
            &self.0.program,
            &self.definition().root,
            scene,
            path,
            TargetRoute {
                follow_row: input.event().follows_row(scene, path),
                #[cfg(all(feature = "live-reload", unix))]
                inspect_instance: false,
                input: Some(input),
            },
        )
    }

    fn route_typed_input(
        &self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let Some((owner, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        if !input.is_current() {
            return Ok(false);
        }
        match input.event() {
            RoutedEvent::Focus(event) => owner.focus_input(element, *event),
            RoutedEvent::Key(phase, event) => owner.handle_input_result(
                element,
                phase.handler(),
                Value::KeyEvent((*event).clone()),
            ),
            RoutedEvent::Wheel(event) => {
                let name = if matches!(
                    element.visual,
                    Visual::Builtin(ItemKind::TouchArea | ItemKind::CustomItem)
                ) {
                    "scroll-event"
                } else {
                    "wheel"
                };
                owner.handle_input_result(element, name, Value::WheelEvent(**event))
            }
            RoutedEvent::Pointer(event) => {
                owner.handler(element, "pointer-event", &[Value::PointerEvent(**event)])
            }
            RoutedEvent::Drag(event) => owner.drag_input(element, event),
            _ => Ok(false),
        }
    }

    fn handle_input_result(&self, element: &Element, event: &str, value: Value) -> Result<bool> {
        let Some(handler) = element.handlers.get(event) else {
            return Ok(false);
        };
        Ok(self.execute(handler, &[value], None)? == Some(Value::EventResult(EventResult::Accept)))
    }

    fn focus_input(&self, element: &Element, event: FocusEvent) -> Result<bool> {
        if matches!(event, FocusEvent::Lost(_)) && element.handlers.contains_key("editing-finished")
        {
            let handle = self.focus_handle(&element.key)?;
            if !handle.has_editor_changes() {
                return Ok(false);
            }
            let value = if matches!(element.visual, Visual::Builtin(ItemKind::ComboBox)) {
                if !self.visual_flag(element, "editable", false)? {
                    handle.discard_editor_changes();
                    return Ok(false);
                }
                Some(self.read_combo_state(
                    &Member::new(&element.key, "edit-text"),
                    &Value::String(String::new()),
                )?)
            } else {
                self.control_value(element, "text")?
            };
            let Some(Value::String(text)) = value else {
                return Ok(false);
            };
            if !handle.take_editor_changes(&text) {
                return Ok(false);
            }
            let acceptable = self.check_text_submission(element, &text)?;
            return self.handler(
                element,
                "editing-finished",
                &[text.into(), acceptable.into()],
            );
        }
        event.try_deliver(|handler, focused, reason| {
            let reason = Value::FocusReason(reason);
            if matches!(handler, xrack_runtime::FocusHandler::Within) {
                self.handler(element, handler.name(), &[Value::Bool(focused), reason])
            } else {
                self.handler(element, handler.name(), &[reason])
            }
        })
    }

    fn drag_input(&self, element: &Element, event: &DragEvent) -> Result<bool> {
        // A repeated template has no drag route of its own. A component
        // mounted in the row receives events through its own static paths.
        if self.row_template().is_some()
            || !matches!(element.visual, Visual::Builtin(kind) if kind == event.target_kind())
        {
            return Ok(false);
        }
        let (name, arguments) = event.notification();
        if let Some(handler) = element.handlers.get(name) {
            let args = match arguments {
                xrack_runtime::DragArguments::None => vec![],
                xrack_runtime::DragArguments::Action(action) => vec![action.into()],
                xrack_runtime::DragArguments::Data(data, action) => {
                    vec![data.to_owned().into(), action.into()]
                }
                xrack_runtime::DragArguments::Files(paths) => {
                    vec![Value::StringModel(paths.to_vec().into())]
                }
                xrack_runtime::DragArguments::Message(message) => vec![message.to_owned().into()],
                xrack_runtime::DragArguments::Position(x, y) => vec![x.into(), y.into()],
            };
            self.execute(handler, &args, None)?;
        }
        Ok(true)
    }

    pub(crate) fn handler(&self, element: &Element, event: &str, args: &[Value]) -> Result<bool> {
        if let Some(function) = element.handlers.get(event) {
            self.execute(function, args, None)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn dispatch_routed(&self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> Result<bool> {
        let RoutedEvent::Dispatch(event) = input.event() else {
            return Ok(false);
        };
        let Some((instance, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        if !input.is_current() {
            return Ok(false);
        }
        instance.dispatch_element(element, event, scene.at_path(path), Some(input))
    }

    fn dispatch_named(&self, id: &str, event: &str) -> Result<bool> {
        if let Some((key, id)) = id.split_once('/') {
            return match self.children().get(key) {
                Some(instance) => instance.dispatch_named(id, event),
                None => Ok(false),
            };
        }
        let Some(element) = self.definition().root.named_dispatch_target(id, event) else {
            return Ok(false);
        };
        if event == "clicked"
            && element.is_exclusive_push_option()
            && let Some(path) = self.group_member_path(element)
        {
            let scene = self.render_shared();
            return RoutedEvent::Dispatch(event)
                .with_input(&scene, path, |input| {
                    self.dispatch_element(element, event, scene.at_path(path), Some(input))
                })
                .unwrap_or(Ok(false));
        }
        self.dispatch_element(element, event, None, None)
    }

    pub(crate) fn item_delegate_available(&self, element: &Element) -> Result<bool> {
        let mut selection = None;
        let mut flag = |name| -> Result<bool> {
            if let Some(cases) = element.state_bindings.get(name) {
                let selector = cases[0].selector;
                let selected = match selection {
                    Some((previous, selected)) if previous == selector => selected,
                    _ => {
                        let selected = self.choose_state(selector)?;
                        selection = Some((selector, selected));
                        selected
                    }
                };
                if let Some(case) = cases.iter().find(|case| case.index == selected) {
                    return Ok(self.evaluate(&case.value, &[])? == Value::Bool(true));
                }
            }
            Ok(self.binding_value(element, name)? != Some(Value::Bool(false)))
        };
        if !flag("enabled")? {
            return Ok(false);
        }
        for condition in &element.conditions {
            if self.evaluate(condition, &[])? == Value::Bool(false) {
                return Ok(false);
            }
        }
        flag("visible")
    }

    fn dispatch_element(
        &self,
        element: &Element,
        event: &str,
        node: Option<&Node>,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        let Visual::Builtin(kind) = element.visual else {
            return Ok(false);
        };
        if event == "clicked" {
            if element.is_exclusive_push_option()
                && let (Some(node), Some(input)) = (node, input)
            {
                return self.activate_radio_option(element, node, input);
            }
            if matches!(
                kind,
                ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
            ) && let Some(action) = &element.action
            {
                return self.activate_action(element, action, input);
            }
            match kind {
                ItemKind::GroupBox => return self.toggle_group_box(element, input),
                ItemKind::Expander => return self.change_expander(element, input, None),
                _ if matches!(
                    kind,
                    ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
                ) && element.control("checked").is_some() =>
                {
                    return self.activate_checkable_button(element, input);
                }
                _ if xrack_runtime::is_toggle(kind) => {
                    if let Some(input) = input
                        && !input.try_available(|| self.check_group_member_enabled(element))?
                    {
                        return Ok(false);
                    }
                    return self.dispatch_toggle(element, node, input);
                }
                _ => {}
            }
        }
        if let Some(input) = input
            && event == "accepted"
            && matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
            && element.handlers.contains_key("editing-finished")
        {
            let Some(Value::String(text)) = self.control_value(element, "text")? else {
                return Ok(false);
            };
            if !input.try_available(|| self.check_text_submission(element, &text))? {
                return Ok(false);
            }
            let finished = self.focus_handle(&element.key)?.take_editor_changes(&text);
            let handled = self.handler(element, event, &[])?;
            if finished {
                self.handler(element, "editing-finished", &[text.into(), true.into()])?;
            }
            return Ok(handled || finished);
        }
        if xrack_runtime::supports_untyped_dispatch(kind, event) {
            if let Some(input) = input
                && event == "accepted"
                && matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
                && element.handlers.contains_key(event)
                && !input.try_available(|| self.text_acceptance(element))?
            {
                return Ok(false);
            }
            return self.handler(element, event, &[]);
        }
        Ok(false)
    }

    fn read_range_position(&self, member: &Member) -> Result<f64> {
        use xrack_runtime::{Orientation, ScrollSnapMode, SliderInterval, SliderRange};
        let (owner, element) = self.element_owner(&member.owner)?;
        let handle = &owner.0.range_positions[&element.key];
        if matches!(element.visual, Visual::Builtin(ItemKind::ProgressIndicator)) {
            let number = |name, fallback| -> Result<f64> {
                let case = if let Some(cases) = element.state_bindings.get(name) {
                    let selected = owner.rendered_state(cases[0].selector)?;
                    cases.iter().find(|case| case.index == selected)
                } else {
                    None
                };
                let value = match case {
                    Some(case) => Some(owner.evaluate(&case.value, &[])?),
                    None => owner.binding_value(element, name)?,
                };
                Ok(match value {
                    Some(Value::Float(number)) => number,
                    _ => fallback,
                })
            };
            let position = xrack_runtime::ProgressRange::new(
                number("minimum", 0.0)?,
                number("maximum", 1.0)?,
                number("progress", 0.0)?,
            )
            .position();
            return Ok(if member.name == "visual-position" {
                handle.visual_position(position, Orientation::Horizontal)
            } else {
                position
            });
        }
        let number = |property, fallback| -> Result<f64> {
            Ok(match owner.binding_value(element, property)? {
                Some(Value::Float(value)) => value,
                _ => fallback,
            })
        };
        let value = |property, fallback| -> Result<f64> {
            Ok(match owner.control_value(element, property)? {
                Some(Value::Float(value)) => value,
                _ => fallback,
            })
        };
        let interval = matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider));
        let dial = matches!(element.visual, Visual::Builtin(ItemKind::Dial));
        let min = number("minimum", 0.0)?;
        let max = number("maximum", 100.0)?;
        let live = dial || owner.binding_value(element, "live")? != Some(false.into());
        let (step, snap) = if live {
            (1.0, ScrollSnapMode::None)
        } else {
            let step = number("step", 1.0)?;
            let snap = match owner.binding_value(element, "snap-mode")? {
                Some(Value::ScrollSnapMode(mode)) => mode,
                _ => ScrollSnapMode::None,
            };
            (step, snap)
        };
        let committed = if interval { 0.0 } else { value("value", 0.0)? };
        let axis = SliderRange::new(min, max, committed, step, false, snap);
        let position = if interval {
            let interval = SliderInterval::from_range(
                axis,
                value("lower-value", min)?,
                value("upper-value", max)?,
            );
            handle.interval_position(
                interval,
                live,
                usize::from(member.name.starts_with("upper")),
            )
        } else {
            handle.slider_position(axis, live)
        };
        if member.name.contains("visual") {
            let orientation = match owner.binding_value(element, "orientation")? {
                Some(Value::Orientation(orientation)) => orientation,
                _ => Orientation::Horizontal,
            };
            Ok(handle.visual_position(position, orientation))
        } else {
            Ok(position)
        }
    }

    fn navigation_active(&self, target: &str, group: &str) -> Result<bool> {
        let (item_owner, item) = self.element_owner(target)?;
        let (owner, group) = self.element_owner(group)?;
        let index = if item.repeat.is_some() {
            item_owner
                .0
                .row
                .as_ref()
                .map(|row| row.context.index() as usize)
        } else {
            group
                .children
                .iter()
                .position(|option| option.key == item.key)
        };
        Ok(index.is_some() && owner.navigation_choice(group)? == index)
    }

    fn radio_checked(&self, target: &str, group: &str) -> Result<bool> {
        let (option_owner, option) = self.element_owner(target)?;
        let (owner, group) = self.element_owner(group)?;
        if matches!(group.visual, Visual::Builtin(ItemKind::RadioGroup)) {
            let declaration = group
                .children
                .iter()
                .position(|child| child.key == option.key);
            let row = option_owner
                .0
                .row
                .as_ref()
                .map_or(0, |row| row.context.index() as usize);
            return Ok(
                owner.radio_choice(group)? == declaration.map(|index| (index, row))
                    && declaration.is_some(),
            );
        }
        let Some(row) = &option_owner.0.row else {
            return Ok(false);
        };
        let model = owner.view_model(group)?;
        let index = usize::try_from(owner.list_selection_index(group, &model)?).ok();
        let selected = index
            .and_then(|index| model.source_index(index))
            .and_then(|index| model.source.as_deref()?.key_at(index));
        Ok(selected == Some(row.context.key()))
    }

    fn toggle_check_state(&self, element: &Element) -> Result<xrack_runtime::CheckState> {
        use xrack_runtime::CheckState;
        let property = if element.has_check_state() {
            "check-state"
        } else {
            "checked"
        };
        Ok(match self.control_value(element, property)? {
            Some(Value::CheckState(state)) => state,
            Some(Value::Bool(checked)) => checked.into(),
            _ => CheckState::Unchecked,
        })
    }

    fn dispatch_toggle(
        &self,
        element: &Element,
        node: Option<&Node>,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        use xrack_runtime::CheckState;

        if input.is_some_and(|input| !input.is_current()) {
            return Ok(false);
        }
        let check_state = element.has_check_state();
        let name = if check_state {
            "check-state"
        } else {
            "checked"
        };
        let row = node.filter(|_| element.row_links.contains_key(name));
        let state = if let Some(node) = row {
            if let Some(RoutedEvent::Control(ControlAction::SetSwitch(_))) =
                input.map(InputRoute::event)
            {
                let Some(next) = input
                    .and_then(|route| route.event().checked_after(node.boolean("checked", false)))
                else {
                    return Ok(false);
                };
                CheckState::from(next)
            } else {
                node.check_state()
                    .next(check_state && node.boolean("tristate", false))
            }
        } else {
            let current = || self.toggle_check_state(element);
            let tristate = || {
                Ok(check_state
                    && self.binding_value(element, "tristate")? == Some(Value::Bool(true)))
            };
            let Some(state) = CheckState::try_prepare_toggle(input, current, tristate)? else {
                return Ok(false);
            };
            state
        };
        let value = if check_state {
            Value::CheckState(state)
        } else {
            Value::Bool(state == CheckState::Checked)
        };
        let projected = check_state && element.bindings.iter().any(|binding| binding.name == name);
        if !projected {
            let updated = match (row, element.row_links.get(name), input) {
                (Some(node), Some(field), Some(input)) => self.prepare_row_field_write(
                    field,
                    node.properties.get(name),
                    value,
                    || Ok(true),
                    |owner, view, _, field_current, history| {
                        if let Some(tree) = view.filter(|view| view.tree.is_some()) {
                            owner.tree_projection(tree)?;
                        }
                        xrack_runtime::try_prepare_row_toggle_matching(
                            node,
                            input,
                            check_state.then_some(|| {
                                Ok(self.binding_value(element, "tristate")? == Some(true.into()))
                            }),
                            field_current,
                            history,
                        )
                    },
                )?,
                _ => self.set_control_value(element, name, value)?,
            };
            if !updated {
                return Ok(false);
            }
        }
        self.handler(element, "toggled", &[])?;
        self.handler(element, "check-state-changed", &[Value::CheckState(state)])?;
        Ok(true)
    }

    fn overlay_owner(&self, key: &str) -> Result<(Self, &Element)> {
        let element = self
            .definition()
            .root
            .find_key(key)
            .ok_or_else(|| evaluation("unknown overlay"))?;
        let member = Member::new(key, "open");
        let mut owner = self.clone();
        while !owner.0.controls.contains_key(&member) {
            owner = owner
                .row_owner()
                .ok_or_else(|| evaluation("unmounted overlay target"))?;
        }
        Ok((owner, element))
    }

    fn set_overlay(
        &self,
        key: &str,
        open: bool,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        let (owner, element) = self.overlay_owner(key)?;
        xrack_runtime::try_set_overlay_open(
            open,
            input,
            || Ok(owner.control_value(element, "open")? == Some(Value::Bool(true))),
            |open| {
                owner
                    .set_control_value(element, "open", open.into())
                    .map(|_| ())
            },
            |open| {
                owner
                    .handler(element, if open { "opened" } else { "closed" }, &[])
                    .map(|_| ())
            },
        )
    }

    fn scroll_control_read(&self, member: &Member) -> Result<Value> {
        use xrack_runtime::{Orientation, ScrollBarRange};
        if matches!(
            member.name.as_str(),
            "visual-position" | "visual-size" | "active" | "pressed" | "hovered"
        ) {
            return self.observed_scroll_metric(&member.owner, &member.name);
        }
        let element = self
            .definition()
            .root
            .find_key(&member.owner)
            .ok_or_else(|| evaluation("unknown scroll control"))?;
        let size = member.name == "size";
        if let Some(target) = &element.scroll_target {
            let handle = self.viewport(target)?;
            let axis = match self.binding_value(element, "orientation")? {
                Some(Value::Orientation(axis)) => axis,
                _ => Orientation::Vertical,
            };
            return Ok(Value::Float(if size {
                handle.scroll_size(axis)
            } else {
                handle.scroll_position(axis)
            }));
        }
        let read_size = || -> Result<f64> {
            Ok(match self.binding_value(element, "size")? {
                Some(Value::Float(size)) => size,
                _ => ScrollBarRange::DEFAULT_SIZE,
            })
        };
        let value = if size {
            ScrollBarRange::new(0.0, read_size()?, 0.0).size
        } else {
            ScrollBarRange::try_position_with(
                || {
                    Ok(match self.control_value(element, "position")? {
                        Some(Value::Float(position)) => position,
                        _ => 0.0,
                    })
                },
                read_size,
            )?
        };
        Ok(Value::Float(value))
    }

    pub(crate) fn binding_value(&self, element: &Element, name: &str) -> Result<Option<Value>> {
        element
            .bindings
            .iter()
            .find(|binding| binding.name == name)
            .map(|binding| {
                xrack_runtime::update_profile::visual_binding(&element.id, binding.name);
                self.evaluate(&binding.expression, &[])
            })
            .transpose()
    }

    pub(crate) fn control_value(&self, element: &Element, name: &str) -> Result<Option<Value>> {
        if let Some(target) = element.links.get(name) {
            return self.read(target).map(Some);
        }
        if let Some(field) = element.row_links.get(name) {
            return self.read_row_field(field);
        }
        let member = Member::new(&element.key, name);
        if let Some(input) = self.0.incoming.get(&member) {
            return input
                .get_result(|| {
                    self.binding_value(element, name)?
                        .map_or_else(|| self.default_control_value(element, name), Ok)
                })
                .map(Some);
        }
        match self.0.controls.get(&member) {
            Some(slot) => slot.try_get(|| {
                let value = self.binding_value(element, name)?;
                if value.is_some()
                    || element
                        .control(name)
                        .is_some_and(|control| control.omit_default)
                {
                    return Ok(value);
                }
                self.default_control_value(element, name).map(Some)
            }),
            None => self.binding_value(element, name),
        }
    }

    pub(crate) fn current_index(&self, element: &Element) -> Result<i64> {
        let name = "current-index";
        let value = self
            .control_value(element, name)?
            .map_or_else(|| self.default_control_value(element, name), Ok)?;
        match value {
            Value::Int(index) => Ok(index),
            _ => Err(evaluation("expected an integer current index")),
        }
    }

    pub(crate) fn default_control_value(&self, element: &Element, name: &str) -> Result<Value> {
        use xrack_resources::visual::ControlDefault;

        let control = element.control(name).ok_or_else(|| {
            evaluation(format!(
                "unsupported control storage {}.{name}",
                element.key
            ))
        })?;
        match &control.default {
            ControlDefault::Value(value) => Ok(value.clone()),
            ControlDefault::Binding(property, fallback) => Ok(self
                .binding_value(element, property)?
                .unwrap_or_else(|| fallback.clone())),
            ControlDefault::Control(property) => self
                .control_value(element, property)?
                .map_or_else(|| self.default_control_value(element, property), Ok),
        }
    }

    fn select_view_key(&self, target: &str, key: i64) -> Result<()> {
        if key < 0 {
            return Ok(());
        }
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.select_tree(view, xrack_runtime::TreeSelectionCommand::Key(key));
        }
        if view.table.is_some() {
            return owner.select_table_key(view, key);
        }
        if view
            .bindings
            .iter()
            .any(|binding| binding.name == "multi-select")
        {
            return owner
                .programmatic_list_selection(view, xrack_runtime::ListSelectionCommand::Key(key));
        }
        let model = owner.view_model(view)?;
        let index = owner.index_for_business_key(view, &model, key)?;
        if index >= 0
            && owner.control_value(view, "current-key")? != Some(Value::Int(key))
            && owner.set_control_value(view, "current-key", Value::Int(key))?
        {
            owner.handler(view, "changed", &[Value::Int(index)])?;
        }
        Ok(())
    }

    fn select_source(&self, target: &str, source: i64, column: Option<i64>) -> Result<()> {
        let Ok(source) = usize::try_from(source) else {
            return Ok(());
        };
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.select_tree(view, xrack_runtime::TreeSelectionCommand::Source(source));
        }
        if view.table.is_some() {
            return owner.select_table_source(view, source, column);
        }
        if view
            .bindings
            .iter()
            .any(|binding| binding.name == "multi-select")
        {
            return owner.programmatic_list_selection(
                view,
                xrack_runtime::ListSelectionCommand::Source(source),
            );
        }
        let model = owner.view_model(view)?;
        let Some(index) = xrack_runtime::try_prepare_source_selection(
            || Ok(model.visual_index(source)),
            || owner.list_selection_index(view, &model),
        )?
        else {
            return Ok(());
        };
        if let Some((property, value)) = owner.list_selection_value(view, &model, index)
            && owner.set_control_value(view, property, value)?
        {
            owner.handler(view, "changed", &[Value::Int(index)])?;
        }
        Ok(())
    }

    pub(crate) fn update_control(
        &self,
        element: &Element,
        node: &Node,
        name: &str,
        value: Value,
    ) -> Result<bool> {
        if let Some(field) = element.row_links.get(name) {
            return self.write_row_field(field, node.properties.get(name), value);
        }
        self.set_control_value(element, name, value)
    }

    pub(crate) fn set_control_value(
        &self,
        element: &Element,
        name: &str,
        value: Value,
    ) -> Result<bool> {
        if let Some(target) = element.links.get(name) {
            self.write(target, value)?;
            return Ok(true);
        }
        if element.read_only_bindings.contains(name) {
            return Ok(true);
        }
        let member = Member::new(&element.key, name);
        if let Some(input) = self.0.incoming.get(&member) {
            input.set_if_changed_by(Ok(model_value(value)), |left, right| {
                matches!((left, right), (Ok(left), Ok(right)) if left.same_property_value(right))
            });
            return Ok(true);
        }
        let Some(slot) = self.0.controls.get(&member) else {
            return Ok(false);
        };
        slot.set_if_changed_by(Some(value), |left, right| {
            matches!((left, right), (Some(left), Some(right)) if left.same_property_value(right))
        });
        Ok(true)
    }

    fn combo_action(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        route: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        use xrack_runtime::{ComboEditor, ComboUpdate, try_prepare_combo_input_with_live_draft};

        let property = element.selection_property();
        let input = try_prepare_combo_input_with_live_draft(
            node,
            action,
            || self.element_allows_routed_input(element, route),
            || self.table_flag(element, "editable", false),
            || self.combo_model_current(element, node),
            || {
                if !self.combo_draft_current(element, node, || Ok(true))? {
                    return Ok(false);
                }
                self.check_text_submission(element, xrack_runtime::text_input_value(node))
            },
        )?;
        if !route.is_current() {
            return Ok(false);
        }
        let Some(input) = input else {
            return Ok(false);
        };
        let can_adopt = input.accepts_unmatched_text()
            && element.handlers.contains_key("accepted")
            && (property != "current-value" || element.record_combo.is_some());
        let by_value = property == "current-value";
        let editor = match element.control("edit-text") {
            None => ComboEditor::None,
            Some(control) if control.omit_default => ComboEditor::Default,
            Some(_) => ComboEditor::Explicit,
        };
        let finish_handle = element
            .handlers
            .contains_key("editing-finished")
            .then(|| self.focus_handle(&element.key))
            .transpose()?;
        let before = if finish_handle
            .as_ref()
            .is_some_and(|handle| handle.has_editor_changes())
        {
            match self.read_combo_state(
                &Member::new(&element.key, "edit-text"),
                &Value::String(String::new()),
            )? {
                Value::String(text) => Some(text),
                _ => None,
            }
        } else {
            None
        };
        if !route.is_current() {
            return Ok(false);
        }
        let mut finished = None;
        let applied =
            input.try_apply(editor, by_value, element.record_combo.is_some(), |update| {
                match update {
                    ComboUpdate::Select(selection) => {
                        let value = if by_value {
                            selection.value.clone()
                        } else {
                            Value::Int(selection.index as i64)
                        };
                        return self.update_control(element, node, property, value);
                    }
                    ComboUpdate::ClearIndex => {
                        self.update_control(element, node, property, Value::Int(-1))?;
                    }
                    ComboUpdate::SetFreeText(text) => {
                        self.update_control(
                            element,
                            node,
                            property,
                            Value::String(text.to_owned()),
                        )?;
                    }
                    ComboUpdate::SetEditText(text) => {
                        self.update_control(
                            element,
                            node,
                            "edit-text",
                            Value::String(text.to_owned()),
                        )?;
                    }
                    ComboUpdate::ResetEditText => {
                        self.0.controls[&Member::new(&element.key, "edit-text")].reset();
                    }
                    ComboUpdate::FinishEdit { text, accepted } => {
                        if let Some((handle, before)) =
                            finish_handle.as_ref().zip(before.as_deref())
                            && handle.take_editor_changes(before)
                        {
                            finished = Some((
                                text.to_owned(),
                                accepted || self.check_text_submission(element, text)?,
                            ));
                        }
                    }
                    ComboUpdate::Selected(label) => {
                        self.handler(element, "selected", &[Value::String(label.to_owned())])?;
                    }
                    ComboUpdate::ValueSelected(value) => {
                        self.handler(element, "value-selected", std::slice::from_ref(value))?;
                    }
                    ComboUpdate::Accepted(text) => {
                        if can_adopt {
                            let selection = xrack_runtime::try_resolve_combo_after_accept(
                                text,
                                || {
                                    if !matches!(self.control_value(element, "edit-text")?, Some(Value::String(draft)) if draft == text) {
                                        return Ok(None);
                                    }
                                    self.control_value(element, property)
                                },
                                || {
                                    self.handler(element, "accepted", &[Value::String(text.to_owned())])?;
                                    Ok(())
                                },
                                || Ok(self.element_allows_routed_input(element, route)?
                                    && self.table_flag(element, "editable", false)?),
                                || self.combo_state_model(element),
                            )?;
                            if let Some(selection) = selection {
                                let value = if by_value {
                                    selection.value
                                } else {
                                    Value::Int(selection.index as i64)
                                };
                                self.update_control(element, node, property, value)?;
                            }
                        } else {
                            self.handler(element, "accepted", &[Value::String(text.to_owned())])?;
                        }
                    }
                }
                Ok(true)
            })?;
        if applied && let Some((text, acceptable)) = finished {
            self.handler(
                element,
                "editing-finished",
                &[text.into(), acceptable.into()],
            )?;
        }
        Ok(applied)
    }

    fn combo_model_current(&self, element: &Element, node: &Node) -> Result<bool> {
        use xrack_runtime::combo_model_is_current;
        if let Some(combo) = &element.record_combo {
            let model = self.record_combo_model(combo)?;
            return Ok(combo_model_is_current(node, model.model()));
        }
        match self.binding_value(element, "model")? {
            Some(Value::StringModel(model)) => Ok(combo_model_is_current(node, &model)),
            None => Ok(true),
            _ => Err(evaluation("expected a string ComboBox model")),
        }
    }

    fn combo_draft_current(
        &self,
        element: &Element,
        node: &Node,
        model_current: impl FnOnce() -> Result<bool>,
    ) -> Result<bool> {
        if element.control("edit-text").is_none() {
            return Ok(false);
        }
        let draft = match self.control_value(element, "edit-text")? {
            Some(Value::String(text)) => Some(text),
            None => None,
            _ => return Err(evaluation("expected ComboBox draft text")),
        };
        node.try_combo_draft_is_current(draft, || {
            if !model_current()? {
                return Ok(false);
            }
            let name = element.selection_property();
            Ok(self
                .control_value(element, name)?
                .is_some_and(|value| node.combo_selection_is_current(name, &value)))
        })
    }

    /// Retain errors for component methods that cannot return a Result.
    fn apply_list_selection(
        &self,
        element: &Element,
        node: &Node,
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        use xrack_runtime::{SelectionTarget, TableSelectionOptions};

        let model = OnceCell::new();
        let get_model = || -> Result<&crate::repeat::ViewModel> {
            if model.get().is_none() {
                let _ = model.set(self.view_model(element)?);
            }
            model
                .get()
                .ok_or_else(|| evaluation("list selection model is unavailable"))
        };
        let state = self.repeat_state(element);
        let Some(change) = state.list_selection.try_apply_control(
            node,
            input,
            || self.element_allows_routed_input(element, input),
            || {
                get_model()?
                    .selection_rows()
                    .ok_or_else(|| evaluation("list has no selection model"))
            },
            || {
                Ok(TableSelectionOptions {
                    target: SelectionTarget::Rows,
                    multiple: self.binding_value(element, "multi-select")?
                        == Some(Value::Bool(true)),
                    order: Default::default(),
                    drag_select: false,
                })
            },
            || self.list_selection_index(element, get_model()?),
        )?
        else {
            return Ok(false);
        };
        self.notify_list_selection(element, Some(node), get_model()?, change)
    }

    fn notify_list_selection(
        &self,
        element: &Element,
        node: Option<&Node>,
        model: &crate::repeat::ViewModel,
        change: xrack_runtime::TableSelectionChange,
    ) -> Result<bool> {
        use xrack_runtime::TableSelectionEvent;
        change.try_notify(false, |event| {
            match event {
                TableSelectionEvent::CurrentRowChanged(row) => {
                    if let Some((property, value)) =
                        self.list_selection_value(element, model, row as i64)
                    {
                        let updated = if let Some(node) = node {
                            self.update_control(element, node, property, value)?
                        } else {
                            self.set_control_value(element, property, value)?
                        };
                        if updated {
                            self.handler(element, "changed", &[Value::Int(row as i64)])?;
                        }
                    }
                }
                TableSelectionEvent::SelectionChanged(count) => {
                    self.handler(element, "selection-changed", &[Value::Int(count as i64)])?;
                }
                TableSelectionEvent::CurrentCellChanged => {}
            }
            Ok(())
        })
    }

    pub(crate) fn list_selection_info(&self, view: &Element, row: i64) -> Result<(i64, bool)> {
        let model = OnceCell::new();
        let read = || self.programmatic_list_model(view, &model);
        let state = self.repeat_state(view);
        xrack_runtime::TableSelection::try_list_info(
            Some(&state.list_selection),
            || Ok(Self::list_rows_or_empty(read()?)),
            || self.list_selection_index(view, read()?),
            || Ok(self.binding_value(view, "multi-select")? == Some(Value::Bool(true))),
            row,
        )
    }

    fn selected_view_keys(&self, target: &str) -> Result<Value> {
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.selected_tree_keys(view);
        }
        let field = view
            .row_key_field
            .clone()
            .ok_or_else(|| evaluation("missing row key field"))?;
        let state = owner.repeat_state(view);
        let read_keys =
            |rows: &xrack_runtime::TableRows<Model>, selection: &BTreeSet<_>| match rows.source() {
                Model::Records(records) => {
                    state
                        .selection_keys()
                        .keys_for_rows(records.model(), selection, move |row| {
                            crate::repeat::list_key(row, &field)
                        })
                }
                _ => Vec::new(),
            };
        let keys = if view.table.is_some() {
            let rows = owner.view_model(view)?.table_rows()?;
            let snapshot = owner.table_snapshot(view, &rows, state.table_state())?;
            read_keys(&rows, snapshot.keys())
        } else {
            let model = OnceCell::new();
            let read = || owner.programmatic_list_model(view, &model);
            xrack_runtime::TableSelection::try_list_selected_keys(
                Some(&state.list_selection),
                || Ok(Self::list_rows_or_empty(read()?)),
                || owner.list_selection_index(view, read()?),
                || owner.table_flag(view, "multi-select", false),
                read_keys,
            )?
        };
        Ok(Value::IntModel(keys.into()))
    }

    fn replace_view_selection(&self, target: &str, keys: Value) -> Result<()> {
        let keys = match keys {
            Value::IntModel(model) => model.into_snapshot(),
            Value::IntList(keys) => keys,
            _ => return Err(evaluation("selection requires a list of int keys")),
        };
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.replace_tree_selection(view, &keys);
        }
        let table = view.table.is_some();
        let field = view
            .row_key_field
            .clone()
            .ok_or_else(|| evaluation("missing row key field"))?;
        let model = OnceCell::new();
        let read = || owner.programmatic_list_model(view, &model);
        let state = owner.repeat_state(view);
        let selection = if table {
            &state.table_state().selection
        } else {
            &state.list_selection
        };
        if let Some(change) = selection.try_replace_list_keys(
            || Ok(Self::list_rows_or_empty(read()?)),
            || {
                if table {
                    owner.current_row(view)
                } else {
                    owner.list_selection_index(view, read()?)
                }
            },
            || {
                Ok(owner.table_flag(view, "multi-select", false)?
                    && (!table
                        || owner.table_selection_target(view)?
                            == xrack_runtime::SelectionTarget::Rows))
            },
            |rows| match rows.source() {
                Model::Records(records) => {
                    state
                        .selection_keys()
                        .resolve_keys(records.model(), &keys, move |row| {
                            crate::repeat::list_key(row, &field)
                        })
                }
                _ => None,
            },
        )? {
            if table {
                owner.notify_table_selection(view, state.table_state(), change, false)?;
            } else {
                owner.notify_list_selection(view, None, read()?, change)?;
            }
        }
        Ok(())
    }

    pub(crate) fn programmatic_list_selection(
        &self,
        view: &Element,
        command: xrack_runtime::ListSelectionCommand,
    ) -> Result<()> {
        let model = OnceCell::new();
        let read = || self.programmatic_list_model(view, &model);
        let state = self.repeat_state(view);
        if let Some(change) = state.list_selection.try_apply_list_command(
            command,
            || Ok(Self::list_rows_or_empty(read()?)),
            || self.list_selection_index(view, read()?),
            || Ok(self.binding_value(view, "multi-select")? == Some(Value::Bool(true))),
            |rows, key| self.business_key_source_index(view, rows.source(), key),
        )? {
            self.notify_list_selection(view, None, read()?, change)?;
        }
        Ok(())
    }

    fn programmatic_list_model<'a>(
        &self,
        view: &Element,
        model: &'a OnceCell<crate::repeat::ViewModel>,
    ) -> Result<&'a crate::repeat::ViewModel> {
        if model.get().is_none() {
            let _ = model.set(self.view_model(view)?);
        }
        model
            .get()
            .ok_or_else(|| evaluation("list selection model is unavailable"))
    }

    fn list_rows_or_empty(
        model: &crate::repeat::ViewModel,
    ) -> xrack_runtime::TableRows<crate::repeat::Model> {
        model.selection_rows().unwrap_or_else(|| {
            xrack_runtime::TableRows::from_source(Rc::new(crate::repeat::Model::Count(0)))
        })
    }

    pub(crate) fn capture_result<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.0.error.set(Some(error));
                None
            }
        }
    }

    pub(crate) fn handle_result(&self, result: Result<bool>) -> bool {
        self.capture_result(result).unwrap_or(false)
    }
}

impl Element {
    pub(crate) fn synthetic_child_count(&self) -> usize {
        if matches!(self.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            Node::RANGE_THUMBS
        } else {
            0
        }
    }

    fn named_dispatch_target(&self, id: &str, event: &str) -> Option<&Self> {
        let Visual::Builtin(kind) = self.visual else {
            return None;
        };
        if self.id.as_ref() == id
            && (!id.is_empty()
                || xrack_runtime::supports_untyped_dispatch(kind, event)
                    && self.handlers.contains_key(event))
        {
            return Some(self);
        }
        self.children
            .iter()
            .filter(|child| child.repeat.is_none())
            .find_map(|child| child.named_dispatch_target(id, event))
    }
}

impl Component for Instance {
    fn exported_scene3d(&self) -> Option<Arc<SceneModel>> {
        let member = Member::root("scene");
        if self
            .definition()
            .properties
            .get(&member)
            .is_some_and(|property| property.public && property.ty == ValueType::SceneModel3D)
        {
            return match self.capture_result(self.read(&member))? {
                Value::SceneObjects(scene) => Some(scene),
                _ => None,
            };
        }
        if matches!(
            self.definition().root.visual,
            Visual::Builtin(ItemKind::SceneView3D)
        ) {
            self.capture_result(self.try_render())?
                .export_live_spatial_scene(self.as_weak())
        } else {
            None
        }
    }

    fn set_locale_context(&self, context: xrack_runtime::LocaleContext) {
        self.0.locale.set_context(context);
    }

    fn set_system_appearance_context(&self, context: xrack_runtime::SystemAppearanceContext) {
        self.0.system_appearance.set_context(context);
    }

    fn render(&self) -> Node {
        self.render_shared().as_ref().clone()
    }

    fn render_shared(&self) -> Rc<Node> {
        self.capture_result(self.try_render())
            .unwrap_or_else(|| Rc::new(Node::hidden()))
    }

    fn scene_dirty(&self) -> bool {
        self.0.scene.is_dirty()
    }

    fn close_requested(&mut self) -> bool {
        let Some(handler) = self.definition().root.handlers.get("close-requested") else {
            return true;
        };
        let result = self
            .execute(handler, &[], None)
            .and_then(|value| match value {
                Some(Value::Bool(allow)) => Ok(allow),
                _ => Err(evaluation("close-requested must return a boolean")),
            });
        self.handle_result(result)
    }

    fn take_window_close_request(&mut self) -> bool {
        self.0.window.take_close_request()
    }

    fn take_window_commands(&mut self) -> Vec<xrack_runtime::WindowCommand> {
        self.0.window.take_commands()
    }

    fn has_window_commands(&self) -> bool {
        self.0.window.has_commands()
    }

    fn secondary_windows(&self) -> Option<Rc<[xrack_runtime::SecondaryWindowRegistration]>> {
        self.capture_result(self.secondary_window_registrations())
            .flatten()
    }

    fn publish_window_status(&self, status: xrack_runtime::WindowStatus) {
        self.0.window.publish(status);
    }

    fn publish_application_state(&mut self, state: xrack_runtime::ApplicationState, notify: bool) {
        if self.0.window.publish_application_state(state)
            && notify
            && let Some(handler) = self
                .definition()
                .root
                .handlers
                .get("application-state-changed")
        {
            self.capture_result(self.execute(handler, &[state.into()], None));
        }
    }

    fn publish_window_geometry(&self, geometry: xrack_runtime::WindowGeometry) {
        self.0.window.publish_geometry(geometry);
    }

    fn accepts_gamepad(&self) -> bool {
        self.definition()
            .root
            .handlers
            .contains_key(GAMEPAD_CHANGED)
    }

    fn gamepad_changed(&mut self, event: xrack_runtime::GamepadEvent) {
        if let Some(handler) = self.definition().root.handlers.get(GAMEPAD_CHANGED) {
            let arguments = [
                Value::Int(event.device),
                Value::Bool(event.connected),
                Value::Vector3D(event.left_stick),
                Value::Vector3D(event.right_stick),
                Value::Int(event.buttons),
                Value::Float(event.left_trigger),
                Value::Float(event.right_trigger),
            ];
            self.capture_result(self.execute(handler, &arguments, None));
        }
    }

    fn list_rows(&self, path: &[usize], range: std::ops::Range<usize>) -> Vec<Node> {
        self.render_shared().list_rows_at(path, range)
    }

    fn dispatch(&mut self, id: &str, event: &str) -> bool {
        self.handle_result(self.dispatch_named(id, event))
    }

    fn dispatch_at(&mut self, scene: &Node, path: &[usize], event: &str) -> bool {
        xrack_runtime::RoutedEvent::Dispatch(event).deliver_input(self, scene, path)
    }

    fn route_input(&mut self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> bool {
        match input.event() {
            RoutedEvent::Dispatch(_) => {
                self.handle_result(self.dispatch_routed(scene, path, input))
            }
            RoutedEvent::Edit(text) => {
                let Some(node) = scene.at_path(path) else {
                    return false;
                };
                self.handle_result((|| {
                    let Some(target) = self.locate_input(scene, path, input)? else {
                        return Ok(false);
                    };
                    if !target.remaining.is_empty() {
                        return target.owner.edit_picker_hex(
                            target.element,
                            target.remaining,
                            node,
                            text,
                            input,
                        );
                    }
                    if !target
                        .owner
                        .live_editor_allows(target.element, node, text, input)?
                    {
                        return Ok(false);
                    }
                    target
                        .owner
                        .edit_control(target.element, node, (*text).into())
                })())
            }
            RoutedEvent::Control(action) => self.route_control(scene, path, *action, input),
            RoutedEvent::Range(action) => self.route_range(scene, path, *action, input),
            RoutedEvent::CommitCell { text, .. } => {
                self.handle_result(self.route_cell_commit(scene, path, text, input))
            }
            RoutedEvent::PasteTable(paste) => {
                self.handle_result(self.route_table_paste(scene, path, *paste, input))
            }
            RoutedEvent::ReplayTable { redo } => self.handle_result((|| {
                let Some(model) = scene.table_edit_history_model(path) else {
                    return Ok(false);
                };
                let Some((owner, view, input)) = self.input_route_target(scene, path, input)?
                else {
                    return Ok(false);
                };
                owner.replay_table_from_view(view, model, *redo, input)
            })()),
            RoutedEvent::ResizeSplit(_) | RoutedEvent::ResizeSplitSizes(_) => {
                self.handle_result(self.resize_split(scene, path, input))
            }
            RoutedEvent::Focus(_)
            | RoutedEvent::Key(..)
            | RoutedEvent::Wheel(_)
            | RoutedEvent::Pointer(_)
            | RoutedEvent::Drag(_) => {
                self.handle_result(self.route_typed_input(scene, path, input))
            }
            RoutedEvent::QueryTable(_) => false,
        }
    }

    fn focus_event_at(&mut self, scene: &Node, path: &[usize], event: FocusEvent) -> bool {
        RoutedEvent::Focus(event).deliver_input(self, scene, path)
    }

    fn key_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        phase: xrack_runtime::KeyPhase,
        event: &xrack_runtime::KeyEvent,
    ) -> EventResult {
        RoutedEvent::Key(phase, event)
            .deliver_input(self, scene, path)
            .into()
    }

    fn pointer_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        event: &xrack_runtime::PointerEvent,
    ) -> bool {
        RoutedEvent::Pointer(event).deliver_input(self, scene, path)
    }

    fn drag_event_at(&mut self, scene: &Node, path: &[usize], event: &DragEvent) -> bool {
        RoutedEvent::Drag(event).deliver_input(self, scene, path)
    }

    fn wheel_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        event: &xrack_runtime::WheelEvent,
    ) -> EventResult {
        RoutedEvent::Wheel(event)
            .deliver_input(self, scene, path)
            .into()
    }

    fn resize_split_at(&mut self, scene: &Node, path: &[usize], weights: &[(usize, f32)]) -> bool {
        xrack_runtime::RoutedEvent::ResizeSplit(weights).deliver_input(self, scene, path)
    }

    fn resize_split_sizes_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        sizes: &[(usize, f32)],
    ) -> bool {
        xrack_runtime::RoutedEvent::ResizeSplitSizes(sizes).deliver_input(self, scene, path)
    }

    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        xrack_runtime::RoutedEvent::Control(action).deliver_input(self, scene, path)
    }

    fn adjust_range_at(&mut self, scene: &Node, path: &[usize], action: RangeAction) -> bool {
        xrack_runtime::RoutedEvent::Range(action).deliver_input(self, scene, path)
    }

    fn copy_table_at(&self, scene: &Node, path: &[usize], columns: &[usize]) -> Option<String> {
        xrack_runtime::TableQuery::Copy(columns)
            .run(self, scene, path)?
            .text()
    }

    fn route_table_query(
        &self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'_>,
    ) -> Option<xrack_runtime::TableQueryResult> {
        use xrack_runtime::{RoutedEvent, TableQuery, TableQueryResult};
        let RoutedEvent::QueryTable(query) = *input.event() else {
            return None;
        };
        let node = scene.at_path(path)?;
        let (owner, element, input) = self
            .capture_result(self.input_route_target(scene, path, input))
            .flatten()?;
        element.table.as_ref()?;
        match query {
            TableQuery::Copy(columns) => self
                .capture_result(owner.copy_table(element, node, columns, input))
                .flatten()
                .map(TableQueryResult::Text),
            TableQuery::NextEdit(navigation) => self
                .capture_result(owner.table_edit_target(element, node, navigation, input))
                .flatten()
                .map(TableQueryResult::Position),
        }
    }

    fn prepare_table_paste(
        &self,
        scene: &Node,
        path: &[usize],
        row: usize,
        columns: Vec<usize>,
    ) -> Option<xrack_runtime::TablePaste> {
        xrack_runtime::prepare_table_paste(self, || self.as_weak(), scene, path, row, columns)
    }

    fn table_paste_stamp(&self, scene: &Node, path: &[usize]) -> Option<(u64, u64)> {
        self.capture_result(self.capture_table_paste_stamp(scene, path))
            .flatten()
    }

    fn replay_table_paste_at(&self, scene: &Node, path: &[usize], redo: bool) -> bool {
        xrack_runtime::RoutedEvent::ReplayTable { redo }.deliver_input(
            &mut self.clone(),
            scene,
            path,
        )
    }

    fn next_table_edit_cell(
        &self,
        scene: &Node,
        path: &[usize],
        origin: xrack_runtime::TableEditPosition,
        columns: &[usize],
        backward: bool,
    ) -> Option<xrack_runtime::TableEditPosition> {
        xrack_runtime::TableQuery::NextEdit(xrack_runtime::TableEditNavigation {
            origin,
            columns,
            backward,
        })
        .run(self, scene, path)?
        .position()
    }

    fn commit_table_cell(
        &mut self,
        scene: &Node,
        path: &[usize],
        original: &str,
        text: String,
    ) -> bool {
        xrack_runtime::RoutedEvent::CommitCell {
            original,
            text: &text,
        }
        .deliver_input(self, scene, path)
    }

    fn edit_at(&mut self, scene: &Node, path: &[usize], text: String) -> bool {
        xrack_runtime::RoutedEvent::Edit(&text).deliver_input(self, scene, path)
    }
}

impl Instance {
    fn route_cell_commit(
        &self,
        scene: &Node,
        path: &[usize],
        text: &str,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let Some(node) = scene.at_path(path) else {
            return Ok(false);
        };
        if let [table_path @ .., slot, 0, column] = path
            && let Some(table) = scene.at_path(table_path)
            && table.boolean("__standard-table", false)
        {
            let Some((owner, view, input)) = self.input_route_target(scene, table_path, input)?
            else {
                return Ok(false);
            };
            return owner.commit_projected_cell(view, table, *slot, *column, input);
        }
        let Some((owner, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        let Some(field) = element.row_links.get("text") else {
            return Ok(false);
        };
        owner.prepare_row_field_write(
            field,
            node.properties.get("text"),
            Value::String(text.into()),
            || {
                input.try_available(|| {
                    Ok(!owner.visual_flag(element, "read-only", false)?
                        && owner.visual_flag(element, "editable", true)?)
                })
            },
            |_, _, _, _, history| input.try_prepare(|| Ok(true), || history().map(Some)),
        )
    }

    fn route_range(
        &self,
        scene: &Node,
        path: &[usize],
        action: RangeAction,
        input: InputRoute<'_>,
    ) -> bool {
        let Some(node) = scene.range_target(path) else {
            return false;
        };
        self.handle_result((|| {
            if node.kind == ItemKind::RangeSlider {
                let Some((&handle, parent)) = path.split_last() else {
                    return Ok(false);
                };
                let Some(target) = self.locate_input(scene, parent, input)? else {
                    return Ok(false);
                };
                let input = input.with_root_visibility_override(target.visibility_overridden);
                let Some((instance, element)) = target.exact() else {
                    return Ok(false);
                };
                return instance.interval_action(element, node, handle, action, input);
            }
            let Some(target) = self.locate_input(scene, path, input)? else {
                return Ok(false);
            };
            let LocatedTarget {
                owner: instance,
                element,
                remaining,
                visibility_overridden,
            } = target;
            let input = input.with_root_visibility_override(visibility_overridden);
            if !remaining.is_empty() {
                return instance.picker_child_input(
                    element,
                    remaining,
                    node,
                    picker::Input::Range(action, input),
                );
            }
            match node.kind {
                ItemKind::Slider | ItemKind::Dial => {
                    instance.range_action(element, node, action, input)
                }
                ItemKind::ScrollBar
                    if node.scroll_target().is_none() && node.boolean("interactive", true) =>
                {
                    instance.scroll_bar_action(element, node, action, input)
                }
                _ => Ok(false),
            }
        })())
    }

    fn route_control(
        &self,
        scene: &Node,
        path: &[usize],
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> bool {
        let Some(node) = scene.at_path(path) else {
            return false;
        };
        let Some(target) = self
            .capture_result(self.locate_input(scene, path, input))
            .flatten()
        else {
            return false;
        };
        let LocatedTarget {
            owner: instance,
            element,
            remaining,
            visibility_overridden,
        } = target;
        let input = input.with_root_visibility_override(visibility_overridden);
        if !input.is_current() {
            return false;
        }
        if !remaining.is_empty() {
            return self.handle_result(instance.picker_child_input(
                element,
                remaining,
                node,
                picker::Input::Control(action, input),
            ));
        }
        if picker::property(element).is_some() {
            return self.handle_result(instance.picker_control(element, node, action, input));
        }
        if let ControlAction::Calendar(action) = action
            && xrack_runtime::is_calendar_control(node.kind)
        {
            return self.handle_result(instance.calendar_action(element, node, action, input));
        }
        if element.tree.is_some() {
            return self.handle_result(instance.tree_control(element, node, input));
        }
        if element.table.is_some() {
            return self.handle_result(instance.table_control(element, node, action, input));
        }
        if let Some(command) = &element.action {
            let expected = match node.kind {
                ItemKind::MenuItem => ControlAction::ActivateMenuItem,
                ItemKind::Shortcut => ControlAction::ActivateShortcut,
                _ => ControlAction::ActivateAction,
            };
            return action == expected
                && self.handle_result(instance.activate_action(element, command, Some(input)));
        }
        self.handle_result(match action {
            ControlAction::ValidateTextSubmission
                if matches!(
                    node.kind,
                    ItemKind::TextInput
                        | ItemKind::LineEdit
                        | ItemKind::TextEdit
                        | ItemKind::TextArea
                ) =>
            {
                input.try_available(|| {
                    let Some(Value::String(text)) = instance.control_value(element, "text")? else {
                        return Ok(false);
                    };
                    instance.check_text_submission(element, &text)
                })
            }
            ControlAction::StackBack { revision }
                if node.kind == ItemKind::StackView
                    && node
                        .stack
                        .as_ref()
                        .is_some_and(|stack| stack.revision() == revision) =>
            {
                instance.navigate_stack_view(
                    element,
                    Some(revision),
                    xrack_runtime::StackNavigation::Pop,
                    Some(input),
                )
            }
            ControlAction::SwipeDelegate(side) if node.kind == ItemKind::SwipeDelegate => (|| {
                if !xrack_runtime::try_prepare_swipe_side(
                    node,
                    side,
                    input,
                    || {
                        Ok(match instance.control_value(element, "open-side")? {
                            Some(Value::SwipeSide(side)) => side,
                            _ => xrack_runtime::SwipeSide::Closed,
                        })
                    },
                    |kind| {
                        let Some(panel) = element.children.iter().find(
                            |child| matches!(child.visual, Visual::Builtin(name) if name == kind),
                        ) else {
                            return Ok(false);
                        };
                        Ok(instance.input_flag_value(panel, "visible")?.unwrap_or(true))
                    },
                )? {
                    return Ok(false);
                }
                let next = Value::SwipeSide(side);
                if !instance.update_control(element, node, "open-side", next.clone())? {
                    return Ok(false);
                }
                instance.handler(element, "changed", &[next])?;
                Ok(true)
            })(
            ),
            ControlAction::FullSwipe { side, from } if node.kind == ItemKind::SwipeDelegate => {
                (|| {
                    if node.swipe_side() != from || !node.allows_full_swipe(side) {
                        return Ok(false);
                    }
                    let Some((kind, property)) = side.panel().zip(side.full_swipe_property())
                    else {
                        return Ok(false);
                    };
                    let available = input.try_available(|| {
                        let Some(panel) = element.children.iter().find(
                            |child| matches!(child.visual, Visual::Builtin(name) if name == kind),
                        ) else {
                            return Ok(false);
                        };
                        let current = instance
                            .control_value(element, "open-side")?
                            .unwrap_or(Value::SwipeSide(xrack_runtime::SwipeSide::Closed));
                        Ok(current == Value::SwipeSide(from)
                            && instance
                                .input_flag_value(element, property)?
                                .unwrap_or(false)
                            && instance.input_flag_value(panel, "visible")?.unwrap_or(true)
                            && instance.input_flag_value(panel, "enabled")?.unwrap_or(true))
                    })?;
                    if available {
                        instance.handler(element, "full-swiped", &[Value::SwipeSide(side)])?;
                    }
                    Ok(available)
                })()
            }
            ControlAction::CloseTab(request)
                if matches!(node.kind, ItemKind::TabBar | ItemKind::TabWidget) =>
            {
                instance.close_tab(element, node, request, input)
            }
            ControlAction::MoveTab(movement)
                if matches!(node.kind, ItemKind::TabBar | ItemKind::TabWidget) =>
            {
                instance.move_tab(element, node, movement, input)
            }
            ControlAction::ActivateRadioOption
                if node.kind == ItemKind::RadioButton
                    || xrack_runtime::is_exclusive_push_option(node) =>
            {
                instance.activate_radio_option(element, node, input)
            }
            ControlAction::Select(index)
                if matches!(
                    node.kind,
                    ItemKind::RadioGroup
                        | ItemKind::TabWidget
                        | ItemKind::TabBar
                        | ItemKind::SwipeView
                ) =>
            {
                instance.select_group(element, node, index, input)
            }
            ControlAction::Select(index) if node.kind == ItemKind::PageIndicator => {
                instance.select_page_indicator(element, index, input)
            }
            ControlAction::ActivateMenuItem if node.kind == ItemKind::MenuItem => {
                instance.activate_menu_item(element, input)
            }
            ControlAction::Dialog(_) | ControlAction::DialogCommand(_)
                if node.kind == ItemKind::Dialog =>
            {
                instance.dialog_action(element, action, input)
            }
            ControlAction::ActivateShortcut | ControlAction::AmbiguousShortcut
                if node.kind == ItemKind::Shortcut =>
            {
                let event = if action == ControlAction::ActivateShortcut {
                    "activated"
                } else {
                    "activated-ambiguously"
                };
                instance.handler(element, event, &[]).map(|_| true)
            }
            ControlAction::Select(_) | ControlAction::TableSelection(_)
                if matches!(
                    node.kind,
                    ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView
                ) && (node.table_selection.is_some()
                    || matches!(action, ControlAction::TableSelection(_))) =>
            {
                instance.apply_list_selection(element, node, input)
            }
            ControlAction::Select(index) if element.is_list_view() => (|| {
                let model = std::cell::OnceCell::new();
                let get_model = || -> Result<&crate::repeat::ViewModel> {
                    if model.get().is_none() {
                        let _ = model.set(instance.view_model(element)?);
                    }
                    model
                        .get()
                        .ok_or_else(|| evaluation("list selection model is unavailable"))
                };
                let selected = xrack_runtime::try_prepare_index_selection(
                    index,
                    || instance.element_allows_routed_input(element, input),
                    |_| {
                        Ok(xrack_runtime::ListMetrics::has_row_in_model(
                            node,
                            index,
                            get_model()?.stamp(),
                        ))
                    },
                    || instance.list_selection_index(element, get_model()?),
                )?;
                let Some(index) = selected else {
                    return Ok(false);
                };
                let Some((property, value)) =
                    instance.list_selection_value(element, get_model()?, index)
                else {
                    return Ok(false);
                };
                if !input.is_current()
                    || !instance.update_control(element, node, property, value)?
                {
                    return Ok(false);
                }
                instance.handler(element, "changed", &[Value::Int(index)])?;
                Ok(true)
            })(),
            ControlAction::Select(_) | ControlAction::AcceptComboText
                if node.kind == ItemKind::ComboBox =>
            {
                instance.combo_action(element, node, action, input)
            }
            ControlAction::Expander(expanded) if node.kind == ItemKind::Expander => {
                instance.change_expander(element, Some(input), Some(expanded))
            }
            ControlAction::SetSwitch(_) if node.kind == ItemKind::Switch => {
                instance.dispatch_element(element, "clicked", Some(node), Some(input))
            }
            ControlAction::DelayButton(checked) if node.kind == ItemKind::DelayButton => (|| {
                let applicable = xrack_runtime::try_delay_button_transition_is_current(
                    node,
                    checked,
                    || instance.element_allows_routed_input(element, input),
                    || {
                        Ok(match instance.binding_value(element, "delay")? {
                            Some(Value::Int(delay)) => Some(delay),
                            _ => None,
                        })
                    },
                    || Ok(instance.control_value(element, "checked")? == Some(Value::Bool(true))),
                )?;
                if !input.is_current()
                    || !applicable
                    || !instance.update_control(element, node, "checked", checked.into())?
                {
                    return Ok(false);
                }
                if checked {
                    instance.handler(element, "activated", &[])?;
                }
                Ok(true)
            })(
            ),
            ControlAction::Popup(open) | ControlAction::Drawer(open)
                if matches!(
                    (node.kind, action),
                    (ItemKind::PopupWindow, ControlAction::Popup(_))
                        | (ItemKind::Drawer, ControlAction::Drawer(_))
                ) =>
            {
                instance.set_overlay(&element.key, open, Some(input))
            }
            ControlAction::SubmitSearch | ControlAction::Select(_) | ControlAction::ClearSearch
                if node.kind == ItemKind::SearchField =>
            {
                instance.search_control(element, node, action, input)
            }
            ControlAction::PickTumbler { .. }
                if matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView) =>
            {
                instance.tumbler_action(element, node, action, input)
            }
            ControlAction::Spin(action) if xrack_runtime::is_spin_box(node.kind) => {
                instance.spin_action(element, node, action, input)
            }
            ControlAction::ActivateTextLink(index)
                if node.kind == ItemKind::StyledText
                    && element.handlers.contains_key("link-activated") =>
            {
                (|| {
                    let target = node.try_prepare_text_link(index, input, || {
                        if let Some(cases) = element.state_bindings.get("text")
                            && let Some(Value::StyledText(text)) =
                                instance.input_state_value(cases)?
                        {
                            return Ok(text);
                        }
                        Ok(match instance.binding_value(element, "text")? {
                            Some(Value::StyledText(text)) => text,
                            _ => xrack_runtime::StyledText::default(),
                        })
                    })?;
                    let Some(target) = target else {
                        return Ok(false);
                    };
                    instance.handler(element, "link-activated", &[target.to_owned().into()])
                })()
            }
            _ => Ok(false),
        })
    }

    fn editor_input_type(&self, element: &Element) -> Result<xrack_runtime::InputType> {
        Ok(match self.binding_value(element, "input-type")? {
            Some(Value::InputType(mode)) => mode,
            _ => xrack_runtime::InputType::Text,
        })
    }

    fn editor_decimal_separator(&self, element: &Element) -> Result<char> {
        Ok(match self.binding_value(element, "decimal-separator")? {
            Some(Value::String(separator)) if separator == "," => ',',
            _ => '.',
        })
    }

    fn editor_maximum_length(&self, element: &Element) -> Result<Option<i64>> {
        Ok(match self.binding_value(element, "maximum-length")? {
            Some(Value::Int(limit)) => Some(limit),
            _ => None,
        })
    }

    fn text_acceptance(&self, element: &Element) -> Result<bool> {
        let Some(text) = self.text_validation_draft(element)? else {
            return Ok(false);
        };
        self.check_text_submission(element, &text)
    }

    fn text_validation_draft(&self, element: &Element) -> Result<Option<String>> {
        let value = if matches!(element.visual, Visual::Builtin(ItemKind::ComboBox)) {
            if !self.visual_flag(element, "editable", false)? {
                return Ok(None);
            }
            Some(self.read_combo_state(
                &Member::new(&element.key, "edit-text"),
                &Value::String(String::new()),
            )?)
        } else {
            self.control_value(element, "text")?
        };
        Ok(Some(match value {
            Some(Value::String(text)) => text,
            _ => String::new(),
        }))
    }

    fn editor_minimum_length(&self, element: &Element) -> Result<i64> {
        Ok(match self.binding_value(element, "minimum-length")? {
            Some(Value::Int(limit)) => limit,
            _ => 0,
        })
    }

    fn editor_numeric_limits(
        &self,
        element: &Element,
        mode: xrack_runtime::InputType,
    ) -> Result<xrack_runtime::NumericTextLimits> {
        let bound = |name| -> Result<Option<f64>> {
            Ok(match self.binding_value(element, name)? {
                Some(Value::Float(value)) => Some(value),
                _ => None,
            })
        };
        Ok(xrack_runtime::NumericTextLimits {
            minimum: bound("minimum-value")?,
            maximum: bound("maximum-value")?,
            decimals: if mode == xrack_runtime::InputType::Decimal {
                match self.binding_value(element, "decimals")? {
                    Some(Value::Int(limit)) => Some(limit),
                    _ => None,
                }
            } else {
                None
            },
        })
    }

    fn check_text_validity(
        &self,
        element: &Element,
        text: &str,
    ) -> Result<xrack_runtime::InputValidity> {
        xrack_runtime::try_text_input_validity(
            text,
            self.editor_input_type(element)?,
            || self.editor_decimal_separator(element),
            || self.editor_maximum_length(element),
            || self.editor_minimum_length(element),
            |mode| self.editor_numeric_limits(element, mode),
            || self.editor_format(element, "input-mask"),
            || self.editor_format(element, "input-pattern"),
            || self.visual_flag(element, "submit-when", true),
        )
    }

    fn check_text_submission(&self, element: &Element, text: &str) -> Result<bool> {
        xrack_runtime::try_text_submission_with_mask(
            text,
            self.editor_input_type(element)?,
            || self.editor_decimal_separator(element),
            || self.editor_maximum_length(element),
            || self.editor_minimum_length(element),
            |mode| self.editor_numeric_limits(element, mode),
            || self.editor_format(element, "input-mask"),
            || {
                Ok(xrack_runtime::input_pattern_accepts(
                    &self.editor_format(element, "input-pattern")?,
                    text,
                ) && self.visual_flag(element, "submit-when", true)?)
            },
        )
    }

    fn editor_format(&self, element: &Element, name: &str) -> Result<String> {
        Ok(match self.binding_value(element, name)? {
            Some(Value::String(value)) => value,
            _ => String::new(),
        })
    }

    fn live_editor_allows(
        &self,
        element: &Element,
        node: &Node,
        text: &str,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if node.kind == ItemKind::ComboBox {
            return node.try_prepare_combo_edit(
                input,
                || self.visual_flag(element, "editable", false),
                || {
                    if !self.combo_draft_current(element, node, || {
                        self.combo_model_current(element, node)
                    })? || self.editor_format(element, "input-mask")?
                        != node.text("input-mask").unwrap_or_default()
                        || self.editor_format(element, "input-pattern")?
                            != node.text("input-pattern").unwrap_or_default()
                    {
                        return Ok(false);
                    }
                    node.try_allows_text_edit_with(
                        text,
                        self.editor_input_type(element)?,
                        || self.editor_decimal_separator(element),
                        || self.editor_maximum_length(element),
                    )
                },
            );
        }
        if !xrack_runtime::is_text_input(node.kind) {
            return Ok(false);
        }
        node.try_prepare_text_edit(
            input,
            || Ok(!self.visual_flag(element, "read-only", false)?),
            || match self.control_value(element, "text")? {
                Some(Value::String(text)) => Ok(text),
                _ => Err(evaluation("expected text editor value")),
            },
            || {
                if self.editor_format(element, "input-mask")?
                    != node.text("input-mask").unwrap_or_default()
                    || self.editor_format(element, "input-pattern")?
                        != node.text("input-pattern").unwrap_or_default()
                {
                    return Ok(false);
                }
                let mode = if matches!(node.kind, ItemKind::TextInput | ItemKind::LineEdit) {
                    self.editor_input_type(element)?
                } else {
                    xrack_runtime::InputType::Text
                };
                node.try_allows_text_edit_with(
                    text,
                    mode,
                    || self.editor_decimal_separator(element),
                    || self.editor_maximum_length(element),
                )
            },
        )
    }

    fn search_control(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        route: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        let input = xrack_runtime::SearchInput::try_from_control(
            node,
            action,
            || self.element_allows_routed_input(element, route),
            || Ok(!self.table_flag(element, "read-only", false)?),
            || match self.control_value(element, "text")? {
                Some(Value::String(text)) => Ok(text),
                None => Ok(String::new()),
                _ => Err(evaluation("expected search text")),
            },
            || match self.binding_value(element, "suggestions-for")? {
                Some(Value::String(query)) => Ok(Some(query)),
                None => Ok(None),
                _ => Err(evaluation("expected a search suggestion query")),
            },
            |index| match self.binding_value(element, "suggestions")? {
                Some(Value::StringModel(model)) => Ok(model.row(index)),
                Some(Value::StringList(items)) => Ok(items.get(index).cloned()),
                None => Ok(None),
                _ => Err(evaluation("expected a search suggestion list")),
            },
        )?;
        if !route.is_current() {
            return Ok(false);
        }
        match input {
            Some(input) => self.apply_search_input(element, node, input),
            None => Ok(false),
        }
    }

    fn apply_search_input(
        &self,
        element: &Element,
        node: &Node,
        input: xrack_runtime::SearchInput,
    ) -> Result<bool> {
        use xrack_runtime::SearchUpdate;

        input.try_apply(
            || self.table_flag(element, "live", false),
            |update| {
                let (event, text) = match update {
                    SearchUpdate::SetText(text) => {
                        return self.update_control(
                            element,
                            node,
                            "text",
                            Value::String(text.into()),
                        );
                    }
                    SearchUpdate::Edited(text) => ("edited", text),
                    SearchUpdate::Accepted(text) => ("accepted", text),
                    SearchUpdate::Selected(text) => ("selected", text),
                    SearchUpdate::Triggered(text) => ("search-triggered", text),
                };
                self.handler(element, event, &[Value::String(text.into())])?;
                Ok(true)
            },
        )
    }

    fn edit_control(&self, element: &Element, node: &Node, text: String) -> Result<bool> {
        if node.kind == ItemKind::SearchField {
            return self.apply_search_input(element, node, xrack_runtime::SearchInput::Edit(text));
        }
        let value = Value::String(text);
        let combo = node.kind == ItemKind::ComboBox;
        let name = if combo { "edit-text" } else { "text" };
        if !self.update_control(element, node, name, value.clone())? {
            return Ok(false);
        }
        if element.handlers.contains_key("editing-finished")
            && let Value::String(text) = &value
        {
            self.focus_handle(&element.key)?
                .record_editor_edit(xrack_runtime::text_input_value(node), text);
        }
        let typed = combo || xrack_runtime::is_multiline_text_input(node.kind);
        let args = std::slice::from_ref(&value);
        self.handler(element, "edited", if typed { args } else { &[] })?;
        Ok(true)
    }
}

impl ValueType {
    /// Test a host value's type. Record fields are validated by the instance.
    pub fn matches(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Record(name), Value::Record(record)) => return name.as_ref() == record.name(),
            (Self::RecordList(name), Value::RecordList(list)) => {
                return name.as_ref() == list.name();
            }
            _ => {}
        }
        matches!(
            (self, value),
            (Self::Bool, Value::Bool(_))
                | (Self::EventResult, Value::EventResult(_))
                | (Self::FocusReason, Value::FocusReason(_))
                | (Self::DialogRole, Value::DialogRole(_))
                | (Self::StandardButtonKind, Value::StandardButtonKind(_))
                | (Self::DrawerEdge, Value::DrawerEdge(_))
                | (Self::FileDialogMode, Value::FileDialogMode(_))
                | (Self::MessageLevel, Value::MessageLevel(_))
                | (Self::MessageButtons, Value::MessageButtons(_))
                | (Self::KeyEvent, Value::KeyEvent(_))
                | (Self::WheelEvent, Value::WheelEvent(_))
                | (Self::PointerEvent, Value::PointerEvent(_))
                | (Self::PointerEventKind, Value::PointerEventKind(_))
                | (Self::PointerButton, Value::PointerButton(_))
                | (Self::PointerButtons, Value::PointerButtons(_))
                | (Self::CursorShape, Value::CursorShape(_))
                | (Self::SwipeSide, Value::SwipeSide(_))
                | (Self::DragAction, Value::DragAction(_))
                | (Self::TouchPoint, Value::TouchPoint(_))
                | (Self::TouchPoints, Value::TouchPoints(_))
                | (Self::KeyModifiers, Value::KeyModifiers(_))
                | (Self::Int, Value::Int(_))
                | (Self::Float, Value::Float(_))
                | (Self::Length, Value::Length(_))
                | (Self::Percent, Value::Percent(_))
                | (Self::Color, Value::Color(_))
                | (Self::Brush, Value::Brush(_))
                | (Self::String, Value::String(_))
                | (Self::IntList, Value::IntList(_) | Value::IntModel(_))
                | (Self::DateList, Value::DateList(_) | Value::DateModel(_))
                | (
                    Self::StringList,
                    Value::StringList(_) | Value::StringModel(_)
                )
                | (Self::Date, Value::Date(_))
                | (Self::Time, Value::Time(_))
                | (Self::Font, Value::Font(_))
                | (Self::CheckState, Value::CheckState(_))
                | (Self::StyledText, Value::StyledText(_))
                | (Self::Point2D, Value::Point2D(_))
                | (Self::Point3D, Value::Point3D(_))
                | (Self::Vector3D, Value::Vector3D(_))
                | (Self::Quaternion3D, Value::Quaternion3D(_))
                | (Self::RotationTrack3D, Value::RotationTrack3D(_))
                | (Self::Hit3D, Value::Hit3D(_))
                | (Self::Hit3DList, Value::Hit3DList(_))
                | (Self::PhysicsContact3D, Value::PhysicsContact3D(_))
                | (Self::PhysicsHit3D, Value::PhysicsHit3D(_))
                | (Self::PhysicsContact3DList, Value::PhysicsContact3DList(_))
                | (Self::PhysicsHit3DList, Value::PhysicsHit3DList(_))
                | (Self::Bounds2D, Value::Bounds2D(_))
                | (Self::ViewRay3D, Value::ViewRay3D(_))
                | (Self::ProjectedPoint3D, Value::ProjectedPoint3D(_))
                | (Self::SurfaceAnchor3D, Value::SurfaceAnchor3D(_))
                | (Self::RenderStats3D, Value::RenderStats3D(_))
                | (Self::Instance3D, Value::Instance3D(_))
                | (Self::InstanceTable3D, Value::InstanceTable3D(_))
                | (Self::TextureData2D, Value::TextureData2D(_))
                | (Self::TextureData3D, Value::TextureData3D(_))
                | (Self::MeshAsset3D, Value::MeshAsset3D(_))
                | (Self::MeshNode3D, Value::MeshNode3D(_))
                | (Self::MeshMaterial3D, Value::MeshMaterial3D(_))
                | (Self::Bounds3D, Value::Bounds3D(_))
                | (Self::WalkResult3D, Value::WalkResult3D(_))
                | (Self::PhysicsWorld3D, Value::PhysicsWorld3D(_))
                | (Self::SceneModel3D, Value::SceneObjects(_))
                | (Self::Vector2D, Value::Vector2D(_))
                | (Self::Transform2D, Value::Transform2D(_))
                | (Self::Transform3D, Value::Transform3D(_))
                | (Self::LayoutAlignment, Value::LayoutAlignment(_))
                | (Self::Orientation, Value::Orientation(_))
                | (Self::ScrollSnapMode, Value::ScrollSnapMode(_))
                | (Self::ScrollAlignment, Value::ScrollAlignment(_))
                | (Self::SelectionTarget, Value::SelectionTarget(_))
                | (Self::SelectionGesture, Value::SelectionGesture(_))
                | (Self::ScrollBarPolicy, Value::ScrollBarPolicy(_))
                | (Self::FlickDirection, Value::FlickDirection(_))
                | (Self::FlickBoundsBehavior, Value::FlickBoundsBehavior(_))
                | (Self::FlickBoundsMovement, Value::FlickBoundsMovement(_))
                | (Self::PopupPlacement, Value::PopupPlacement(_))
                | (Self::LayoutDirection, Value::LayoutDirection(_))
                | (
                    Self::FlexboxLayoutDirection,
                    Value::FlexboxLayoutDirection(_)
                )
                | (Self::FlexboxLayoutWrap, Value::FlexboxLayoutWrap(_))
                | (Self::CrossAxisAlignment, Value::CrossAxisAlignment(_))
                | (Self::TextWrap, Value::TextWrap(_))
                | (Self::MouseSelectionMode, Value::MouseSelectionMode(_))
                | (Self::InputValidity, Value::InputValidity(_))
                | (
                    Self::TextHorizontalAlignment,
                    Value::TextHorizontalAlignment(_)
                )
                | (Self::TextVerticalAlignment, Value::TextVerticalAlignment(_))
                | (Self::TextOverflow, Value::TextOverflow(_))
                | (Self::ColorScheme, Value::ColorScheme(_))
                | (Self::ApplicationState, Value::ApplicationState(_))
                | (Self::SceneToneMap, Value::SceneToneMap(_))
                | (Self::InputType, Value::InputType(_))
                | (Self::InputPurpose, Value::InputPurpose(_))
                | (
                    Self::KeyboardCapitalization,
                    Value::KeyboardCapitalization(_)
                )
                | (Self::ReturnKey, Value::ReturnKey(_))
                | (Self::AccessibleLive, Value::AccessibleLive(_))
                | (Self::DialInputMode, Value::DialInputMode(_))
                | (Self::Image, Value::Image(_) | Value::ImageAsset(_))
                | (Self::LogLevel, Value::LogLevel(_))
                | (Self::ImageFit, Value::ImageFit(_))
                | (Self::ImageTileMode, Value::ImageTileMode(_))
                | (
                    Self::ImageHorizontalAlignment,
                    Value::ImageHorizontalAlignment(_)
                )
                | (
                    Self::ImageVerticalAlignment,
                    Value::ImageVerticalAlignment(_)
                )
                | (Self::ImageRendering, Value::ImageRendering(_))
                | (Self::ButtonDisplay, Value::ButtonDisplay(_))
        )
    }
}

fn image_asset(value: Value) -> Result<ImageAsset> {
    match value {
        Value::Image(image) => Ok(image.into()),
        Value::ImageAsset(image) => Ok(image),
        _ => Err(evaluation("expected an image")),
    }
}

pub(crate) fn model_value(value: Value) -> Value {
    match value {
        Value::StringList(items) => Value::StringModel(xrack_runtime::VecModel::from(items)),
        Value::IntList(items) => Value::IntModel(items.into()),
        Value::DateList(items) => Value::DateModel(items.into()),
        value => value,
    }
}

/// Match the generated callback ABI, which passes list contents by value.
pub(super) fn callback_value(value: Value) -> Value {
    match value {
        Value::StringModel(model) => Value::StringModel(model.into_snapshot().into()),
        Value::IntModel(model) => Value::IntModel(model.into_snapshot().into()),
        Value::DateModel(model) => Value::DateModel(model.into_snapshot().into()),
        Value::Hit3DList(model) => Value::Hit3DList(model.into_snapshot().into()),
        Value::PhysicsContact3DList(model) => {
            Value::PhysicsContact3DList(model.into_snapshot().into())
        }
        Value::PhysicsHit3DList(model) => Value::PhysicsHit3DList(model.into_snapshot().into()),
        Value::RecordList(list) => {
            let (name, rows) = list.into_snapshot();
            Value::RecordList(RecordList::new(name, rows))
        }
        Value::TouchPoints(points) => Value::TouchPoints(points.into_snapshot().into()),
        value => model_value(value),
    }
}

fn callback_parameter(value: &Value) -> Value {
    // The call site already tracked the live model. A parameter read only
    // copies the sampled values into the expression's own model.
    match value {
        Value::StringModel(model) => Value::StringModel(model.snapshot_untracked().into()),
        Value::IntModel(model) => Value::IntModel(model.snapshot_untracked().into()),
        Value::DateModel(model) => Value::DateModel(model.snapshot_untracked().into()),
        Value::Hit3DList(model) => Value::Hit3DList(model.snapshot_untracked().into()),
        Value::PhysicsContact3DList(model) => {
            Value::PhysicsContact3DList(model.snapshot_untracked().into())
        }
        Value::PhysicsHit3DList(model) => {
            Value::PhysicsHit3DList(model.snapshot_untracked().into())
        }
        Value::RecordList(list) => Value::RecordList(RecordList::new(
            list.name(),
            list.model().snapshot_untracked(),
        )),
        Value::TouchPoints(points) => Value::TouchPoints(points.snapshot_untracked().into()),
        value => model_value(value.clone()),
    }
}

pub(crate) fn host_value(value: Value) -> Value {
    match value {
        Value::StringModel(model) => Value::StringList(model.into_snapshot()),
        Value::IntModel(model) => Value::IntList(model.into_snapshot()),
        Value::DateModel(model) => Value::DateList(model.into_snapshot()),
        Value::Hit3DList(model) => Value::Hit3DList(model.into_snapshot().into()),
        Value::PhysicsContact3DList(model) => {
            Value::PhysicsContact3DList(model.into_snapshot().into())
        }
        Value::PhysicsHit3DList(model) => Value::PhysicsHit3DList(model.into_snapshot().into()),
        value => value,
    }
}

pub(super) fn scene_value(value: Value) -> Value {
    match value {
        Value::Brush(brush) => Value::from(brush),
        value => host_value(value),
    }
}

fn binary(program: &Program, operator: BinaryOperator, lhs: Value, rhs: Value) -> Result<Value> {
    use BinaryOperator::*;
    use Value::*;
    if matches!(operator, Equal | NotEqual) {
        let equal = match (lhs, rhs) {
            (StringModel(a), StringModel(b)) => a.values_eq_owned(b),
            (IntModel(a), IntModel(b)) => a.values_eq_owned(b),
            (DateModel(a), DateModel(b)) => a.values_eq_owned(b),
            (Hit3DList(a), Hit3DList(b)) => a.values_eq_owned(b),
            (PhysicsContact3DList(a), PhysicsContact3DList(b)) => a.values_eq_owned(b),
            (PhysicsHit3DList(a), PhysicsHit3DList(b)) => a.values_eq_owned(b),
            (DateModel(model), DateList(items)) | (DateList(items), DateModel(model)) => {
                model.into_snapshot() == items
            }
            (IntModel(model), IntList(items)) | (IntList(items), IntModel(model)) => {
                model.into_snapshot() == items
            }
            (TouchPoints(a), TouchPoints(b)) => a.values_eq_owned(b),
            (StringModel(model), StringList(items)) | (StringList(items), StringModel(model)) => {
                model.into_snapshot() == items
            }
            (RecordList(a), RecordList(b)) => a
                .values_eq_owned(b, &program.record_validator)
                .map_err(evaluation)?,
            (lhs, rhs) => lhs.eq_with_image_assets(&rhs),
        };
        return Ok(Bool(equal == (operator == Equal)));
    }

    let ordered = |ordering: std::cmp::Ordering| match operator {
        Less => Ok(Bool(ordering.is_lt())),
        LessEqual => Ok(Bool(!ordering.is_gt())),
        Greater => Ok(Bool(ordering.is_gt())),
        GreaterEqual => Ok(Bool(!ordering.is_lt())),
        _ => Err(evaluation("invalid ordered operation")),
    };
    macro_rules! numeric {
        ($lhs:expr, $rhs:expr, $wrap:expr) => {
            match operator {
                Add => Ok($wrap($lhs + $rhs)),
                Subtract => Ok($wrap($lhs - $rhs)),
                Multiply => Ok($wrap($lhs * $rhs)),
                Divide => Ok($wrap($lhs / $rhs)),
                Remainder => Ok($wrap($lhs % $rhs)),
                Less => Ok(Bool($lhs < $rhs)),
                LessEqual => Ok(Bool($lhs <= $rhs)),
                Greater => Ok(Bool($lhs > $rhs)),
                GreaterEqual => Ok(Bool($lhs >= $rhs)),
                _ => Err(evaluation("invalid numeric operation")),
            }
        };
    }

    match (lhs, rhs) {
        (Int(a), Int(b)) => match operator {
            Add => Ok(Int(a.wrapping_add(b))),
            Subtract => Ok(Int(a.wrapping_sub(b))),
            Multiply => Ok(Int(a.wrapping_mul(b))),
            Divide => xrack_runtime::try_int_divide(a, b)
                .map(Int)
                .map_err(evaluation),
            Remainder => xrack_runtime::try_int_remainder(a, b)
                .map(Int)
                .map_err(evaluation),
            _ => numeric!(a, b, Int),
        },
        (Float(a), Float(b)) => numeric!(a, b, Float),
        (Length(a), Length(b)) if operator == Divide => Ok(Float(a.0 / b.0)),
        (Length(xr_length), Length(yr_length)) => numeric!(xr_length.0, yr_length.0, |v| Length(
            xrack_runtime::Length(v)
        )),
        (Length(length), Float(factor)) => {
            numeric!(length.0, factor, |v| Length(xrack_runtime::Length(v)))
        }
        (Float(factor), Length(length)) => {
            numeric!(factor, length.0, |v| Length(xrack_runtime::Length(v)))
        }
        (Date(a), Date(b)) => ordered(a.cmp(&b)),
        (Time(a), Time(b)) => ordered(a.cmp(&b)),
        (Bool(a), Bool(b)) if operator == And => Ok(Bool(a && b)),
        (Bool(a), Bool(b)) if operator == Or => Ok(Bool(a || b)),
        (String(mut a), String(b)) if operator == Add => {
            a.push_str(&b);
            Ok(String(a))
        }
        _ => Err(evaluation("invalid binary operands")),
    }
}

fn physics_function(
    kind: xrack_syntax::builtins::PhysicsFunction,
    inputs: &[Value],
    program: &Program,
    lifetime: &ComponentLifetime,
) -> Result<Value> {
    use xrack_syntax::builtins::PhysicsFunction::*;
    fn declaration_group(tail: &[Value]) -> Result<Option<&str>> {
        match tail {
            [] => Ok(None),
            [Value::String(group)] => Ok(Some(group.as_str())),
            _ => Err(evaluation("invalid physics group argument")),
        }
    }
    let value = match (kind, inputs) {
        (CaptureGroupMotion, [Value::PhysicsWorld3D(world), Value::String(group)]) => {
            Value::StringModel(world.capture_group_motion(group).into())
        }
        (RestoreGroupMotion, [Value::PhysicsWorld3D(world), Value::String(group), tokens]) => {
            let tokens = match tokens {
                Value::StringList(values) => std::borrow::Cow::Borrowed(values.as_slice()),
                Value::StringModel(model) => std::borrow::Cow::Owned(model.snapshot()),
                _ => return Err(evaluation("group motion requires [string] tokens")),
            };
            world.restore_group_motion(group, &tokens).into()
        }
        (
            SyncOwnedBodies,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::String(group),
            ],
        ) => lifetime
            .sync_owned_body_records(world, bodies, group, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncOwnedScene,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::RecordList(joints),
                Value::String(group),
            ],
        ) => lifetime
            .sync_owned_scene_records(world, bodies, joints, group, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncBodies,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                tail @ ..,
            ],
        ) => world
            .sync_body_records(bodies, declaration_group(tail)?, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncScene,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::RecordList(joints),
                tail @ ..,
            ],
        ) => world
            .sync_scene_records(bodies, joints, declaration_group(tail)?, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (JointById, [Value::PhysicsWorld3D(world), Value::String(id)]) => {
            world.joint_by_id(id).into()
        }
        (
            JointById,
            [
                Value::PhysicsWorld3D(world),
                Value::String(id),
                Value::String(group),
            ],
        ) => world.joint_by_id_in_group(id, group).into(),
        (BodyById, [Value::PhysicsWorld3D(world), Value::String(id)]) => {
            world.body_by_id(id).into()
        }
        (
            BodyById,
            [
                Value::PhysicsWorld3D(world),
                Value::String(id),
                Value::String(group),
            ],
        ) => world.body_by_id_in_group(id, group).into(),
        (
            kind @ (AddBody | AddKinematicBody | AddTrigger | ShapeCast | ShapeCastAll
            | ShapeOverlap),
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(rotation),
                Value::RecordList(shapes),
                tail @ ..,
            ],
        ) => {
            let shapes =
                xrack_runtime::PhysicsCollider3D::from_records_with_meshes(shapes, |key| {
                    program.scene_assets.meshes.get(key).cloned()
                });
            match (kind, tail) {
                (
                    AddBody,
                    [
                        Value::Float(mass),
                        Value::Float(friction),
                        Value::Float(restitution),
                    ],
                ) => world
                    .add_body(*center, *rotation, shapes, *mass, *friction, *restitution)
                    .into(),
                (AddKinematicBody, [Value::Float(friction), Value::Float(restitution)]) => world
                    .add_kinematic_body(*center, *rotation, shapes, *friction, *restitution)
                    .into(),
                (AddTrigger, []) => world.add_trigger(*center, *rotation, shapes).into(),
                (
                    ShapeCast | ShapeCastAll,
                    [
                        Value::Vector3D(direction),
                        Value::Float(distance),
                        Value::Int(mask),
                        Value::Int(ignore),
                        Value::Bool(sensors),
                    ],
                ) => {
                    let filter = xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors);
                    if kind == ShapeCast {
                        world
                            .shape_cast(*center, *rotation, shapes, *direction, *distance, filter)
                            .into()
                    } else {
                        Value::PhysicsHit3DList(
                            world
                                .shape_cast_all(
                                    *center, *rotation, shapes, *direction, *distance, filter,
                                )
                                .into(),
                        )
                    }
                }
                (ShapeOverlap, [Value::Int(mask), Value::Int(ignore), Value::Bool(sensors)]) => {
                    let filter = xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors);
                    Value::IntModel(
                        world
                            .shape_overlap(*center, *rotation, shapes, filter)
                            .into(),
                    )
                }
                _ => return Err(evaluation("invalid compound physics argument count")),
            }
        }
        (New, [Value::Vector3D(gravity), Value::Float(timestep)]) => {
            xrack_runtime::PhysicsWorld3D::new(*gravity, *timestep).into()
        }
        (
            AddBox,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Float(mass),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_box(*center, *size, *mass, *friction, *restitution)
            .into(),
        (
            AddSphere,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(mass),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_sphere(*center, *radius, *mass, *friction, *restitution)
            .into(),
        (
            AddKinematicBox,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Vector3D(rotation),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_kinematic_box(*center, *size, *rotation, *friction, *restitution)
            .into(),
        (
            AddBoxTrigger,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Vector3D(rotation),
            ],
        ) => world.add_box_trigger(*center, *size, *rotation).into(),
        (
            SetCollisionFilter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(group),
                Value::Int(ignore_groups),
            ],
        ) => world
            .set_collision_filter(*body, *group, *ignore_groups)
            .into(),
        (
            kind @ (AddFixedJoint | AddSphericalJoint),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(anchor),
            ],
        ) => if kind == AddFixedJoint {
            world.add_fixed_joint(*first, *second, *anchor)
        } else {
            world.add_spherical_joint(*first, *second, *anchor)
        }
        .into(),
        (
            kind @ (AddRevoluteJoint | AddPrismaticJoint),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(anchor),
                Value::Vector3D(axis),
                Value::Float(min),
                Value::Float(max),
            ],
        ) => if kind == AddRevoluteJoint {
            world.add_revolute_joint(*first, *second, *anchor, *axis, *min, *max)
        } else {
            world.add_prismatic_joint(*first, *second, *anchor, *axis, *min, *max)
        }
        .into(),
        (
            AddDistanceJoint,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(first_anchor),
                Value::Point3D(second_anchor),
                Value::Float(min),
                Value::Float(max),
            ],
        ) => world
            .add_distance_joint(*first, *second, *first_anchor, *second_anchor, *min, *max)
            .into(),
        (
            kind @ (SetJointLimits | SetJointMotor),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(first),
                Value::Float(second),
            ],
        ) => if kind == SetJointLimits {
            world.set_joint_limits(*joint, *first, *second)
        } else {
            world.set_joint_motor(*joint, *first, *second)
        }
        .into(),
        (
            SetJointPositionMotor,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(target),
                Value::Float(stiffness),
                Value::Float(damping),
                Value::Float(max_force),
            ],
        ) => world
            .set_joint_position_motor(*joint, *target, *stiffness, *damping, *max_force)
            .into(),
        (
            SetJointBreakImpulse,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(linear_limit),
                Value::Float(angular_limit),
            ],
        ) => world
            .set_joint_break_impulse(*joint, *linear_limit, *angular_limit)
            .into(),
        (JointLinearImpulse, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_linear_impulse(*joint).into()
        }
        (JointAngularImpulse, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_angular_impulse(*joint).into()
        }
        (JointBroken, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_broken(*joint).into()
        }
        (JointActive, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_active(*joint).into()
        }
        (
            JointAnchor,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Int(endpoint),
            ],
        ) => world.joint_anchor(*joint, *endpoint).into(),
        (BrokenJoints, [Value::PhysicsWorld3D(world)]) => Value::IntList(world.broken_joints()),
        (JointPosition, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_position(*joint).into()
        }
        (RemoveJoint, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.remove_joint(*joint).into()
        }
        (TriggerCount, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            world.trigger_count(*trigger).into()
        }
        (TriggerBodies, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntModel(world.trigger_bodies(*trigger).into())
        }
        (
            TriggerOverlaps,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(trigger),
                Value::Int(body),
            ],
        ) => world.trigger_overlaps(*trigger, *body).into(),
        (TriggerEntered, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_entered(*trigger))
        }
        (TriggerExited, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_exited(*trigger))
        }
        (TriggerEvents, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_events(*trigger))
        }
        (IsKinematic, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_kinematic(*body).into()
        }
        (
            SetKinematic,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_kinematic(*body, *enabled).into(),
        (
            SetKinematicTargetWithPivot,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(position),
                Value::Vector3D(rotation),
                Value::Vector3D(pivot),
            ],
        ) => world
            .set_kinematic_target_with_pivot(*body, *position, *rotation, *pivot)
            .into(),
        (
            SetKinematicTarget,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(rotation),
            ],
        ) => world.set_kinematic_target(*body, *center, *rotation).into(),
        (
            SetKinematicContactReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Bool(fixed),
                Value::Bool(kinematic),
            ],
        ) => world
            .set_kinematic_contact_reports(*fixed, *kinematic)
            .into(),
        (ReportStaticKinematicCollisions, [Value::PhysicsWorld3D(world)]) => {
            world.report_static_kinematic_collisions().into()
        }
        (ReportKinematicKinematicCollisions, [Value::PhysicsWorld3D(world)]) => {
            world.report_kinematic_kinematic_collisions().into()
        }
        (
            SetContactReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(send),
                Value::Bool(receive),
            ],
        ) => world.set_contact_reports(*body, *send, *receive).into(),
        (
            SetContactEvents,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_contact_events(*body, *enabled).into(),
        (
            kind @ (ContactBodies | ContactEntered | ContactExited | ContactEvents),
            [Value::PhysicsWorld3D(world), Value::Int(body)],
        ) => {
            let result = match kind {
                ContactBodies => world.contact_bodies(*body),
                ContactEntered => world.contact_entered(*body),
                ContactEvents => world.contact_events(*body),
                _ => world.contact_exited(*body),
            };
            Value::IntModel(result.into())
        }
        (Contacts, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            Value::PhysicsContact3DList(world.contacts(*body).into())
        }
        (Step, [Value::PhysicsWorld3D(world)]) => world.step().into(),
        (
            Advance,
            [
                Value::PhysicsWorld3D(world),
                Value::Float(elapsed),
                Value::Int(max_steps),
            ],
        ) => world.advance(*elapsed, *max_steps).into(),
        (AdvanceRealtime, [Value::PhysicsWorld3D(world), Value::Int(max_steps)]) => {
            world.advance_realtime(*max_steps).into()
        }
        (SetRunning, [Value::PhysicsWorld3D(world), Value::Bool(running)]) => {
            world.set_running(*running).into()
        }
        (SetTimeScale, [Value::PhysicsWorld3D(world), Value::Float(scale)]) => {
            world.set_time_scale(*scale).into()
        }
        (
            SetPoseInterpolation,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_pose_interpolation(*body, *enabled).into(),
        (IsRunning, [Value::PhysicsWorld3D(world)]) => world.is_running().into(),
        (TimeScale, [Value::PhysicsWorld3D(world)]) => world.time_scale().into(),
        (SimulationTime, [Value::PhysicsWorld3D(world)]) => world.simulation_time().into(),
        (Timestep, [Value::PhysicsWorld3D(world)]) => world.timestep().into(),
        (StepCount, [Value::PhysicsWorld3D(world)]) => world.step_count().into(),
        (StepBatchId, [Value::PhysicsWorld3D(world)]) => world.step_batch_id().into(),
        (DroppedTime, [Value::PhysicsWorld3D(world)]) => world.dropped_time().into(),
        (InterpolationAlpha, [Value::PhysicsWorld3D(world)]) => world.interpolation_alpha().into(),
        (InterpolatedPosition, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.interpolated_position(*body).into()
        }
        (InterpolatedRotation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.interpolated_rotation(*body).into()
        }
        (Clear, [Value::PhysicsWorld3D(world)]) => world.clear().into(),
        (Position, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.position(*body).into()
        }
        (Rotation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.rotation(*body).into()
        }
        (Orientation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.orientation(*body).into()
        }
        (IsDynamic, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_dynamic(*body).into()
        }
        (Velocity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.velocity(*body).into()
        }
        (Remove, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.remove(*body).into(),
        (
            kind @ (ApplyImpulse | ApplyForce | ApplyTorque | ApplyTorqueImpulse
            | SetLinearVelocity | SetAngularVelocity),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(value),
            ],
        ) => match kind {
            ApplyImpulse => world.apply_impulse(*body, *value),
            ApplyForce => world.apply_force(*body, *value),
            ApplyTorque => world.apply_torque(*body, *value),
            ApplyTorqueImpulse => world.apply_torque_impulse(*body, *value),
            SetLinearVelocity => world.set_linear_velocity(*body, *value),
            SetAngularVelocity => world.set_angular_velocity(*body, *value),
            _ => return Err(evaluation("invalid rigid body vector operation")),
        }
        .into(),
        (
            kind @ (ApplyForceAt | ApplyImpulseAt),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(value),
                Value::Point3D(point),
            ],
        ) => if kind == ApplyForceAt {
            world.apply_force_at(*body, *value, *point)
        } else {
            world.apply_impulse_at(*body, *value, *point)
        }
        .into(),
        (
            SetContinuousLoad,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(force),
                Value::Vector3D(torque),
            ],
        ) => world.set_continuous_load(*body, *force, *torque).into(),
        (
            ResetBody,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(rotation),
            ],
        ) => world.reset_body(*body, *center, *rotation).into(),
        (RestoreMotion, [Value::PhysicsWorld3D(world), Value::RecordList(bodies)]) => {
            let motions = bodies
                .model()
                .snapshot()
                .into_iter()
                .map(|row| {
                    let (
                        Some(Value::Int(body)),
                        Some(Value::Point3D(position)),
                        Some(Value::Quaternion3D(orientation)),
                        Some(Value::Vector3D(velocity)),
                        Some(Value::Vector3D(angular_velocity)),
                    ) = (
                        row.field("body"),
                        row.field("position"),
                        row.field("orientation"),
                        row.field("velocity"),
                        row.field("angular-velocity"),
                    )
                    else {
                        return Err(evaluation("invalid rigid body motion record"));
                    };
                    Ok(xrack_runtime::PhysicsBodyMotion3D {
                        body: *body,
                        position: *position,
                        orientation: *orientation,
                        velocity: *velocity,
                        angular_velocity: *angular_velocity,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            world.restore_motion(&motions).into()
        }
        (
            WarpBody,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Quaternion3D(rotation_delta),
                tail @ ..,
            ],
        ) => match tail {
            [] => world.warp_body(*body, *center, *rotation_delta),
            [Value::Point3D(arrival)] => {
                world.warp_body_through(*body, *center, *rotation_delta, *arrival)
            }
            _ => return Err(evaluation("invalid warp arrival point")),
        }
        .into(),
        (
            SetMass,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
            ],
        ) => world.set_mass(*body, *mass).into(),
        (
            SetDensity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(density),
            ],
        ) => world.set_density(*body, *density).into(),
        (SetDefaultDensity, [Value::PhysicsWorld3D(world), Value::Float(density)]) => {
            world.set_default_density(*density).into()
        }
        (DefaultDensity, [Value::PhysicsWorld3D(world)]) => world.default_density().into(),
        (UseDefaultDensity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.use_default_density(*body).into()
        }
        (
            SetMassProperties,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
                Value::Point3D(center),
                Value::Vector3D(inertia),
                Value::Vector3D(rotation),
            ],
        ) => world
            .set_mass_properties(*body, *mass, *center, *inertia, *rotation)
            .into(),
        (
            SetInertiaMatrix,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
                Value::Point3D(center),
                Value::Vector3D(x),
                Value::Vector3D(y),
                Value::Vector3D(z),
            ],
        ) => world
            .set_inertia_matrix(*body, *mass, *center, *x, *y, *z)
            .into(),
        (Mass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.mass(*body).into(),
        (CenterOfMass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.center_of_mass(*body).into()
        }
        (LocalCenterOfMass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.local_center_of_mass(*body).into()
        }
        (PrincipalInertia, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.principal_inertia(*body).into()
        }
        (
            InertiaColumn,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(column),
            ],
        ) => world.inertia_column(*body, *column).into(),
        (
            SetMaterial,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(stick),
                Value::Float(slide),
                Value::Float(bounce),
            ],
        ) => world.set_material(*body, *stick, *slide, *bounce).into(),
        (StaticFriction, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.static_friction(*body).into()
        }
        (DynamicFriction, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.dynamic_friction(*body).into()
        }
        (Restitution, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.restitution(*body).into()
        }
        (
            SetDamping,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(linear),
                Value::Float(angular),
            ],
        ) => world.set_damping(*body, *linear, *angular).into(),
        (
            SetGravityScale,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(scale),
            ],
        ) => world.set_gravity_scale(*body, *scale).into(),
        (SetCcdSubsteps, [Value::PhysicsWorld3D(world), Value::Int(maximum)]) => {
            world.set_ccd_substeps(*maximum).into()
        }
        (CcdSubsteps, [Value::PhysicsWorld3D(world)]) => world.ccd_substeps().into(),
        (
            SetBodyCcd,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_body_ccd(*body, *enabled).into(),
        (BodyCcd, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.body_ccd(*body).into(),
        (
            SetSoftCcd,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(distance),
            ],
        ) => world.set_soft_ccd(*body, *distance).into(),
        (SoftCcd, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.soft_ccd(*body).into(),
        (SetLengthUnit, [Value::PhysicsWorld3D(world), Value::Float(length)]) => {
            world.set_length_unit(*length).into()
        }
        (LengthUnit, [Value::PhysicsWorld3D(world)]) => world.length_unit().into(),
        (SetGravity, [Value::PhysicsWorld3D(world), Value::Vector3D(gravity)]) => {
            world.set_gravity(*gravity).into()
        }
        (Gravity, [Value::PhysicsWorld3D(world)]) => world.gravity().into(),
        (UseCharacterWorldGravity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.use_character_world_gravity(*body).into()
        }
        (CharacterGravity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_gravity(*body).into()
        }
        (
            SetAxisLocks,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(linear),
                Value::Int(angular),
            ],
        ) => world.set_axis_locks(*body, *linear, *angular).into(),
        (ClearForces, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.clear_forces(*body).into()
        }
        (AngularVelocity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.angular_velocity(*body).into()
        }
        (IsSleeping, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_sleeping(*body).into()
        }
        (
            AddCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(segment),
            ],
        ) => world.add_character(*center, *radius, *segment).into(),
        (
            SetCharacterMovement,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(velocity),
            ],
        ) => world.set_character_movement(*body, *velocity).into(),
        (
            SetCharacterGravity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(gravity),
            ],
        ) => world.set_character_gravity(*body, *gravity).into(),
        (
            SetCharacterMidAirControl,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_mid_air_control(*body, *enabled).into(),
        (
            SetCharacterInheritPlatformVelocity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world
            .set_character_inherit_platform_velocity(*body, *enabled)
            .into(),
        (
            SetCharacterClimbing,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_climbing(*body, *enabled).into(),
        (CharacterClimbing, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_climbing(*body).into()
        }
        (
            SetCharacterShape,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(radius),
                Value::Float(segment_height),
            ],
        ) => world
            .set_character_shape(*body, *radius, *segment_height)
            .into(),
        (
            SetCharacterOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(step_height),
                Value::Float(snap_distance),
                Value::Float(max_slope),
                Value::Float(push_mass),
            ],
        ) => world
            .set_character_options(*body, *step_height, *snap_distance, *max_slope, *push_mass)
            .into(),
        (
            SetCharacterWallOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(slide),
                Value::Float(jump),
                Value::Float(lock),
            ],
        ) => world
            .set_character_wall_options(*body, *slide, *jump, *lock)
            .into(),
        (
            JumpCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
            ],
        ) => world.jump_character(*body, *speed).into(),
        (
            RequestCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
                Value::Float(buffer_seconds),
                Value::Float(coyote_seconds),
            ],
        ) => world
            .request_character_jump(*body, *speed, *buffer_seconds, *coyote_seconds)
            .into(),
        (
            ReleaseCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(factor),
            ],
        ) => world.release_character_jump(*body, *factor).into(),
        (
            SetCharacterAirJumps,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(count),
                Value::Float(speed),
            ],
        ) => world.set_character_air_jumps(*body, *count, *speed).into(),
        (CharacterAirJumpsLeft, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jumps_left(*body).into()
        }
        (CharacterAirJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jump_count(*body).into()
        }
        (
            TeleportCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
            ],
        ) => world.teleport_character(*body, *center).into(),
        (CharacterGrounded, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_grounded(*body).into()
        }
        (CharacterHitWall, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_wall(*body).into()
        }
        (CharacterWallNormal, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_normal(*body).into()
        }
        (CharacterWallSliding, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_sliding(*body).into()
        }
        (CharacterWallJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_jump_count(*body).into()
        }
        (CharacterHitCeiling, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_ceiling(*body).into()
        }
        (CharacterCollisions, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_collisions(*body).into()
        }
        (CharacterSupport, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_support(*body).into()
        }
        (CharacterCarriedMotion, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_carried_motion(*body).into()
        }
        (CharacterJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_jump_count(*body).into()
        }
        (
            SetCharacterHitReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_hit_reports(*body, *enabled).into(),
        (
            SightExposure,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(origin),
                Value::Vector3D(forward),
                Value::Float(fov),
                Value::Float(distance),
                Value::RecordList(samples),
                Value::Int(mask),
                Value::Int(ignore),
                Value::Int(target),
            ],
        ) => {
            let model = samples.model();
            if model.len() > xrack_runtime::MAX_PHYSICS_SIGHT_SAMPLES {
                return Ok(0.0.into());
            }
            let samples = model
                .snapshot()
                .into_iter()
                .map(|row| match (row.field("position"), row.field("weight")) {
                    (Some(Value::Point3D(position)), Some(Value::Float(weight))) => {
                        Some(xrack_runtime::PhysicsSightSample3D {
                            position: *position,
                            weight: *weight,
                        })
                    }
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid sight sample position or weight"))?;
            world
                .sight_exposure(
                    *origin,
                    *forward,
                    [*fov, *distance],
                    samples,
                    xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, false),
                    *target,
                )
                .into()
        }
        (
            ApplyBuoyancy,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Float(density),
                Value::Float(drag),
                Value::Vector3D(flow),
                Value::RecordList(samples),
            ],
        ) => {
            let model = samples.model();
            if model.len() > xrack_runtime::MAX_BUOYANCY_SAMPLES {
                return Ok((-1.0).into());
            }
            let samples = model
                .snapshot()
                .into_iter()
                .map(|row| {
                    match (
                        row.field("position"),
                        row.field("height"),
                        row.field("volume"),
                    ) {
                        (
                            Some(Value::Point3D(position)),
                            Some(Value::Float(height)),
                            Some(Value::Float(volume)),
                        ) => Some(xrack_runtime::PhysicsBuoyancySample3D {
                            position: *position,
                            height: *height,
                            volume: *volume,
                        }),
                        _ => None,
                    }
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid buoyancy sample"))?;
            world
                .apply_buoyancy(
                    *body,
                    xrack_runtime::PhysicsFluid3D {
                        center: *center,
                        size: *size,
                        density: *density,
                        drag: *drag,
                        flow: *flow,
                    },
                    samples,
                )
                .into()
        }
        (SetForceFields, [Value::PhysicsWorld3D(world), Value::RecordList(fields)]) => {
            let model = fields.model();
            if model.len() > xrack_runtime::MAX_PHYSICS_FORCE_FIELDS {
                return Ok(false.into());
            }
            let fields = model
                .snapshot()
                .into_iter()
                .map(|row| {
                    let (
                        Some(Value::Point3D(center)),
                        Some(Value::Vector3D(size)),
                        Some(Value::Vector3D(rotation)),
                        Some(Value::Float(radius)),
                        Some(Value::Vector3D(acceleration)),
                        Some(Value::Float(attraction)),
                        Some(Value::Float(drag)),
                        Some(Value::Int(group_mask)),
                        Some(Value::Int(priority)),
                        Some(Value::Bool(replace_gravity)),
                    ) = (
                        row.field("center"),
                        row.field("size"),
                        row.field("rotation"),
                        row.field("radius"),
                        row.field("acceleration"),
                        row.field("attraction"),
                        row.field("drag"),
                        row.field("group-mask"),
                        row.field("priority"),
                        row.field("replace-gravity"),
                    )
                    else {
                        return Err(evaluation("invalid force field record"));
                    };
                    Ok(xrack_runtime::PhysicsForceField3D {
                        center: *center,
                        size: *size,
                        rotation: *rotation,
                        radius: *radius,
                        acceleration: *acceleration,
                        attraction: *attraction,
                        drag: *drag,
                        group_mask: *group_mask,
                        priority: *priority,
                        replace_gravity: *replace_gravity,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            world.set_force_fields(fields).into()
        }
        (
            RayCast | RayCastAll,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Int(mask),
                Value::Int(ignore),
                Value::Bool(sensors),
            ],
        ) => {
            if kind == RayCast {
                world
                    .ray_cast(*origin, *direction, *distance, *mask, *ignore, *sensors)
                    .into()
            } else {
                Value::PhysicsHit3DList(
                    world
                        .ray_cast_all(*origin, *direction, *distance, *mask, *ignore, *sensors)
                        .into(),
                )
            }
        }
        (CharacterHits, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            Value::PhysicsContact3DList(world.character_hits(*body).into())
        }
        _ => return Err(evaluation("invalid physics function arguments")),
    };
    Ok(value)
}

fn geometry_function(
    kind: xrack_syntax::builtins::GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    use xrack_runtime::{Point2D, Quaternion3D, Transform2D, Transform3D, Vector2D, scene3d};
    use xrack_syntax::builtins::GeometryFunction::*;
    fn tile_cells(value: &Value) -> Result<xrack_runtime::TileCells<'_>> {
        match value {
            Value::IntList(cells) => Ok(xrack_runtime::TileCells::Slice(cells)),
            Value::IntModel(cells) => Ok(xrack_runtime::TileCells::Model(cells)),
            _ => Err(evaluation("expected a tile index list")),
        }
    }
    fn tile_path_options(inputs: &[Value]) -> Result<(bool, xrack_runtime::TileCells<'_>)> {
        match inputs {
            [] => Ok((false, xrack_runtime::TileCells::Slice(&[]))),
            [Value::Bool(diagonal)] => Ok((*diagonal, xrack_runtime::TileCells::Slice(&[]))),
            [Value::Bool(diagonal), costs] => Ok((*diagonal, tile_cells(costs)?)),
            _ => Err(evaluation(
                "expected an optional diagonal flag and traversal costs",
            )),
        }
    }
    let look_up = |tail: &[Value]| match tail {
        [] => Ok(xrack_runtime::Vector3D::new(0.0, 1.0, 0.0)),
        [Value::Vector3D(up)] => Ok(*up),
        _ => Err(evaluation("invalid up vector for target orientation")),
    };
    let optional_layers = |tail: &[Value]| match tail {
        [] => Ok(None),
        [Value::Int(mask)] => Ok(Some(*mask)),
        _ => Err(evaluation("invalid scene layer mask")),
    };
    fn query_rows(value: &Value) -> Result<std::borrow::Cow<'_, [i64]>> {
        match value {
            Value::IntList(rows) => Ok(std::borrow::Cow::Borrowed(rows)),
            Value::IntModel(rows) => Ok(std::borrow::Cow::Owned(rows.snapshot())),
            _ => Err(evaluation("invalid scene row list")),
        }
    }
    let query_row = |value: &Value| match value {
        Value::Int(row) => Ok(*row),
        _ => Err(evaluation("invalid scene row index")),
    };
    let query_model = |value: &Value, renderables| match value {
        Value::RecordList(records) => Ok(program.prepare_scene(records, renderables)),
        Value::SceneObjects(scene) => Ok(scene.clone()),
        _ => Err(evaluation(
            "expected scene object records or a prepared scene model",
        )),
    };
    Ok(match (kind, inputs) {
        (QuaternionIdentity, []) => Quaternion3D::IDENTITY.into(),
        (
            QuaternionNew,
            [
                Value::Float(x),
                Value::Float(y),
                Value::Float(z),
                Value::Float(w),
            ],
        ) => Quaternion3D::new(*x, *y, *z, *w).into(),
        (QuaternionAxisAngle, [Value::Vector3D(axis), Value::Float(degrees)]) => {
            Quaternion3D::from_axis_angle(*axis, *degrees).into()
        }
        (QuaternionEuler, [Value::Vector3D(angles)]) => Quaternion3D::from_euler(*angles).into(),
        (QuaternionLookRotation, [Value::Vector3D(forward), up @ ..]) => {
            Quaternion3D::look_rotation(*forward, look_up(up)?).into()
        }
        (QuaternionLookAt, [Value::Point3D(from), Value::Point3D(target), up @ ..]) => {
            Quaternion3D::look_at(*from, *target, look_up(up)?).into()
        }
        (QuaternionCompose, [Value::Quaternion3D(first), Value::Quaternion3D(next)]) => {
            first.then(*next).into()
        }
        (QuaternionInverse, [Value::Quaternion3D(rotation)]) => rotation.inverse().into(),
        (
            QuaternionSlerp,
            [
                Value::Quaternion3D(from),
                Value::Quaternion3D(to),
                Value::Float(progress),
            ],
        ) => from.slerp(*to, *progress).into(),
        (QuaternionRotate, [Value::Quaternion3D(rotation), Value::Vector3D(vector)]) => {
            rotation.rotate(*vector).into()
        }
        (MaterialMapNames3D, [Value::MeshMaterial3D(material)]) => {
            Value::StringModel(material.map_names())
        }
        (MaterialMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.map(role).into()
        }
        (
            MaterialWithMap3D,
            [
                Value::MeshMaterial3D(material),
                Value::String(role),
                Value::TextureData2D(map),
            ],
        ) => material.with_map(role, map).into(),
        (MaterialWithoutMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.without_map(role).into()
        }
        (CreateMaterial3D, [properties @ Value::Record(_)]) => {
            xrack_runtime::MeshMaterial3D::from_style(program.material_style(properties)).into()
        }
        (
            MaterialWithProperties3D,
            [
                Value::MeshMaterial3D(material),
                properties @ Value::Record(_),
            ],
        ) => material
            .with_style(program.material_style(properties))
            .into(),
        (kind, [asset, args @ ..]) if kind.uses_mesh_asset() => {
            let asset = match asset {
                Value::String(key) => program.scene_assets.meshes.get(key),
                Value::MeshAsset3D(asset) => asset.asset(),
                _ => return Err(evaluation("invalid mesh asset query")),
            };
            match (kind, args) {
                (MeshNode3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node(selector)
                    })
                    .into(),
                (MeshNode3D, [Value::Int(index)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node_at(*index)
                    })
                    .into(),
                (MeshNodeIndices3D, []) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices("all")
                    }),
                ),
                (MeshNodeIndices3D, [Value::String(kind)]) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices(kind)
                    }),
                ),
                (MeshMaterial3D, [Value::String(slot)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, "")
                    })
                    .into(),
                (MeshMaterial3D, [Value::String(slot), Value::String(variant)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, variant)
                    })
                    .into(),
                (MeshMaterialSlots3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors("")
                    }),
                ),
                (MeshMaterialSlots3D, [Value::String(variant)]) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors(variant)
                    }),
                ),
                (MeshMaterialVariants3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_variant_selectors()
                    }),
                ),
                (MeshAnimationClips3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.animation_clip_selectors()
                    }),
                ),
                (MeshTextureSelectors3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.texture_selectors()
                    }),
                ),
                (MeshTexture3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::TextureData2D::default, |asset| {
                        asset.texture(selector)
                    })
                    .into(),
                (MeshAnimationDuration3D, [Value::String(clip)]) => asset
                    .map_or(0.0, |asset| asset.animation_duration(clip))
                    .into(),
                (
                    MeshAnimationNode3D,
                    [
                        Value::String(clip),
                        Value::Float(time),
                        Value::String(selector),
                    ],
                ) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.animation_node(clip, *time, selector)
                    })
                    .into(),
                _ => return Err(evaluation("invalid mesh asset query arguments")),
            }
        }
        (SceneNode3D, [model, Value::String(object), Value::String(selector)]) => {
            query_model(model, true)?
                .scene_node(object, selector)
                .into()
        }
        (SceneNode3D, [model, Value::String(object), Value::Int(index)]) => {
            query_model(model, true)?
                .scene_node_at(object, *index)
                .into()
        }
        (GeometryStatus3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_status(object).to_owned().into()
        }
        (GeometryError3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_error(object).to_owned().into()
        }
        (Bounds3D, [model, layers @ ..]) => query_model(model, true)?
            .bounds(optional_layers(layers)?)
            .into(),
        (VectorDot3D, [Value::Vector3D(left), Value::Vector3D(right)]) => left.dot(*right).into(),
        (VectorAngle3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.angle_between(*right).into()
        }
        (VectorCross3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.cross(*right).into()
        }
        (VectorNormalized3D, [Value::Vector3D(vector)]) => vector.normalized().into(),
        (
            PlaneHit3D,
            [
                Value::ViewRay3D(ray),
                Value::Point3D(point),
                Value::Vector3D(normal),
            ],
        ) => ray.plane_hit(*point, *normal).into(),
        (SubtreeBounds3D, [model, Value::String(target), layers @ ..]) => query_model(model, true)?
            .subtree_bounds(target, optional_layers(layers)?)
            .into(),
        (Combine3D, [Value::SceneObjects(shared), Value::SceneObjects(local)]) => {
            Value::SceneObjects(program.scene_projections.combine_scenes(shared, local))
        }
        (NodeReference3D, [Value::SceneObjects(model), Value::Int(row)]) => {
            model.node_reference(*row).into()
        }
        (ResolveSurfaceAnchor3D, [Value::SceneObjects(model), Value::SurfaceAnchor3D(anchor)]) => {
            xrack_runtime::scene3d::resolve_surface_anchor(model, anchor.clone()).into()
        }
        (ResolveNode3D, [Value::SceneObjects(model), Value::String(reference)]) => {
            model.resolve_node(reference).into()
        }
        (Fragment3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Fragment,
            ))
        }
        (
            Mount3D,
            [
                Value::SceneObjects(fragment),
                Value::String(key),
                Value::Point3D(position),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            let orientation = match options.get(1) {
                Some(Value::Quaternion3D(value)) => *value,
                _ => xrack_runtime::Quaternion3D::IDENTITY,
            };
            let scale = match options.get(2) {
                Some(Value::Vector3D(value)) => *value,
                _ => xrack_runtime::Vector3D::new(1.0, 1.0, 1.0),
            };
            Value::SceneObjects(fragment.mount_fragment(key, *position, orientation, scale, active))
        }
        (
            Attach3D,
            [
                Value::SceneObjects(scene),
                Value::String(parent),
                Value::SceneObjects(child),
                Value::String(key),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            Value::SceneObjects(
                program
                    .scene_projections
                    .attach_scene(scene, parent, child, key, active),
            )
        }
        (
            Repeat3D,
            [
                Value::SceneObjects(fragment),
                keys,
                Value::InstanceTable3D(placements),
            ],
        ) => {
            let keys = match keys {
                Value::StringModel(keys) => std::borrow::Cow::Owned(keys.snapshot()),
                Value::StringList(keys) => std::borrow::Cow::Borrowed(keys.as_slice()),
                _ => return Err(evaluation("expected string keys for the repeated scene")),
            };
            Value::SceneObjects(fragment.repeat_fragment(&keys, placements))
        }
        (RepeatRows3D, [Value::SceneObjects(fragment), Value::RecordList(rows)]) => {
            Value::SceneObjects(program.scene_projections.repeat_record_rows(fragment, rows))
        }
        (GridIndices3D, [Value::Int(columns), Value::Int(count)]) => {
            Value::IntModel(xrack_runtime::scene3d::grid_indices(*columns, *count))
        }
        (Prepare3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Mountable,
            ))
        }
        (Prepare3D, [Value::RecordList(records), Value::PhysicsWorld3D(world)]) => {
            Value::SceneObjects(
                program
                    .prepare_scene_variant(
                        records,
                        true,
                        xrack_runtime::scene3d::ScenePreparation::Mountable,
                    )
                    .resolve_physics(world),
            )
        }
        (QuaternionTrack, [Value::RecordList(keys)]) => {
            program.scene_projections.record_rotation_track(keys).into()
        }
        (QuaternionTrackKeys, keys) => {
            let (pairs, remainder) = keys.as_chunks::<2>();
            if pairs.is_empty() || !remainder.is_empty() {
                return Err(evaluation("invalid rotation track key pairs"));
            }
            let keys = pairs
                .iter()
                .map(|pair| match pair {
                    [Value::Float(time), Value::Quaternion3D(orientation)] => {
                        Ok((*time, *orientation))
                    }
                    _ => Err(evaluation("invalid rotation track key")),
                })
                .collect::<Result<_>>()?;
            xrack_runtime::RotationTrack3D::new(keys).into()
        }
        (QuaternionSample, [Value::RotationTrack3D(track), Value::Float(time)]) => {
            track.sample(*time).into()
        }
        (
            PathContains,
            [
                Value::String(path),
                Value::Point2D(point),
                Value::Bool(rule),
            ],
        ) => xrack_runtime::canvas_path_contains(path, *point, *rule).into(),
        (
            kind @ (CanvasReadPixels | CanvasReadViewportPixels),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::Int(x),
                Value::Int(y),
                Value::Int(width),
                Value::Int(height),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas pixel source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas pixel source model"))?;
            let region = [*x, *y, *width, *height];
            match (kind, extra) {
                (CanvasReadPixels, [Value::Bool(content)]) => xrack_runtime::canvas_read_pixels(
                    drawing,
                    sources,
                    region,
                    *content,
                    read_canvas_command,
                ),
                (CanvasReadViewportPixels, []) => xrack_runtime::canvas_read_viewport_pixels(
                    drawing,
                    sources,
                    region,
                    read_canvas_command,
                ),
                _ => return Err(evaluation("invalid Canvas pixel coordinates")),
            }
            .into()
        }
        (
            kind @ (CanvasDataUrl | CanvasSave),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::String(destination),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas export source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas export source model"))?;
            let target = match (kind, extra) {
                (CanvasDataUrl, []) => xrack_runtime::CanvasExportTarget::DataUrl(destination),
                (CanvasSave, [Value::Int(width), Value::Int(height)]) => {
                    xrack_runtime::CanvasExportTarget::File {
                        path: destination,
                        size: [*width, *height],
                    }
                }
                _ => return Err(evaluation("invalid Canvas export arguments")),
            };
            let result =
                xrack_runtime::canvas_export(drawing, sources, target, read_canvas_command);
            if kind == CanvasSave {
                result.is_some().into()
            } else {
                result.unwrap_or_else(|| "data:,".into()).into()
            }
        }
        (CanvasGradientEmpty, []) => Brush::canvas_gradient().into(),
        (
            CanvasGradientStop,
            [
                Value::Brush(gradient),
                Value::Float(offset),
                Value::Color(color),
            ],
        ) => gradient.clone().with_canvas_stop(*offset, *color).into(),
        (
            Matrix2D,
            [
                Value::Float(a),
                Value::Float(b),
                Value::Float(c),
                Value::Float(d),
                Value::Length(x),
                Value::Length(y),
            ],
        ) => xrack_runtime::Transform2D::from_coefficients([*a, *b, *c, *d, x.0, y.0]).into(),
        (TextureTransparent, [Value::Int(width), Value::Int(height)]) => {
            xrack_runtime::TextureData2D::transparent(*width, *height).into()
        }
        (
            CanvasPutImageRegion,
            [
                Value::TextureData2D(pixels),
                Value::Float(x),
                Value::Float(y),
                Value::Float(width),
                Value::Float(height),
            ],
        ) => xrack_runtime::canvas_put_image_region(pixels, [*x, *y, *width, *height]).into(),
        (CanvasImageUrl, [Value::String(directory), Value::String(source)]) => {
            xrack_runtime::canvas_image_url(directory, source).into()
        }
        (CanvasFrameHandle, []) => xrack_runtime::canvas_next_frame_handle().into(),
        (CanvasFrameTimestamp, []) => xrack_runtime::canvas_frame_timestamp_millis().into(),
        (CanvasFrameCutoff, []) => xrack_runtime::canvas_frame_delivery_cutoff().into(),
        (CanvasSourceItemSize, [Value::Record(source)]) => read_canvas_source(source)
            .map(xrack_runtime::canvas_snapshot_source_item_size)
            .unwrap_or_default()
            .into(),
        (CanvasPinSource, [Value::Record(source)]) => read_canvas_source(source)
            .is_some_and(xrack_runtime::canvas_pin_source_viewport)
            .into(),
        (CanvasImageData, [Value::Image(image)]) => {
            xrack_runtime::canvas_image_data(image.clone().into()).into()
        }
        (CanvasImageData, [Value::ImageAsset(image)]) => {
            xrack_runtime::canvas_image_data(image.clone()).into()
        }
        (CanvasTextWidth, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_width(text, font).into()
        }
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_width_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_width_styled(text, font, *small_caps, *oblique).into(),
        (CanvasTextOutline, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_outline(text, font).into()
        }
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_outline_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_outline_styled(text, font, *small_caps, *oblique).into(),
        (PathTransform, [Value::String(path), Value::Transform2D(transform)])
        | (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(false),
            ],
        ) => xrack_runtime::canvas_transform_path(path, *transform).into(),
        (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(true),
            ],
        ) => xrack_runtime::canvas_transform_path_continuation(path, *transform).into(),
        (
            PathArc,
            [
                Value::Point2D(center),
                Value::Length(radius),
                Value::Float(start),
                Value::Float(end),
                Value::Bool(clockwise),
                Value::Bool(join),
            ],
        ) => xrack_runtime::canvas_arc(*center, *radius, *start, *end, *clockwise, *join).into(),
        (
            PathTangentArc,
            [
                Value::Point2D(current),
                Value::Point2D(corner),
                Value::Point2D(next),
                Value::Length(radius),
            ],
        ) => xrack_runtime::canvas_tangent_arc(*current, *corner, *next, *radius).into(),
        (PathLastPoint, [Value::String(path)]) => {
            xrack_runtime::canvas_path_last_point(path).into()
        }
        (TextureRgbaBytes, [Value::TextureData2D(data)]) => Value::IntModel(data.rgba_bytes()),
        (
            TileCell,
            [
                cells,
                Value::Int(columns),
                Value::Int(column),
                Value::Int(row),
            ],
        ) => xrack_runtime::tile_cell(tile_cells(cells)?, *columns, *column, *row).into(),
        (
            TileCellIndex,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(point),
            ],
        ) => {
            xrack_runtime::tile_cell_index(tile_cells(cells)?, *columns, [*width, *height], *point)
                .into()
        }
        (
            kind @ (TileVisibilityPath | TileVisibleCells),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Length(radius),
                blocking,
            ],
        ) => {
            let tiles = tile_cells(cells)?;
            let blocking = tile_cells(blocking)?;
            if kind == TileVisibilityPath {
                xrack_runtime::tile_visibility_path(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                )
                .into()
            } else {
                Value::IntModel(xrack_runtime::tile_visible_cells(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                ))
            }
        }
        (
            TileFogTexture,
            [
                states,
                Value::Int(columns),
                Value::Color(hidden),
                Value::Color(remembered),
            ],
        ) => xrack_runtime::tile_fog_texture(tile_cells(states)?, *columns, *hidden, *remembered)
            .into(),
        (
            TileLineOfSight,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Point2D(target),
                blocking,
            ],
        ) => xrack_runtime::tile_line_of_sight(
            tile_cells(cells)?,
            *columns,
            [*width, *height],
            *source,
            *target,
            tile_cells(blocking)?,
        )
        .into(),
        (
            TileFindPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                optional @ ..,
            ],
        ) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::find_tile_path_with_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *goal,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TileFindLinkedPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                links,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let costs = optional
                .first()
                .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)?;
            let enter_goal = optional
                .get(1)
                .is_some_and(|value| matches!(value, Value::Bool(true)));
            Value::IntModel(xrack_runtime::find_linked_tile_path(
                tile_cells(cells)?,
                *columns,
                [*start, *goal],
                tile_cells(blocking)?,
                tile_cells(links)?,
                costs,
                enter_goal,
            ))
        }
        (
            kind @ (TileCheckStageRoute | TileFindStageRoute),
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                links,
                doors,
                switches,
            ],
        ) => {
            let cells = tile_cells(cells)?;
            let endpoints = [*start, *goal];
            let links = tile_cells(links)?;
            let doors = tile_cells(doors)?;
            let switches = tile_cells(switches)?;
            if kind == TileCheckStageRoute {
                xrack_runtime::check_stage_route(cells, *columns, endpoints, links, doors, switches)
                    .into()
            } else {
                Value::IntModel(xrack_runtime::find_stage_route(
                    cells, *columns, endpoints, links, doors, switches,
                ))
            }
        }
        (TileFlowField, [cells, Value::Int(columns), goals, blocking, optional @ ..]) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::tile_flow_field(
                tile_cells(cells)?,
                *columns,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TilePlanTraffic,
            [
                cells,
                Value::Int(columns),
                starts,
                goals,
                blocking,
                Value::Int(horizon),
                optional @ ..,
            ],
        ) if optional.len() <= 1 => {
            let budget = match optional {
                [] => xrack_runtime::DEFAULT_TRAFFIC_BUDGET,
                [Value::Int(budget)] => *budget,
                _ => return Err(evaluation("expected an optional traffic search budget")),
            };
            Value::IntModel(xrack_runtime::plan_tile_traffic(
                tile_cells(cells)?,
                *columns,
                tile_cells(starts)?,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                [*horizon, budget],
            ))
        }
        (
            TileReachCosts,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(budget),
                blocking,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let model = |index| {
                optional
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            Value::IntModel(xrack_runtime::tile_reach_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *budget,
                tile_cells(blocking)?,
                model(0)?,
                model(1)?,
            ))
        }
        (
            kind @ (FindNavigationPath3D | NearestReachableWaypoint3D),
            [
                Value::RecordList(points),
                Value::RecordList(links),
                Value::Int(start),
                target @ ..,
            ],
        ) => {
            let points =
                points
                    .model()
                    .snapshot()
                    .into_iter()
                    .map(|row| match row.field("position") {
                        Some(Value::Point3D(point)) => Some(*point),
                        _ => None,
                    });
            let links = links.model().snapshot().into_iter().filter_map(|row| {
                let (Some(Value::Int(from)), Some(Value::Int(to))) =
                    (row.field("from-node"), row.field("to-node"))
                else {
                    return None;
                };
                let penalty = match row.field("penalty") {
                    Some(Value::Float(value)) => *value,
                    _ => 0.0,
                };
                Some(xrack_runtime::scene3d::NavigationEdge3D {
                    from: *from,
                    to: *to,
                    enabled: row.field("enabled") != Some(&Value::Bool(false)),
                    two_way: row.field("two-way") != Some(&Value::Bool(false)),
                    penalty,
                })
            });
            match (kind, target) {
                (FindNavigationPath3D, [Value::Int(goal)]) => Value::IntModel(
                    xrack_runtime::scene3d::find_navigation_path(points, links, *start, *goal),
                ),
                (
                    NearestReachableWaypoint3D,
                    [Value::Point3D(position), Value::Float(distance)],
                ) => Value::Int(xrack_runtime::scene3d::nearest_reachable_navigation_point(
                    points, links, *start, *position, *distance,
                )),
                _ => return Err(evaluation("invalid navigation query arguments")),
            }
        }
        (
            kind @ (TileMoveBox | TileContactCell),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                Value::Vector2D(motion),
                blocking,
                options @ ..,
            ],
        ) if options.len() <= 4 => {
            let cells = tile_cells(cells)?;
            let list = |index| {
                options
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            let ignored_platform_row = match options.get(1) {
                Some(Value::Int(row)) => *row,
                None => -1,
                _ => return Err(evaluation("expected an ignored platform row index")),
            };
            let terrain = xrack_runtime::TileTerrain {
                surfaces: xrack_runtime::TileSurfaces {
                    blocking: tile_cells(blocking)?,
                    one_way: list(0)?,
                    ignored_platform_row,
                },
                rise_right: list(2)?,
                rise_left: list(3)?,
            };
            let tile_size = [*width, *height];
            if kind == TileContactCell {
                xrack_runtime::tile_terrain_contact_cell(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            } else {
                xrack_runtime::move_tile_terrain_box(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            }
        }
        (
            TileBoxClear,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                blocking,
                slopes @ ..,
            ],
        ) if slopes.len() <= 2 => {
            let empty = xrack_runtime::TileCells::Slice(&[]);
            let list = |index| slopes.get(index).map_or(Ok(empty), tile_cells);
            xrack_runtime::tile_box_clear(
                tile_cells(cells)?,
                *columns,
                [*width, *height],
                *center,
                *half,
                xrack_runtime::TileTerrain {
                    surfaces: xrack_runtime::TileSurfaces {
                        blocking: tile_cells(blocking)?,
                        one_way: empty,
                        ignored_platform_row: -1,
                    },
                    rise_right: list(0)?,
                    rise_left: list(1)?,
                },
            )
            .into()
        }
        (TexturePixel, [Value::TextureData2D(data), Value::Int(x), Value::Int(y)]) => {
            data.pixel(*x, *y).into()
        }
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntModel(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_model(*width, *height, pixels).into(),
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntList(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_ints(*width, *height, pixels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntModel(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_model(*w, *h, *d, voxels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntList(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_ints(*w, *h, *d, voxels).into(),
        (PrepareInstanceTable3D, [Value::RecordList(rows)]) => {
            program.scene_projections.record_instance_table(rows).into()
        }
        (
            SliceInstanceTable3D,
            [
                Value::InstanceTable3D(table),
                Value::Int(start),
                Value::Int(count),
            ],
        ) => table.slice(*start, *count).into(),
        (TableInstance3D, [Value::InstanceTable3D(table), Value::Int(index)]) => {
            table.instance(*index).into()
        }
        (RandomInstanceTable3D, [Value::Record(settings)]) => {
            xrack_runtime::InstanceTable3D::from_random(scene3d::SceneRandomInstances::from_record(
                settings,
            ))
            .into()
        }
        (Point, [Value::Length(x), Value::Length(y)]) => Point2D::new(*x, *y).into(),
        (Vector, [Value::Length(x), Value::Length(y)]) => Vector2D::new(*x, *y).into(),
        (IdentityTransform3D, []) => Transform3D::IDENTITY.into(),
        (
            BasisTransform3D,
            [
                Value::Point3D(origin),
                Value::Vector3D(x),
                Value::Vector3D(y),
                Value::Vector3D(z),
            ],
        ) => Transform3D::from_basis(*origin, *x, *y, *z).into(),
        (
            TrsTransform3D,
            [
                Value::Point3D(position),
                Value::Quaternion3D(orientation),
                Value::Vector3D(scale),
            ],
        ) => Transform3D::from_trs(*position, *orientation, *scale).into(),
        (ComposeTransform3D, [Value::Transform3D(a), Value::Transform3D(b)]) => a.then(**b).into(),
        (InverseTransform3D, [Value::Transform3D(transform), Value::Transform3D(fallback)]) => {
            transform
                .inverse()
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (InvertibleTransform3D, [Value::Transform3D(transform)]) => {
            transform.is_invertible().into()
        }
        (DeterminantTransform3D, [Value::Transform3D(transform)]) => transform.determinant().into(),
        (MapPointTransform3D, [Value::Transform3D(transform), Value::Point3D(point)]) => {
            transform.map_point(*point).into()
        }
        (MapVectorTransform3D, [Value::Transform3D(transform), Value::Vector3D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (
            MapNormalTransform3D,
            [
                Value::Transform3D(transform),
                Value::Vector3D(normal),
                Value::Vector3D(fallback),
            ],
        ) => transform.map_normal(*normal).unwrap_or(*fallback).into(),
        (Identity, []) => Transform2D::IDENTITY.into(),
        (Translation, [Value::Length(x), Value::Length(y)]) => {
            Transform2D::translation(*x, *y).into()
        }
        (Rotation, [Value::Float(degrees)]) => Transform2D::rotation(*degrees).into(),
        (Scale, [Value::Float(x), Value::Float(y)]) => Transform2D::scale(*x, *y).into(),
        (Compose, [Value::Transform2D(a), Value::Transform2D(b)]) => a.then(*b).into(),
        (Around, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.around(*point).into()
        }
        (MapPoint, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.map_point(*point).into()
        }
        (Inverse2D, [Value::Transform2D(transform)]) => {
            transform.inverse().unwrap_or_default().into()
        }
        (IsInvertible2D, [Value::Transform2D(transform)]) => transform.inverse().is_some().into(),
        (IsNonsingular2D, [Value::Transform2D(transform)]) => transform.is_nonsingular().into(),
        (MapVector, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (UnmapDirection2D, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.unmap_direction(*vector).into()
        }
        (Point3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Point3D::new(*x, *y, *z).into()
        }
        (Vector3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Vector3D::new(*x, *y, *z).into()
        }
        (
            Hit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_model(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHit3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_model(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitAll3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_objects(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitAllCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitInstance3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance(
            query_model(model, true)?.as_ref(),
            [*yaw, *pitch, *distance],
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            HitInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHitInstance3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_instance(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            HitRow3D | HitSubset3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let orbit = [*yaw, *pitch, *distance];
            let layers = optional_layers(layers)?;
            if kind == HitRow3D {
                scene3d::hit_row(&scene, orbit, *viewport, *pointer, query_row(rows)?, layers)
                    .into()
            } else {
                scene3d::hit_subset(
                    &scene,
                    orbit,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            HitRowCamera3D | HitSubsetCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            if kind == HitRowCamera3D {
                scene3d::hit_row_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::hit_subset_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            RayHitRow3D | RayHitSubset3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            if kind == RayHitRow3D {
                scene3d::ray_hit_row(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::ray_hit_subset(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            PickInRect3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            PickInRectCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            ClosestPoint3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point(
            query_model(model, true)?.as_ref(),
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            ClosestPointOn3D,
            [
                model,
                Value::String(object_id),
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point_on(
            query_model(model, true)?.as_ref(),
            object_id,
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_cast(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_slide(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereWalk3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => scene3d::sphere_walk(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            },
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_cast(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleSupports3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(depth),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(slope),
                Value::Int(limit),
                layers @ ..,
            ],
        ) => scene3d::capsule_supports(
            query_model(model, true)?.as_ref(),
            *origin,
            scene3d::CapsuleSupportOptions {
                depth: *depth,
                radius: *radius,
                segment_height: *height,
                max_slope: *slope,
                limit: *limit,
            },
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleTriggerOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleTriggerCrossings3D,
            [
                model,
                Value::Point3D(from),
                Value::Point3D(to),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_crossings(
            query_model(model, true)?.as_ref(),
            *from,
            *to,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_slide(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            kind @ (CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D),
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => {
            let objects = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            let options = scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            };
            if kind == CapsuleWalk3D {
                scene3d::capsule_walk(&objects, *origin, *displacement, *height, options, layers)
                    .into()
            } else {
                let walk = if kind == CapsuleWalkWithContacts3D {
                    scene3d::capsule_walk_with_contacts
                } else {
                    scene3d::capsule_walk_result
                };
                walk(&objects, *origin, *displacement, *height, options, layers).into()
            }
        }
        (
            RayHitAll3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_all(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        (
            Project3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project(*yaw, *pitch, *distance, *viewport, *point).into(),
        (
            Unproject3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject(
            *yaw, *pitch, *distance, *viewport, *point, *depth, *fallback,
        )
        .into(),
        (
            ProjectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project_camera(query_model(model, false)?.as_ref(), id, *viewport, *point)
            .into(),
        (
            UnprojectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject_camera(
            query_model(model, false)?.as_ref(),
            id,
            *viewport,
            *point,
            *depth,
            *fallback,
        )
        .into(),
        (
            SceneInstance3D,
            [
                model,
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance([*row, *node, *instance])
            .into(),
        (
            SceneInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance_camera(camera, *viewport, [*row, *node, *instance])
            .into(),
        (
            SceneInstanceOrbit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance_orbit(
                [*yaw, *pitch, *distance],
                *viewport,
                [*row, *node, *instance],
            )
            .into(),
        (PathLength3D, [Value::SceneObjects(model), Value::String(path)]) => {
            Value::Float(model.path_length(path))
        }
        (
            PathPosition3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Point3D(fallback),
            ],
        ) => model
            .path_position(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        (
            PathTangent3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Vector3D(fallback),
            ],
        ) => model
            .path_tangent(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        (
            MapPosition3D,
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Point3D(position),
                Value::Point3D(fallback),
            ],
        ) => query_model(model, false)?
            .map_position(from, to, *position)
            .unwrap_or(*fallback)
            .into(),
        (
            kind @ (MapDirection3D | MapVector3D),
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Vector3D(direction),
                Value::Vector3D(fallback),
            ],
        ) => {
            let model = query_model(model, false)?;
            let mapped = if kind == MapDirection3D {
                model.map_direction(from, to, *direction)
            } else {
                model.map_vector(from, to, *direction)
            };
            mapped.unwrap_or(*fallback).into()
        }
        (NodePosition3D, [model, Value::String(node), Value::Point3D(fallback)]) => {
            query_model(model, false)?
                .node_position(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeOrientation3D, [model, Value::String(node), Value::Quaternion3D(fallback)]) => {
            query_model(model, false)?
                .node_orientation(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeTransform3D, [model, Value::String(node), Value::Transform3D(fallback)]) => {
            query_model(model, false)?
                .node_transform(node)
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (NodeScale3D, [model, Value::String(node), Value::Vector3D(fallback)]) => {
            query_model(model, false)?
                .node_scale(node)
                .unwrap_or(*fallback)
                .into()
        }
        (
            PickCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            Pick3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_model(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(evaluation("invalid geometry operands")),
    })
}

fn math_function(kind: xrack_syntax::builtins::MathFunction, inputs: &[Value]) -> Result<Value> {
    use xrack_syntax::builtins::MathFunction::*;

    let invalid = || evaluation("invalid math function operands");
    if let [Value::Int(a), rest @ ..] = inputs {
        return Ok(Value::Int(match (kind, rest) {
            (Min, [Value::Int(b)]) => (*a).min(*b),
            (Max, [Value::Int(b)]) => (*a).max(*b),
            (Clamp, [Value::Int(b), Value::Int(c)]) => xrack_runtime::clamp_int(*a, *b, *c),
            (Abs, []) => a.saturating_abs(),
            (Mod, [Value::Int(b)]) => xrack_runtime::modulo_int(*a, *b),
            (BitAnd, [Value::Int(b)]) => a & b,
            (BitOr, [Value::Int(b)]) => a | b,
            _ => return Err(invalid()),
        }));
    }
    let float = |value: &Value| match value {
        Value::Float(value) => Ok(*value),
        Value::Length(value) => Ok(value.0),
        Value::Percent(value) => Ok(value.0),
        _ => Err(invalid()),
    };
    let [first, rest @ ..] = inputs else {
        return Err(invalid());
    };
    let a = float(first)?;
    let value = match (kind, rest) {
        (Min, [b]) => xrack_runtime::min_float(a, float(b)?),
        (Max, [b]) => xrack_runtime::max_float(a, float(b)?),
        (Clamp, [b, c]) => xrack_runtime::clamp_float(a, float(b)?, float(c)?),
        (Abs, []) => a.abs(),
        (Mod, [b]) => a.rem_euclid(float(b)?),
        (Sign, []) => xrack_runtime::number_sign(a),
        (Sqrt, []) => a.sqrt(),
        (Pow, [b]) => a.powf(float(b)?),
        (Exp, []) => a.exp(),
        (Ln, []) => a.ln(),
        (Log, [b]) => a.log(float(b)?),
        (Sin, []) => a.sin(),
        (Cos, []) => a.cos(),
        (Tan, []) => a.tan(),
        (Asin, []) => a.asin(),
        (Acos, []) => a.acos(),
        (Atan, []) => a.atan(),
        (Atan2, [b]) => a.atan2(float(b)?),
        (Hypot, [b]) => a.hypot(float(b)?),
        (ToRadians, []) => a.to_radians(),
        (ToDegrees, []) => a.to_degrees(),
        (IsFinite, []) => return Ok(Value::Bool(a.is_finite())),

        (Floor, []) => return Ok(Value::Int(xrack_runtime::floor_to_int(a))),
        (Ceil, []) => return Ok(Value::Int(xrack_runtime::ceil_to_int(a))),
        _ => return Err(invalid()),
    };
    Ok(match first {
        Value::Length(_) => Value::Length(Length(value)),
        Value::Percent(_) => Value::Percent(xrack_runtime::Percent(value)),
        _ => Value::Float(value),
    })
}

fn string_function(
    kind: xrack_syntax::builtins::StringFunction,
    inputs: &[&Value],
) -> Result<Value> {
    use xrack_syntax::builtins::StringFunction::*;
    match (kind, inputs) {
        (Trim, [Value::String(text)]) => Ok(Value::String(text.trim().to_owned())),
        (IsEmpty, [Value::String(text)]) => Ok(Value::Bool(text.is_empty())),
        (Contains, [Value::String(text), Value::String(part)]) => {
            Ok(Value::Bool(text.contains(part.as_str())))
        }
        (StartsWith, [Value::String(text), Value::String(prefix)]) => {
            Ok(Value::Bool(text.starts_with(prefix.as_str())))
        }
        (EndsWith, [Value::String(text), Value::String(suffix)]) => {
            Ok(Value::Bool(text.ends_with(suffix.as_str())))
        }
        (ReplaceAll, [Value::String(text), Value::String(from), Value::String(to)]) => {
            Ok(Value::String(text.replace(from.as_str(), to)))
        }
        (Lowercase, [Value::String(text)]) => Ok(Value::String(text.to_lowercase())),
        (Uppercase, [Value::String(text)]) => Ok(Value::String(text.to_uppercase())),
        (IsInt, [Value::String(text)]) => Ok(Value::Bool(xrack_runtime::parse_int(text).is_some())),
        (IsFloat, [Value::String(text)]) => {
            Ok(Value::Bool(xrack_runtime::parse_float(text).is_some()))
        }
        (ToInt, [Value::String(text), Value::Int(fallback)]) => Ok(Value::Int(
            xrack_runtime::parse_int(text).unwrap_or(*fallback),
        )),
        (ToFloat, [Value::String(text), Value::Float(fallback)]) => Ok(Value::Float(
            xrack_runtime::parse_float(text).unwrap_or(*fallback),
        )),
        (CharacterCount, [Value::String(text)]) => {
            Ok(Value::Int(xrack_runtime::character_count(text)))
        }
        (Split, [Value::String(text), Value::String(separator)]) => Ok(Value::StringModel(
            xrack_runtime::split_string(text, separator),
        )),
        (Join, [Value::StringModel(fields), Value::String(separator)]) => {
            Ok(Value::String(fields.join(separator)))
        }
        (Join, [Value::StringList(fields), Value::String(separator)]) => {
            Ok(Value::String(fields.join(separator)))
        }
        _ => Err(evaluation("invalid string function operands")),
    }
}

fn color_function(kind: xrack_syntax::builtins::ColorFunction, inputs: &[Value]) -> Result<Value> {
    use xrack_runtime::Color;
    use xrack_syntax::builtins::ColorFunction::*;
    Ok(Value::Color(match (kind, inputs) {
        (Rgb, [Value::Int(r), Value::Int(g), Value::Int(b)]) => Color::from_rgba(*r, *g, *b, 1.0),
        (Rgba, [Value::Int(r), Value::Int(g), Value::Int(b), Value::Float(a)]) => {
            Color::from_rgba(*r, *g, *b, *a)
        }
        (WithAlpha, [Value::Color(color), Value::Float(alpha)]) => color.with_alpha(*alpha),
        (
            Mix,
            [
                Value::Color(first),
                Value::Color(second),
                Value::Float(amount),
            ],
        ) => first.mix(*second, *amount),
        _ => return Err(evaluation("invalid color function operands")),
    }))
}
