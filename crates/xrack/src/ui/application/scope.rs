//! A scope has two existing runtime bindings. The local binding observes the
//! Rust builder. Its caller observes the resolved children, so a leaf update
//! invalidates composition along its path without running ancestor builders.
use super::{
    App, Bindings, Element, Frame, Identity, ItemKind, Mount, Mounted, MountedItemId, Node,
    Property, Rc, RefCell, View, WindowRegistrations, is_clock,
};

#[derive(Default)]
pub(super) struct Scope {
    local: Property<Rc<Template>>,
    mounted: RefCell<Mounted>,
}

pub(super) struct Branch {
    view: View,
    scope: Scope,
    output: Property<(Node, WindowRegistrations)>,
}

// Keep the most recent placements in the existing COW tree. Never hand
// out a mutable reference to a previously published snapshot.
struct Template {
    root: RefCell<Node>,
    window: WindowRegistrations,
    patches: Vec<Patch>,
}

pub(super) struct Patch {
    path: Vec<usize>,
    timers_before: usize,
    source: Source,
}

enum Source {
    View {
        parent: Option<MountedItemId>,
        branch: Rc<Branch>,
    },
    Node(Box<BoundNode>),
}

// A projection may consume authored properties or children. Retain those
// inputs separately from the published result, just as for static 3D views.
pub(super) enum Projection {
    Custom,
    Plain,
    Spatial,
    List(Rc<Mount>),
    Wheel,
    Time,
    StyledEditor,
    Clock(Rc<Mount>),
}

impl Projection {
    pub(super) fn native(kind: ItemKind, mount: &Rc<Mount>) -> Self {
        match kind {
            ItemKind::SceneView3D => Self::Spatial,
            ItemKind::CustomItem => Self::Custom,
            ItemKind::StandardListView => Self::List(mount.clone()),
            ItemKind::TimePicker => Self::Time,
            kind if xrack_runtime::is_multiline_text_input(kind)
                && mount
                    .listeners
                    .borrow()
                    .writers
                    .contains_key("styled-content") =>
            {
                Self::StyledEditor
            }
            kind if kind.behavior() == xrack_runtime::ControlBehavior::WheelSelection => {
                Self::Wheel
            }
            kind if is_clock(kind) => {
                // TimerQueue breaks deadline ties by slot ID. Allocate the
                // slot in mount order, even for deferred registrations.
                mount.clock(kind);
                Self::Clock(mount.clone())
            }
            _ => Self::Plain,
        }
    }

    pub(super) fn apply(&self, app: &App, node: &mut Node, window: &mut WindowRegistrations) {
        match self {
            Self::Plain => {}
            Self::Custom => node.observe_custom_item_updates(),
            Self::Spatial => app.prepare_spatial(node),
            Self::Clock(mount) => mount.register(node, window),
            Self::List(mount) => mount.project_list(node),
            Self::Time => {
                let time = node.time("time").unwrap_or_default();
                xrack_runtime::TimePickerOptions::from_node(node).populate(node, time);
            }
            Self::StyledEditor => {
                if let Some(text) = node.styled_text("styled-content").cloned() {
                    node.set_editable_styled_text(text);
                }
            }
            Self::Wheel => {
                if let Some(xrack_runtime::PropertyValue::StringModel(items)) =
                    node.remove_input("model")
                {
                    node.set_tumbler_items(xrack_runtime::TumblerItems::new(Rc::unwrap_or_clone(
                        items,
                    )));
                }
            }
        }
    }
}

struct BoundNode {
    authored: Template,
    bindings: Bindings,
    projection: Projection,
    output: Property<(Node, WindowRegistrations)>,
}

impl BoundNode {
    fn resolve(&self, app: &App) -> (Node, WindowRegistrations) {
        let sole_source =
            self.authored.patches.is_empty() && matches!(self.projection, Projection::Plain);
        self.bindings
            .apply(&mut self.authored.root.borrow_mut(), sole_source);
        let (mut node, mut window) = self.authored.compose(app);
        self.projection.apply(app, &mut node, &mut window);
        (node, window)
    }
}

impl Source {
    fn resolve(&self, app: &App) -> Rc<(Node, WindowRegistrations)> {
        match self {
            Self::View { branch, parent } => branch
                .output
                .get_shared(|| branch.scope.render(app, *parent, &*branch.view.render)),
            Self::Node(bound) => bound.output.get_shared(|| bound.resolve(app)),
        }
    }
}

impl Mounted {
    // Remove only our own entries. A moved AOT component may already have
    // installed a new route in a different scope.
    fn detach(&mut self, app: &App) {
        let mut slots = app.slots.borrow_mut();
        for id in self.slots.drain(..) {
            slots.remove(&id);
        }
        let mut routes = app.routes.borrow_mut();
        for (id, old) in self.routes.drain(..) {
            if routes
                .get(&id)
                .is_some_and(|current| Rc::ptr_eq(current, &old))
            {
                routes.remove(&id);
            }
        }
    }

