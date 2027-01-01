use super::{Bindings, Content, Element, View, Window, component_view::Route, events::Listeners};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use xrack_runtime::scene3d::{SceneAssets, TextureAsset3D};
use xrack_runtime::{
    ChangeSignal, FocusHandle, ItemKind, ItemMounts, KeyPhase, MountedItemId, Node, PointerHandle,
    PointerHitTest, Property, TimerConfig, TimerSlot, Value, WindowRegistrations,
    scene3d::PhysicsEventData,
};

/// Only window kinds can be passed as the root of an application.
pub trait WindowRoot: Into<Element> {}
impl WindowRoot for Window {}
impl WindowRoot for super::ApplicationWindow {}

/// Build a native window. Reads of State or runtime properties during the
/// view function invalidate the cached snapshot when those values change.
pub fn app<W: WindowRoot>(view: impl Fn() -> W + 'static) -> App {
    App::new(move || view().into())
}

pub struct App {
    view: Box<dyn Fn() -> Element>,
    scene: Property<Node>,
    assets: SceneAssets,
    assets_changed: ChangeSignal,
    root: Scope,
    slots: RefCell<HashMap<MountedItemId, Rc<Mount>>>,
    pub(super) routes: RefCell<HashMap<MountedItemId, Route>>,
}

#[derive(Hash, PartialEq, Eq)]
struct Identity {
    parent: Option<MountedItemId>,
    kind: ItemKind,
    id: Option<std::sync::Arc<str>>,
    occurrence: usize,
}

#[derive(Default)]
pub(super) struct Mount {
    custom: std::cell::OnceCell<xrack_runtime::GeometryHandle>,
    items: ItemMounts,
    pub(super) focus: FocusHandle,
    pointer: std::cell::OnceCell<PointerHandle>,
    viewport: std::cell::OnceCell<xrack_runtime::ViewportHandle>,
    combo: std::cell::OnceCell<xrack_runtime::ComboPopupHandle>,
    pressed: std::cell::OnceCell<xrack_runtime::ButtonPressHandle>,
    hover: std::cell::OnceCell<xrack_runtime::HoverHandle>,
    swipe: std::cell::OnceCell<xrack_runtime::SwipeHandle>,
    scale_rotate: std::cell::OnceCell<xrack_runtime::ScaleRotateHandle>,
    pub listeners: RefCell<Rc<Listeners>>,
    rows: RefCell<Option<xrack_runtime::VecModel<String>>>,
    timer: std::cell::OnceCell<Box<Clock>>,
}

struct Clock {
    slot: TimerSlot,
    finished: ChangeSignal,
    config: Cell<Option<TimerConfig>>,
    completed: Cell<Option<TimerConfig>>,
}

impl Mount {
    pub fn emit(&self, event: &str, args: &[Value]) -> bool {
        let listener = self.listeners.borrow().handlers.get(event).cloned();
        listener.is_some_and(|f| f(args))
    }
    pub fn write(&self, property: &str, value: Value) -> bool {
        let writer = self.listeners.borrow().writers.get(property).cloned();
        writer.is_some_and(|write| write(value))
    }
    pub fn has(&self, event: &str) -> bool {
        self.listeners.borrow().handlers.contains_key(event)
    }

    fn clock(&self, kind: ItemKind) -> &Clock {
        self.timer.get_or_init(|| {
            Box::new(Clock {
                slot: if kind == ItemKind::Timer {
                    TimerSlot::default()
                } else {
                    TimerSlot::frame()
                },
                finished: ChangeSignal::default(),
                completed: Cell::default(),
                config: Cell::default(),
            })
        })
    }

