use crate::{CheckState, ItemKind, PaintNode, PaintNodeContext, SliderRange};
use crate::{Color, EventResult, FocusEvent, KeyEvent, KeyPhase, Node, PointerEvent, WheelEvent};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
};

/// Logical-pixel geometry shared by native controls and the host.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CustomItemRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl CustomItemRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

/// The persistent identity of one mounted CustomItem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CustomItemId(pub(crate) usize);

#[derive(Clone, Copy)]
pub struct CustomItemData<'a> {
    pub id: Option<CustomItemId>,
    pub data: &'a str,
    pub revision: i64,
    /// Public .xr inputs, captured for this frame. Access them through the generated item API.
    pub inputs: Option<&'a crate::RecordValue>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CustomItemPlacement {
    pub bounds: CustomItemRect,
    pub window_bounds: CustomItemRect,
    /// Conservative visible rectangle in the item's local coordinates.
    pub visible_bounds: CustomItemRect,
    pub visible: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy)]
pub struct CustomItemContext<'a> {
    pub state: CustomItemData<'a>,
    pub placement: CustomItemPlacement,
    target: Option<&'a crate::GeometryTarget>,
    node: &'a Node,
}

impl<'a> CustomItemContext<'a> {
    /// Direct children in the named content slot, in declaration order.
    /// An unassigned child occupies the default content slot.
    pub fn slot_indices(self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.node
            .children
            .iter()
            .enumerate()
            .filter_map(move |(i, child)| {
                let slot = child
                    .text("content-slot")
                    .filter(|s| !s.is_empty())
                    .unwrap_or("content");
                (slot == name).then_some(i)
            })
    }

    #[doc(hidden)]
    pub fn for_node(node: &'a Node, placement: CustomItemPlacement) -> Self {
        Self {
            state: node.custom_item_data(),
            placement,
            target: node.geometry_target(),
            node,
        }
    }

    /// Only a live mount can route a write or signal back to its owning component.
    #[doc(hidden)]
    pub fn send(self, request: crate::WidgetRequest<'_>) -> bool {
        self.placement.enabled
            && self.placement.visible
            && self.node.mounted_item().is_none_or(|item| item.is_live())
            && self
                .node
                .widget_route()
                .is_some_and(|route| route.dispatch(request))
    }

    /// A weak handle for scheduling layout or paint from the owning UI thread.
    pub fn updater(self) -> Option<crate::CustomItemUpdater> {
        self.target.map(crate::GeometryTarget::custom_item_updater)
    }