    fn retire(&mut self, app: &App) {
        self.detach(app);
        for (_, child) in self.branches.drain() {
            child.scope.mounted.borrow_mut().retire(app);
        }
    }
}

impl Frame<'_> {
    pub(super) fn place_view(
        &mut self,
        view: View,
        parent: Option<MountedItemId>,
        occurrence: usize,
    ) {
        let key = Identity {
            parent,
            kind: ItemKind::Empty,
            id: view.key.clone(),
            occurrence,
        };
        let previous = self.old.branches.remove(&key);
        let branch = match previous {
            Some(branch) if Rc::ptr_eq(&branch.view.render, &view.render) => branch,
            previous => {
                // An inline builder may capture new values. Reconcile the
                // previous mounts, but never return its old binding result.
                let mounted = previous
                    .map(|child| child.scope.mounted.take())
                    .unwrap_or_default();
                Rc::new(Branch {
                    view,
                    scope: Scope {
                        mounted: RefCell::new(mounted),
                        ..Scope::default()
                    },
                    output: Property::default(),
                })
            }
        };
        self.next.branches.insert(key, branch.clone());
        self.patches.push(Patch {
            path: self.path.clone(),
            source: Source::View { parent, branch },
            timers_before: self.window.timers.len(),
        });
    }

    pub(super) fn defer_node(
        &mut self,
        node: Node,
        bindings: Bindings,
        projection: Projection,
        start: usize,
        timers_before: usize,
    ) -> Node {
        let mut patches = self.patches.split_off(start);
        for patch in &mut patches {
            patch.path.drain(..self.path.len());
            patch.timers_before -= timers_before;
        }
        let window = WindowRegistrations {
            timers: self.window.timers.split_off(timers_before),
            ..Default::default()
        };
        self.patches.push(Patch {
            path: self.path.clone(),
            timers_before,
            source: Source::Node(Box::new(BoundNode {
                bindings,
                projection,
                authored: Template {
                    root: RefCell::new(node),
                    window,
                    patches,
                },
                output: Property::default(),
            })),
        });
        Node::new(ItemKind::Empty, None)
    }
}

impl Scope {
    pub(super) fn render(
        &self,
        app: &App,
        parent: Option<MountedItemId>,
        render: &dyn Fn() -> Element,
    ) -> (Node, WindowRegistrations) {
        let template = self.local.get(|| {
            let element = render();
            let mut old = self.mounted.take();
            old.detach(app);
            let mut frame = Frame {
                app,
                old,
                next: Mounted::default(),
                path: Vec::new(),
                patches: Vec::new(),
                window: WindowRegistrations::default(),
            };
            let root = frame.build(element, parent, 0);
            // Branches still in old have disappeared. Release their mounts
            // and reactive reads even if the host keeps an earlier frame.
            frame.old.retire(app);
            self.mounted.replace(frame.next);
            Rc::new(Template {
                root: RefCell::new(root),
                window: frame.window,
                patches: frame.patches,
            })
        });
        template.compose(app)
    }
}

fn at_mut<'a>(node: &'a mut Node, path: &[usize]) -> &'a mut Node {
    // Paths index the template's stored children, not logical table columns.
    path.iter()
        .fold(node, |node, &index| &mut node.children_mut()[index])
}

impl Template {
    fn compose(&self, app: &App) -> (Node, WindowRegistrations) {
        let mut root = self.root.borrow_mut();
        let mut window = self.window.clone();
        let mut inserted = 0;
        let mut hidden = Vec::new();
        for patch in &self.patches {
            let output = patch.source.resolve(app);
            let (child, registrations) = &*output;
            if !registrations.timers.is_empty() {
                let index = patch.timers_before + inserted;
                window
                    .timers
                    .splice(index..index, registrations.timers.iter().cloned());
                inserted += registrations.timers.len();
            }

            let previous = patch
                .path
                .iter()
                .fold(&*root, |node, &index| &node.children[index]);
            if !child.shares_storage_with(previous) {
                *at_mut(&mut root, &patch.path) = child.clone();
            }
            if is_clock(child.kind)
                && let Some(position) = patch.path.split_last()
            {
                hidden.push(position);
            }
        }
        // Logical placement paths must remain stable even if a child switches
        // between a clock and a visual widget. Only filter the published tree.
        let mut scene = root.clone();
        for (&index, path) in hidden.into_iter().rev() {
            at_mut(&mut scene, path).remove_child(index);
        }
        (scene, window)
    }
}
