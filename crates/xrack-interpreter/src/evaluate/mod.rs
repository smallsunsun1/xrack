//! Interpreter state, instance allocation, and the runtime Component implementation.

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
use xrack_syntax::property::PropertyId as Prop;

use xrack_syntax::ast::PropertyMode;
use xrack_syntax::builtins::GAMEPAD_CHANGED;

mod callbacks;
mod canvas;
mod combo;
mod control_actions;
mod control_state;
mod editors;
mod events;
mod expressions;
mod geometry;
mod loaders;
mod operators;
mod physics;
mod properties;
mod reload;
mod render;
mod routing;
mod row_bindings;
mod scene_loaders;
mod selection;
mod statements;

use canvas::{read_canvas_command, read_canvas_source};
use geometry::geometry_function;
use operators::{binary, color_function, math_function, string_function};
use physics::physics_function;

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

#[cfg(all(feature = "live-reload", any(unix, windows)))]
type TraceSlot = Rc<OnceCell<Rc<live_trace::Trace>>>;

pub(crate) struct State {
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
    callback_slots: BTreeMap<Member, CallbackSlot<CallbackBinding>>,
    pub(crate) signals: RefCell<BTreeMap<Member, Rc<xrack_runtime::Signal<Vec<Value>>>>>,
    callback_defaults: BTreeMap<Member, Property<Option<Value>>>,
    controls: BTreeMap<Member, Property<Option<Value>>>,
    pub(crate) layout: viewport::Handles,
    combo_items: RefCell<BTreeMap<String, Rc<Property<xrack_runtime::ComboItems>>>>,
    image_playback: RefCell<BTreeMap<String, Rc<ImagePlaybackSlot>>>,
    media: RefCell<BTreeMap<String, Rc<xrack_runtime::MediaSlot>>>,
    table_columns: OnceCell<Property<xrack_runtime::TableColumnWindow>>,
    render_slots: Box<[Property<Node>]>,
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
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
        // Row scopes share the component definition, but the schedule stops
        // at the repeat boundary. Never allocate the enclosing slots per row.
        let slot_count = if row.is_none() {
            definition.render_slots
        } else {
            0
        };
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
        #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
                        value: Property::default().traced(
                            format!("{}.{}", member.owner, member.name),
                            |v| match v {
                                Value::Int(n) => Some(n.to_string()),
                                Value::Float(n) => Some(n.to_string()),
                                Value::Bool(n) => Some(n.to_string()),
                                _ => None,
                            },
                        ),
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
                #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
                signals: RefCell::default(),
                // Fixed functions and forwarded aliases have no replaceable body.
                // Signals only need a binding here when the parent supplied a listener.
                callback_slots: definition
                    .callbacks
                    .iter()
                    .filter(|(member, function)| {
                        !function.method
                            && function.alias.is_none()
                            && keys.contains(member.owner.as_str())
                            && (!function.signal
                                || callbacks.contains_key(std::slice::from_ref(*member)))
                    })
                    .map(|(member, _)| (member.clone(), CallbackSlot::default()))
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
                render_slots: (0..slot_count).map(|_| Property::default()).collect(),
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
            let slot = instance.0.callback_slots.get(&member).ok_or_else(|| {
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
            .chain(&self.objects)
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
                .map(|(path, functions)| {
                    let binding: CallbackBinding = match functions.as_slice() {
                        [one] => parent.bind_callback(one.clone()),
                        many => {
                            // Only signals permit more than one listener on the same input.
                            let slots: Vec<_> = many
                                .iter()
                                .cloned()
                                .map(|function| parent.bind_callback(function))
                                .collect();
                            Rc::new(move |args| {
                                for slot in &slots {
                                    slot(args)?;
                                }
                                Ok(None)
                            })
                        }
                    };
                    (path.clone(), binding)
                })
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
                .any(|binding| binding.id == Prop::CURRENT_VALUE)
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
                .any(|binding| matches!(binding.id, Prop::CHECK_STATE | Prop::TRISTATE))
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

    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    pub(crate) fn trace(&self) -> Option<&Rc<live_trace::Trace>> {
        self.0.trace.get()
    }

    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    pub(crate) fn attach_trace(&self, trace: Rc<live_trace::Trace>) {
        let _ = self.0.trace.set(trace);
    }

    pub(crate) fn cached_property(&self, member: &Member) -> Option<Value> {
        // The loader resolves and validates alias chains. Follow their mounted
        // endpoints without reading a lazy expression or invoking a linked input.
        let mut instance = self;
        let (mut owner, mut name) = (member.owner.as_str(), member.name.as_str());
        loop {
            if let Some(child) = instance.0.children.get()?.get(owner) {
                instance = child;
                owner = "root";
                continue;
            }
            let binding = instance.0.values.get_named(owner, name)?;
            if binding.shadowed_by_control {
                return None;
            }
            if let PropertySource::Alias(target) = &binding.definition.source {
                owner = &target.owner;
                name = &target.name;
                continue;
            }
            let Some(mut input) = binding.input.as_deref() else {
                return binding.value.cached_value();
            };
            while let BoundInput::ReadOnly(base) = input {
                input = base;
            }
            return match input {
                BoundInput::Local(value)
                | BoundInput::Initial { value, .. }
                | BoundInput::State { value, .. } => value.cached_value()?.ok(),
                BoundInput::Linked { .. } | BoundInput::ReadOnly(_) => None,
            };
        }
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
    fn input_scalar(&self, name: &str) -> Option<Value> {
        let p = self.require_public(&Member::root(name), true).ok()?;
        match p.ty {
            ValueType::Bool
            | ValueType::Int
            | ValueType::Float
            | ValueType::String
            | ValueType::Color
            | ValueType::Length
            | ValueType::Percent => self.get(name).ok(),
            _ => None,
        }
    }
    fn set_input_scalar(&mut self, name: &str, value: Value) -> bool {
        matches!(
            value,
            Value::Int(_)
                | Value::Float(_)
                | Value::Bool(_)
                | Value::String(_)
                | Value::Color(_)
                | Value::Length(_)
                | Value::Percent(_)
        ) && self.set(name, value).is_ok()
    }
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
        let result = self.execute(handler, &[]).and_then(|value| match value {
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
            self.capture_result(self.execute(handler, &[state.into()]));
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
            self.capture_result(self.execute(handler, &arguments));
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
            event @ (RoutedEvent::Edit(_) | RoutedEvent::EditStyled(_)) => {
                let text = match event {
                    RoutedEvent::Edit(text) => *text,
                    RoutedEvent::EditStyled(value) => value.text(),
                    _ => return false,
                };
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
                        .edit_control(target.element, node, text.into(), input)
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