    fn register(self: &Rc<Self>, node: &Node, window: &mut WindowRegistrations) {
        let kind = node.kind;
        let running = node.boolean("running", false);
        let config = match kind {
            ItemKind::GameClock => running.then(|| {
                TimerConfig::scaled_fixed_step(
                    node.int("steps-per-second")
                        .unwrap_or(TimerConfig::DEFAULT_GAME_RATE),
                    node.int("max-steps-per-frame")
                        .unwrap_or(TimerConfig::DEFAULT_GAME_MAX_STEPS),
                    node.number("time-scale")
                        .unwrap_or(TimerConfig::DEFAULT_GAME_TIME_SCALE),
                )
                .with_initial_tick(node.int("initial-tick").unwrap_or(0))
            }),
            ItemKind::FrameAnimation => running.then(TimerConfig::frame),
            ItemKind::Timer => TimerConfig::read(
                || running,
                || node.int("interval").unwrap_or(1000),
                || node.boolean("repeat", false),
                || node.boolean("triggered-on-start", false),
            ),
            _ => return,
        };
        // A declarative running(true) on a one-shot timer is an initial
        // request. Rebuilding an unrelated part of the window must not restart it.
        let clock = self.clock(kind);
        if config != clock.completed.get() {
            clock.completed.set(None);
        } else if config.is_some() {
            return;
        }
        clock.config.set(config);
        let Some(config) = config else {
            return;
        };
        // Completion must retire a cached running(true) registration even
        // when the callback only changes state in a different view.
        clock.finished.track();
        let weak = Rc::downgrade(self);
        window.timers.push(clock.slot.register(config, move |tick| {
            let Some(owner) = weak.upgrade() else {
                return false;
            };
            let Some(timer) = owner.timer.get() else {
                return false;
            };
            timer.slot.deliver(
                &tick,
                || timer.config.get(),
                || {
                    timer.completed.set(Some(config));
                    timer.config.set(None);
                    timer.finished.notify();
                    owner.write("running", Value::Bool(false));
                },
                || {
                    if let Some(frame) = tick.frame {
                        let name = if kind == ItemKind::GameClock {
                            "step"
                        } else {
                            "triggered"
                        };
                        owner.emit(
                            name,
                            &[
                                frame.frame_time.into(),
                                frame.elapsed_time.into(),
                                frame.current_frame.into(),
                            ],
                        );
                    } else {
                        owner.emit("triggered", &[]);
                    }
                },
            )
        }));
    }

    fn project_list(self: &Rc<Self>, node: &mut Node) {
        use xrack_runtime::{
            ListMetrics, ListModel, ListRowLocator, ListRowRenderer, standard_list_rows,
        };
        if let Some(xrack_runtime::PropertyValue::StringModel(rows)) = node.remove_input("model") {
            let rows = Rc::unwrap_or_clone(rows);
            node.list_view_mut().metrics = Some(ListMetrics {
                row_count: rows.row_count(),
                first_row: 0,
            });
            node.set_model_stamp(Some(ListModel::structure_stamp(&rows)));
            node.set_row_locator(Some(ListRowLocator::new(Rc::new(rows.clone()))));
            self.rows.replace(Some(rows));
        } else {
            self.rows.take();
            node.list_view_mut().metrics = Some(ListMetrics::default());
        }
        if node.list_row_renderer().is_none() {
            let weak = Rc::downgrade(self);
            node.set_list_row_renderer(ListRowRenderer::with_columns_and_stamp(
                move |range, _, stamp| {
                    let Some(owner) = weak.upgrade() else {
                        return vec![];
                    };
                    let rows = owner.rows.borrow();
                    let Some(rows) = rows.as_ref() else {
                        return vec![];
                    };
                    if stamp.is_some_and(|stamp| stamp != ListModel::structure_stamp(rows)) {
                        return vec![];
                    }
                    standard_list_rows(rows, range, |text| text)
                },
            ));
        }
    }

    fn install(self: &Rc<Self>, node: &mut Node, focusable: bool) {
        node.set_item_mount(&self.items, "self");
        if node.kind == ItemKind::CustomItem && node.geometry_handle().is_none() {
            node.set_geometry_handle(self.custom.get_or_init(Default::default));
        }
        if focusable {
            node.set_focus_handle(&self.focus);
        }
        node.set_press_and_hold_handler(self.has("press-and-hold"));
        node.set_scroll_event_handler(self.has("scroll-event") || self.has("wheel"));
        if matches!(node.kind, ItemKind::FocusScope | ItemKind::CustomItem) {
            for phase in KeyPhase::ALL {
                if self.has(phase.handler()) {
                    node.add_key_handlers(phase.mask());
                }
            }
        }
        if matches!(
            node.kind,
            ItemKind::TouchArea | ItemKind::HoverHandler | ItemKind::CustomItem
        ) {
            node.set_pointer_handle(Some(self.pointer.get_or_init(Default::default).clone()));
            if self.has("hit-test") {
                let weak = Rc::downgrade(self);
                node.set_pointer_hit_test(PointerHitTest::new(move |p| {
                    weak.upgrade()
                        .is_some_and(|m| m.emit("hit-test", &[p.into()]))
                }));
            }
        }
        match node.kind {
            ItemKind::ComboBox => {
                node.set_combo_popup_handle(Some(self.combo.get_or_init(Default::default).clone()))
            }
            ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton => node
                .set_button_press_handle(Some(self.pressed.get_or_init(Default::default).clone())),
            ItemKind::HoverHandler => {
                node.set_hover_handle(Some(self.hover.get_or_init(Default::default).clone()))
            }
            ItemKind::SwipeGestureHandler => {
                node.set_swipe_handle(Some(self.swipe.get_or_init(Default::default).clone()))
            }
            ItemKind::ScaleRotateGestureHandler => node.set_scale_rotate_handle(Some(
                self.scale_rotate.get_or_init(Default::default).clone(),
            )),
            _ => {}
        }
        if node.kind == ItemKind::Area2D {
            let weak = Rc::downgrade(self);
            let names = ["area-entered", "area-exited", "area-crossed"]
                .into_iter()
                .filter(|name| self.has(name))
                .collect::<Vec<_>>();
            if names.is_empty() {
                return;
            }
            node.listen_for_area_2d_events(&names, move |signal, tag, handle, fraction| {
                if let Some(m) = weak.upgrade() {
                    let args = [tag.to_owned().into(), handle.into(), fraction.into()];
                    m.emit(
                        signal.name(),
                        &args[..if signal.name() == "area-crossed" {
                            3
                        } else {
                            2
                        }],
                    );
                }
            });
        }
        if matches!(
            node.kind,
            ItemKind::RigidBody3D | ItemKind::CharacterController3D | ItemKind::Trigger3D
        ) {
            let weak = Rc::downgrade(self);
            let names = node
                .kind
                .declaration()
                .events
                .iter()
                .map(|event| event.name)
                .filter(|name| self.has(name))
                .collect::<Vec<_>>();
            if names.is_empty() {
                return;
            }
            node.listen_for_physics_reports(&names, move |name, other, data| {
                if let Some(m) = weak.upgrade() {
                    match data {
                        PhysicsEventData::None => m.emit(name, &[other.into()]),
                        PhysicsEventData::BodyContacts(contacts) => m.emit(
                            name,
                            &[other.into(), Value::PhysicsContact3DList(contacts.into())],
                        ),
                        PhysicsEventData::ShapeHit(hit) => m.emit(
                            name,
                            &[
                                other.into(),
                                hit.position.into(),
                                hit.impulse.into(),
                                hit.normal.into(),
                            ],
                        ),
                    };
                }
            });
        }
    }
}