    pub fn request_update(self, update: CustomItemUpdate) {
        if let Some(handle) = self.target.and_then(crate::GeometryTarget::resolve) {
            handle.request_custom_item_update(update);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomItemUpdate {
    /// Layout, baseline and painting can depend on the data change.
    Layout,
    /// Reuse layout. Hit testing and painting read the current data.
    Paint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CustomItemChange {
    Mounted,
    Placement { previous: CustomItemPlacement },
    Unmounted,
}

/// A custom editor's committed text and selection. Offsets are UTF-8 byte
/// boundaries. The caret is local to this item, in logical pixels.
#[derive(Clone, Debug)]
pub struct TextClient {
    /// Monotonic within one mount. Advance on document replacement and undo,
    /// including edits that restore the same text. Preedit alone leaves it stable.
    pub revision: u64,
    pub text: Rc<str>,
    pub anchor: usize,
    pub focus: usize,
    pub caret: CustomItemRect,
    pub multiline: bool,
    pub read_only: bool,
    pub composing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextClientEvent<'a> {
    Preedit {
        text: &'a str,
        cursor: Option<(usize, usize)>,
    },
    Commit(&'a str),
    Cancel,
    Select {
        anchor: usize,
        focus: usize,
    },
    Replace {
        start: usize,
        end: usize,
        text: &'a str,
    },
}

pub enum CustomItemEvent<'a> {
    Text(TextClientEvent<'a>),
    Pointer(&'a PointerEvent),
    Key(KeyPhase, &'a KeyEvent),
    Wheel(&'a WheelEvent),
    Focus(FocusEvent),
    Activate,
    /// Requested value after applying the slider bounds and step.
    SetValue(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CustomItemRole {
    #[default]
    Button,
    Image,
    Group,
    CheckBox(CheckState),
    Switch(bool),
    /// Publish a numeric value and handle SetValue in event or event_mut.
    Slider(SliderRange),
}

impl CustomItemRole {
    pub fn activatable(self) -> bool {
        matches!(self, Self::Button | Self::CheckBox(_) | Self::Switch(_))
    }
}

/// Drawing commands in the same local coordinates passed to contains().
pub enum CustomItemDrawing {
    /// An ordered set of immutable local recordings.
    #[doc(hidden)]
    Parts(crate::PaintPartList),
    /// A local panel with a brush, corner radii or a border. Prefer PaintNode::rect.
    Rectangle(Box<crate::RectPaint>),
    /// Indexed triangles. Geometry stays resident when only the material changes.
    Mesh {
        geometry: crate::PaintGeometry,
        material: crate::PaintMaterial,
    },
    /// A group of filled circles sharing one path and tint. Each entry is
    /// [center_x, center_y, radius] in local logical pixels.
    Circles {
        circles: Vec<[f32; 3]>,
        color: Color,
    },
    Fill {
        bounds: CustomItemRect,
        color: Color,
    },
    Polyline {
        points: Vec<[f32; 2]>,
        width: f32,
        color: Color,
    },
    Polygon {
        points: Vec<[f32; 2]>,
        color: Color,
    },
    Image {
        bounds: CustomItemRect,
        image: crate::ImageAsset,
    },
    MonospaceText {
        origin: [f32; 2],
        text: String,
        size: f32,
        color: Color,
    },
    Text {
        origin: [f32; 2],
        text: String,
        size: f32,
        color: Color,
    },
}

/// A native control. Callbacks run on the UI thread. Data and revision are
/// supplied by the XRack component and can be bound reactively. Register a
/// factory to give each element its own Rust state.
pub trait CustomItem {
    /// Opt in to composition, native caret positioning and accessible text.
    fn text_input(&self, _data: CustomItemData<'_>) -> Option<TextClient> {
        None
    }

    /// Prepare data shared by measurement and painting. Calls coalesce per
    /// published input revision. Keep preparation independent of final bounds.
    fn polish(&self, _data: CustomItemData<'_>) {}
    fn polish_mut(&mut self, data: CustomItemData<'_>) {
        self.polish(data);
    }

    /// Called on the UI thread when this mount leaves the observed scene.
    fn release_resources(&self) {}

    /// Refresh external property routes only when a live frame is published.
    #[doc(hidden)]
    fn publish_widget(&self, _node: &Node) {}

    fn measure(&self, _data: CustomItemData<'_>, _available: [f32; 2]) -> [f32; 2] {
        [0.0; 2]
    }

    fn baseline(&self, _data: CustomItemData<'_>, _size: [f32; 2]) -> f32 {
        0.0
    }

    fn arrange(&self, _context: CustomItemContext<'_>, _children: &mut [CustomItemRect]) {}

    fn contains(&self, context: CustomItemContext<'_>, point: [f32; 2]) -> bool {
        context.placement.bounds.contains(point)
    }

    /// Synchronize the mount's local drawing on first use, changes to paint
    /// inputs, or an explicit Paint or Layout update. Unchanged commands persist.
    fn update_paint_node(&self, _context: PaintNodeContext<'_>, _node: &mut PaintNode) {}

    fn event(&self, _context: CustomItemContext<'_>, _event: CustomItemEvent<'_>) -> EventResult {
        EventResult::Reject
    }

    /// Handles input on a factory-created instance.
    fn event_mut(
        &mut self,
        context: CustomItemContext<'_>,
        event: CustomItemEvent<'_>,
    ) -> EventResult {
        self.event(context, event)
    }

    fn changed(&self, _context: CustomItemContext<'_>, _change: CustomItemChange) {}

    /// Handles lifecycle changes on a factory-created instance.
    fn changed_mut(&mut self, context: CustomItemContext<'_>, change: CustomItemChange) {
        self.changed(context, change);
    }

    fn update_effects(
        &self,
        _old: CustomItemData<'_>,
        _new: CustomItemData<'_>,
    ) -> CustomItemUpdate {
        CustomItemUpdate::Layout
    }

    fn role(&self, _data: CustomItemData<'_>) -> CustomItemRole {
        CustomItemRole::Button
    }

    /// Capture a drag before an ancestor scroll container takes over.
    fn reserves_pointer_drag(&self, _data: CustomItemData<'_>) -> bool {
        false
    }

    fn focusable(&self, data: CustomItemData<'_>) -> bool {
        matches!(
            self.role(data),
            CustomItemRole::Button
                | CustomItemRole::CheckBox(_)
                | CustomItemRole::Switch(_)
                | CustomItemRole::Slider(_)
        )
    }
}

struct Instance<T>(RefCell<T>, Option<Box<super::widget::FieldBinding<T>>>);

impl<T> Instance<T> {
    fn read(&self, fields: Option<&crate::RecordValue>) -> Option<std::cell::Ref<'_, T>> {
        if let Some(binding) = &self.1
            && let Some(fields) = fields
            && !binding.is_current(fields)
        {
            let mut item = self.0.try_borrow_mut().ok()?;
            if !binding.sync(&mut item, fields) {
                return None;
            }
        }
        self.0.try_borrow().ok()
    }
}

impl<T: CustomItem> CustomItem for Instance<T> {
    fn text_input(&self, data: CustomItemData<'_>) -> Option<TextClient> {
        self.read(data.inputs)?.text_input(data)
    }

    fn polish(&self, data: CustomItemData<'_>) {
        if self.read(data.inputs).is_none() {
            return;
        }
        if let Ok(mut item) = self.0.try_borrow_mut() {
            item.polish_mut(data);
        }
    }

    fn release_resources(&self) {
        if let Ok(item) = self.0.try_borrow() {
            item.release_resources();
        }
    }

    fn publish_widget(&self, node: &Node) {
        if let Some(ports) = self.1.as_ref().and_then(|binding| binding.ports.as_ref()) {
            if self.read(node.widget_inputs()).is_some() {
                ports.publish(node);
            }
        }
    }

    fn measure(&self, data: CustomItemData<'_>, available: [f32; 2]) -> [f32; 2] {
        self.read(data.inputs)
            .map_or([0.0; 2], |item| item.measure(data, available))
    }

    fn baseline(&self, data: CustomItemData<'_>, size: [f32; 2]) -> f32 {
        self.read(data.inputs)
            .map_or(0.0, |item| item.baseline(data, size))
    }

    fn arrange(&self, context: CustomItemContext<'_>, children: &mut [CustomItemRect]) {
        if let Some(item) = self.read(context.state.inputs) {
            item.arrange(context, children);
        }
    }

    fn contains(&self, context: CustomItemContext<'_>, point: [f32; 2]) -> bool {
        self.read(context.state.inputs)
            .is_some_and(|item| item.contains(context, point))
    }

    fn update_paint_node(&self, context: PaintNodeContext<'_>, node: &mut PaintNode) {
        if let Some(item) = self.read(context.inputs) {
            item.update_paint_node(context, node);
        } else {
            node.retry = true;
        }
    }

    fn event(&self, context: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        let Ok(mut item) = self.0.try_borrow_mut() else {
            return EventResult::Reject;
        };
        if let Some(binding) = &self.1 {
            let inputs = context.state.inputs;
            let mut output = inputs.map(|_| crate::WidgetOutput::default());
            if let (Some(inputs), Some(output)) = (inputs, &mut output) {
                if !binding.begin_mutation(&mut item, inputs) {
                    return EventResult::Reject;
                }
                (binding.listen)(&item, output);
            }
            let transaction = binding.ports.as_ref().map(|ports| ports.begin());
            let result = item.event_mut(context, event);
            if result == EventResult::Accept
                && let (Some(inputs), Some(output)) = (inputs, &mut output)
            {
                (binding.write)(&item, inputs, output);
            }
            drop(item);
            if let Some(transaction) = transaction
                && !transaction.finish(result == EventResult::Accept, context)
            {
                return EventResult::Reject;
            }
            if result == EventResult::Accept
                && let Some(output) = output
            {
                output.publish(context);
            }
            result
        } else {
            item.event_mut(context, event)
        }
    }

    fn changed(&self, context: CustomItemContext<'_>, change: CustomItemChange) {
        if let Ok(mut item) = self.0.try_borrow_mut() {
            if let Some(binding) = &self.1
                && let Some(inputs) = context.state.inputs
                && !binding.begin_mutation(&mut item, inputs)
            {
                return;
            }
            item.changed_mut(context, change);
        }
    }

    fn update_effects(&self, old: CustomItemData<'_>, new: CustomItemData<'_>) -> CustomItemUpdate {
        self.read(new.inputs)
            .map_or(CustomItemUpdate::Layout, |item| {
                item.update_effects(old, new)
            })
    }

    fn role(&self, data: CustomItemData<'_>) -> CustomItemRole {
        self.read(data.inputs)
            .map_or(CustomItemRole::default(), |item| item.role(data))
    }

    fn reserves_pointer_drag(&self, data: CustomItemData<'_>) -> bool {
        self.read(data.inputs)
            .is_some_and(|item| item.reserves_pointer_drag(data))
    }

    fn focusable(&self, data: CustomItemData<'_>) -> bool {
        self.read(data.inputs)
            .is_some_and(|item| item.focusable(data))
    }
}

enum RegisteredItem {
    Shared(Rc<dyn CustomItem>),
    Factory {
        create: Box<dyn Fn() -> Rc<dyn CustomItem>>,
        fields: Option<&'static [&'static str]>,
    },
}

thread_local! {
    static ITEMS: RefCell<BTreeMap<String, Weak<RegisteredItem>>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// Keeps a type registered on the current UI thread.
#[must_use]
pub struct CustomItemRegistration {
    name: String,
    definition: Rc<RegisteredItem>,
}

impl Drop for CustomItemRegistration {
    fn drop(&mut self) {
        let _ = ITEMS.try_with(|items| {
            let mut items = items.borrow_mut();
            if items
                .get(&self.name)
                .is_some_and(|entry| entry.ptr_eq(&Rc::downgrade(&self.definition)))
            {
                items.remove(&self.name);
            }
        });
    }
}

pub fn register_custom_item(
    name: impl Into<String>,
    definition: impl CustomItem + 'static,
) -> Result<CustomItemRegistration, String> {
    register(name.into(), RegisteredItem::Shared(Rc::new(definition)))
}

/// Registers a constructor for a `CustomItem.implementation` name. XRack
/// constructs an instance on first use and keeps it with the element across
/// layout and scene snapshots. Store state in the Rust fields and mutate it
/// from `CustomItem::event_mut` or `CustomItem::changed_mut`.
pub fn register_custom_item_factory<T: CustomItem + 'static>(
    name: impl Into<String>,
    factory: impl Fn() -> T + 'static,
) -> Result<CustomItemRegistration, String> {
    register_factory(name.into(), None, factory)
}

#[doc(hidden)]
pub fn register_typed_item<T: CustomItem + 'static>(
    name: &'static str,
    fields: &'static [&'static str],
    factory: impl Fn() -> T + 'static,
) -> Result<CustomItemRegistration, String> {
    register_factory(name.into(), Some(fields), factory)
}

/// Register a Rust-first item with one native instance per mounted control.
pub fn register_item<T: CustomItem + crate::XRackItem + 'static>(
    factory: impl Fn() -> T + 'static,
) -> Result<CustomItemRegistration, String> {
    register(
        T::IMPLEMENTATION.into(),
        RegisteredItem::Factory {
            create: Box::new(move || {
                let item = factory();
                let binding = super::widget::FieldBinding::new(&item);
                Rc::new(Instance(RefCell::new(item), Some(Box::new(binding))))
            }),
            fields: Some(T::INPUTS),
        },
    )
}

fn register_factory<T: CustomItem + 'static>(
    name: String,
    fields: Option<&'static [&'static str]>,
    factory: impl Fn() -> T + 'static,
) -> Result<CustomItemRegistration, String> {
    register(
        name,
        RegisteredItem::Factory {
            create: Box::new(move || Rc::new(Instance(RefCell::new(factory()), None))),
            fields,
        },
    )
}

fn register(name: String, definition: RegisteredItem) -> Result<CustomItemRegistration, String> {
    if name.trim().is_empty() {
        return Err("a custom item needs a name".into());
    }
    ITEMS.with(|items| {
        let mut items = items.borrow_mut();
        if items.get(&name).and_then(Weak::upgrade).is_some() {
            return Err(format!("custom item {name:?} is already registered"));
        }
        let definition = Rc::new(definition);
        items.insert(name.clone(), Rc::downgrade(&definition));
        Ok(CustomItemRegistration { name, definition })
    })
}

fn registered_item(name: &str) -> Option<Rc<RegisteredItem>> {
    ITEMS.with(|items| items.borrow().get(name).and_then(Weak::upgrade))
}

struct ResolvedItem {
    name: String,
    registration: Weak<RegisteredItem>,
    item: Rc<dyn CustomItem>,
}

pub(super) struct Polished {
    item: Weak<dyn CustomItem>,
    data: String,
    revision: i64,
    updates: [i64; 2],
    fields: Option<crate::RecordValue>,
}

#[derive(Default)]
pub(super) struct CustomItemInstances {
    pub(super) polished: RefCell<Option<Polished>>,
    pub(super) paint: super::paint_node::PaintSlot,
    items: RefCell<Vec<ResolvedItem>>,
    constructing: RefCell<()>,
}

/// A window backing may outlive a component or a UI-thread registration.
#[doc(hidden)]
pub struct CustomPaintLifetime {
    mount: Weak<()>,
    registration: Weak<RegisteredItem>,
}

impl CustomPaintLifetime {
    pub fn alive(&self) -> bool {
        self.mount.strong_count() != 0 && self.registration.strong_count() != 0
    }
}

impl CustomItemInstances {
    fn resolve(&self, name: &str) -> Option<Rc<dyn CustomItem>> {
        if let Some(cached) = self
            .items
            .borrow()
            .iter()
            .find(|cached| cached.name == name && cached.registration.strong_count() != 0)
        {
            return Some(cached.item.clone());
        }
        let _constructing = self.constructing.try_borrow_mut().ok()?;
        // Drop expired instances outside the borrow. Their destructors and the
        // factory itself may call back into XRack.
        // Shared definitions do not populate the per-mount instance list.
        // Skip the mutable borrow and extraction for this common case.
        if !self.items.borrow().is_empty() {
            let expired: Vec<_> = self
                .items
                .borrow_mut()
                .extract_if(.., |cached| cached.registration.strong_count() == 0)
                .collect();
            drop(expired);
        }
        let registration = registered_item(name)?;
        let item = match registration.as_ref() {
            RegisteredItem::Shared(item) => return Some(item.clone()),
            RegisteredItem::Factory { create, .. } => create(),
        };
        self.items.borrow_mut().push(ResolvedItem {
            name: name.to_owned(),
            registration: Rc::downgrade(&registration),
            item: item.clone(),
        });
        Some(item)
    }
}

impl Node {
    /// Run pending preparation before the first consumer, including a paint
    /// on a frame where the layout was reused.
    #[doc(hidden)]
    pub fn polish_custom_item(&self, item: &Rc<dyn CustomItem>) {
        let data = self.custom_item_data();
        if let Some(handle) = self.geometry_handle() {
            let slot = &handle.custom_item_instances().polished;
            let updates = self.paint_updates();
            let owner = Rc::downgrade(item);
            if slot.borrow().as_ref().is_some_and(|old| {
                old.item.ptr_eq(&owner)
                    && old.updates == updates
                    && old.revision == data.revision
                    && old.data == data.data
                    && old.fields.as_ref() == data.inputs
            }) {
                return;
            }
            slot.replace(Some(Polished {
                item: owner,
                data: data.data.to_owned(),
                revision: data.revision,
                updates,
                fields: data.inputs.cloned(),
            }));
        }
        item.polish(data);
    }

    #[doc(hidden)]
    pub fn custom_paint_lifetime(&self) -> Option<CustomPaintLifetime> {
        let handle = self.geometry_handle()?;
        let registration = registered_item(self.text(crate::PropertyId::IMPLEMENTATION)?)?;
        Some(CustomPaintLifetime {
            mount: handle.custom_item_instances().paint.lifetime(),
            registration: Rc::downgrade(&registration),
        })
    }

    #[doc(hidden)]
    pub fn custom_item(&self) -> Option<Rc<dyn CustomItem>> {
        if self.kind != ItemKind::CustomItem {
            return None;
        }
        let name = self.text(crate::PropertyId::IMPLEMENTATION)?;
        if let Some(handle) = self.geometry_handle() {
            return handle.custom_item_instances().resolve(name);
        }
        match registered_item(name)?.as_ref() {
            RegisteredItem::Shared(item) => Some(item.clone()),
            RegisteredItem::Factory { .. } => None,
        }
    }

    /// Only SDK factories opt into reactive reads of exported fields.
    #[doc(hidden)]
    pub fn widget_fields(&self) -> Option<&'static [&'static str]> {
        if self.kind != ItemKind::CustomItem {
            return None;
        }
        match registered_item(self.text(crate::PropertyId::IMPLEMENTATION)?)?.as_ref() {
            RegisteredItem::Factory { fields, .. } => *fields,
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn custom_item_data(&self) -> CustomItemData<'_> {
        CustomItemData {
            id: self
                .geometry_target()
                .map(|target| CustomItemId(target.identity())),
            data: self.text(crate::PropertyId::DATA).unwrap_or_default(),
            revision: self.int(crate::PropertyId::REVISION).unwrap_or_default(),
            inputs: self.widget_inputs(),
        }
    }

    /// Resolve the instance attached to this scene, including factory items.
    #[doc(hidden)]
    pub fn custom_role(&self) -> Option<CustomItemRole> {
        if self.kind != ItemKind::CustomItem {
            return None;
        }
        Some(self.custom_item()?.role(self.custom_item_data()))
    }

    #[doc(hidden)]
    pub fn custom_range(&self) -> Option<SliderRange> {
        match self.custom_role()? {
            CustomItemRole::Slider(range) => Some(range),
            _ => None,
        }
    }

    pub fn text_client(&self) -> Option<TextClient> {
        if self.kind != ItemKind::CustomItem {
            return None;
        }
        let client = self.custom_item()?.text_input(self.custom_item_data())?;
        let c = client.caret;
        (client.text.is_char_boundary(client.anchor)
            && client.text.is_char_boundary(client.focus)
            && [c.x, c.y, c.width, c.height]
                .into_iter()
                .all(f32::is_finite)
            && c.width >= 0.
            && c.height >= 0.)
            .then_some(client)
    }

    /// Apply a platform snapshot only after the platform session has matched.
    pub fn apply_text_snapshot(&self, text: &str, selection: std::ops::Range<usize>) -> bool {
        let Some(client) = self.text_client() else {
            return false;
        };
        if !text.is_char_boundary(selection.start)
            || !text.is_char_boundary(selection.end)
            || client.read_only
        {
            return false;
        }
        if text != client.text.as_ref()
            && !self.send_text_event(TextClientEvent::Replace {
                start: 0,
                end: client.text.len(),
                text,
            })
        {
            return false;
        }
        if client.composing {
            self.send_text_event(TextClientEvent::Cancel);
        }
        self.send_text_event(TextClientEvent::Select {
            anchor: selection.start,
            focus: selection.end,
        })
    }

    pub fn send_text_event(&self, event: TextClientEvent<'_>) -> bool {
        let Some(client) = self.text_client() else {
            return false;
        };
        let Some(handle) = self.geometry_handle() else {
            return false;
        };
        let placement = handle.custom_item_placement();
        if self.mounted_item().is_some_and(|m| !m.is_live())
            || (!matches!(event, TextClientEvent::Cancel)
                && (!placement.visible || !placement.enabled))
        {
            return false;
        }
        let valid = match event {
            TextClientEvent::Cancel => true,
            TextClientEvent::Select { anchor, focus } => {
                client.text.is_char_boundary(anchor) && client.text.is_char_boundary(focus)
            }
            TextClientEvent::Replace { start, end, .. } => {
                !client.read_only && start <= end && client.text.get(start..end).is_some()
            }
            TextClientEvent::Preedit { text, cursor } => {
                !client.read_only
                    && cursor
                        .is_none_or(|(a, b)| text.is_char_boundary(a) && text.is_char_boundary(b))
            }
            TextClientEvent::Commit(_) => !client.read_only,
        };
        valid && self.custom_item_event(CustomItemEvent::Text(event)) == EventResult::Accept
    }

    pub(crate) fn custom_item_event(&self, event: CustomItemEvent<'_>) -> EventResult {
        let Some(item) = self.custom_item() else {
            return EventResult::Reject;
        };
        let placement = self
            .geometry_handle()
            .map_or_else(CustomItemPlacement::default, |handle| {
                handle.custom_item_placement()
            });
        item.event(CustomItemContext::for_node(self, placement), event)
    }
}