// Resolve all targets before inserting content. The IDs inside a caller's
// slot must not shadow a different slot in the template.
fn slot_path(node: &Node, name: &str, path: &mut Vec<usize>) -> bool {
    if name.is_empty() {
        return true;
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        if child.element_id() == Some(name) || slot_path(child, name, path) {
            return true;
        }
        path.pop();
    }
    false
}

mod scope;
use scope::{Branch, Patch, Scope};

#[derive(Default)]
struct Mounted {
    mounts: HashMap<Identity, Rc<Mount>>,
    branches: HashMap<Identity, Rc<Branch>>,
    slots: Vec<MountedItemId>,
    routes: Vec<(MountedItemId, Route)>,
}

struct Frame<'a> {
    app: &'a App,
    old: Mounted,
    next: Mounted,
    path: Vec<usize>,
    patches: Vec<Patch>,
    window: WindowRegistrations,
}

fn is_clock(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::GameClock | ItemKind::FrameAnimation | ItemKind::Timer
    )
}

impl Frame<'_> {
    fn append_children(
        &mut self,
        node: &mut Node,
        id: Option<MountedItemId>,
        children: Vec<Element>,
    ) {
        let mut counts = HashMap::new();
        for (index, child) in children.into_iter().enumerate() {
            let order = if let Some(name) = child.node.shared_element_id() {
                let n = counts.entry((child.node.kind, name)).or_insert(0);
                *n += 1;
                *n - 1
            } else {
                index
            };
            self.path.push(node.children.len());
            let rendered = self.build(child, id, order);
            self.path.pop();
            if !is_clock(rendered.kind) {
                node.push_child(rendered);
            }
        }
    }

    fn build(
        &mut self,
        element: Element,
        parent: Option<MountedItemId>,
        occurrence: usize,
    ) -> Node {
        let Element {
            mut node,
            focusable,
            viewport,
            listeners,
            bindings,
            children,
            content,
        } = element;
        let start = self.patches.len();
        let timers = self.window.timers.len();
        if let Some(content) = content {
            let content = match *content {
                Content::View(view) => {
                    self.place_view(view, parent, occurrence);
                    // This private slot is replaced before the scene is published.
                    return node;
                }
                Content::Component(component) => component,
            };
            // AOT already owns the item mounts and registrations for this subtree.
            // Preserve them, including the identities used for stale input checks.
            let root = node.mounted_item().map(|m| m.id());
            if let Some(id) = root {
                self.app
                    .routes
                    .borrow_mut()
                    .insert(id, content.route.clone());
                self.next.routes.push((id, content.route));
            }
            let placements = content
                .slots
                .into_iter()
                .filter_map(|(name, children)| {
                    let mut path = Vec::new();
                    slot_path(&node, name, &mut path).then_some((path, children))
                })
                .collect::<Vec<_>>();
            for (path, children) in placements {
                // Only mutate the branch containing the slot. Other AOT nodes
                // may be shared with cached geometry or earlier frames.
                let Some(target) = path
                    .iter()
                    .try_fold(&mut node, |target, &index| target.child_at_mut(index))
                else {
                    continue;
                };
                let owner = target.mounted_item().map(|m| m.id()).or(root);
                let depth = self.path.len();
                self.path.extend(path);
                self.append_children(target, owner, children);
                self.path.truncate(depth);
            }
            if !bindings.is_empty() {
                return self.defer_node(node, bindings, scope::Projection::Plain, start, timers);
            }
            return node;
        }
        // Native views provide no static size proof. Do not promote an embedded
        // component's plan: its backend owns that subtree and its registrations.
        node.apply_update_plan(xrack_runtime::UpdatePlan::NATIVE);
        let key = Identity {
            parent,
            kind: node.kind,
            id: node.shared_element_id(),
            occurrence,
        };
        let supplied = node.focus_handle();
        let mount = self
            .old
            .mounts
            .remove(&key)
            .filter(|m| supplied.as_ref().is_none_or(|handle| handle == &m.focus))
            .unwrap_or_else(|| {
                Rc::new(Mount {
                    focus: supplied.unwrap_or_default(),
                    ..Default::default()
                })
            });
        mount.listeners.replace(Rc::new(listeners));
        mount.install(&mut node, focusable);
        if viewport {
            let handle = mount.viewport.get_or_init(|| {
                use xrack_runtime::ViewportHandle;
                if matches!(
                    node.kind,
                    ItemKind::Flickable | ItemKind::Tumbler | ItemKind::PathView
                ) {
                    ViewportHandle::for_flickable(true)
                } else {
                    ViewportHandle::with_scroll_notifications()
                }
            });
            node.set_viewport_handle(handle);
        }
        let projection = scope::Projection::native(node.kind, &mount);
        let id = node.mounted_item().map(|m| m.id());
        if let Some(id) = id {
            self.app.slots.borrow_mut().insert(id, mount.clone());
            self.next.slots.push(id);
        }
        self.next.mounts.insert(key, mount);
        self.append_children(&mut node, id, children);
        if node.kind == ItemKind::RangeSlider {
            node.add_range_thumbs();
        }
        if !bindings.is_empty()
            || node.kind == ItemKind::CustomItem
            || (node.kind == ItemKind::SceneView3D && self.patches.len() != start)
        {
            return self.defer_node(node, bindings, projection, start, timers);
        }
        projection.apply(self.app, &mut node, &mut self.window);
        node
    }
}

impl App {
    fn prepare_spatial(&self, node: &mut Node) {
        if !xrack_runtime::scene3d::ENABLED {
            return;
        }
        self.assets_changed.track();
        let environment = |key: &str| self.assets.environments.get(key).cloned();
        let texture = |key: &str| self.assets.textures.get(key).cloned();
        for name in ["environment", "skybox-source"] {
            if let Some(key) = node.text(name) {
                let probe = environment(key);
                node.write_input(name, xrack_runtime::PropertyValue::SceneEnvironment(probe));
            }
        }
        if let Some(key) = node.text("skybox-texture") {
            let sky = texture(key).and_then(TextureAsset3D::into_cubemap);
            node.write_input(
                "skybox-texture",
                xrack_runtime::PropertyValue::SceneCubemap(sky),
            );
        }
        node.apply_scene_environment_settings(environment, texture);
        node.prepare_spatial_view(
            false,
            |key| self.assets.meshes.get(key).cloned(),
            (environment, texture),
        );
    }

    pub(super) fn new(view: impl Fn() -> Element + 'static) -> Self {
        Self {
            view: Box::new(view),
            assets: SceneAssets::default(),
            assets_changed: ChangeSignal::default(),
            scene: Property::default(),
            root: Scope::default(),
            slots: RefCell::default(),
            routes: RefCell::default(),
        }
    }
    /// Supply named meshes, environments and textures for SceneView3D.
    pub fn with_scene_assets(mut self, assets: SceneAssets) -> Self {
        self.assets = assets;
        self.assets_changed.notify();
        self
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn run(self) -> Result<(), String> {
        crate::run(self)
    }
    pub(super) fn current(&self) -> Rc<Node> {
        self.scene.get_shared(|| {
            let (mut node, window) = self.root.render(self, None, &self.view);
            node.set_window_registrations(window);
            node
        })
    }
    pub(super) fn mount(&self, node: &Node) -> Option<Rc<Mount>> {
        self.slots.borrow().get(&node.mounted_item()?.id()).cloned()
    }
    pub(super) fn dirty(&self) -> bool {
        self.scene.is_dirty()
    }
}
