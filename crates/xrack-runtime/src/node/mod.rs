//! Renderer-independent scene snapshots. Cloning shares immutable data.
//! A write detaches the edited path and only the metadata groups it touches.
use crate::*;

mod bindings;
mod cache;
mod changes;
mod children;
pub use children::{ChildIter, ChildSlots, NodeChildren};
mod edit;
mod metadata;
mod plans;
mod properties;

pub(crate) use bindings::ItemInputBindings;
pub use bindings::WindowRegistrations;
use bindings::{NodeBindings, WindowRegistrationSource};
use cache::NodeCache;
pub use changes::{NodeChanges, PaintComparison};
pub use edit::{NodeBuilder, NodeEdit};
use metadata::NodeMetadata;
pub use metadata::NodeViewState;
use plans::NodePlans;
pub use properties::*;

/// A UI scene node with copy-on-write snapshot storage.
///
/// Read its fields directly. Use the builder for construction, named setters
/// for individual writes and [Node::edit] for changes along a retained path.
/// The public view is read-only so a write always updates dependent caches.
#[derive(Clone, Debug)]
pub struct Node(Rc<NodeStorage>);

#[derive(Clone, Debug)]
struct NodeStorage {
    snapshot: SnapshotState,
    data: NodeData,
}

/// Publication flags, renderer hints, observation handles and caches. These
/// belong to this allocation and are excluded from scene value comparisons.
#[derive(Clone, Debug, Default)]
struct SnapshotState {
    instance_fill: bool,
    render_plan: Option<RenderPlan>,
    layout_dependencies: Option<LayoutDependencies>,
    render_inputs: Option<property::RenderInputs>,
    action_source: Option<action_trace::ActionSourceRef>,
    frozen: bool,
    // Raw mutable access may replace a child after this borrow has ended.
    needs_child_freeze: bool,
    cache: NodeCache,
}

/// A storage identity for caches that should not keep a scene node alive.
#[doc(hidden)]
#[derive(Clone)]
pub struct SharedNodeIdentity(std::rc::Weak<NodeStorage>);

impl PartialEq for SharedNodeIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for SharedNodeIdentity {}

impl std::hash::Hash for SharedNodeIdentity {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.0.as_ptr(), state);
    }
}

impl SharedNodeIdentity {
    pub fn matches(&self, node: &Node) -> bool {
        std::ptr::eq(self.0.as_ptr(), Rc::as_ptr(&node.0))
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Default)]
pub struct ScenePreloadRequests<'a> {
    pub model: Option<&'a Arc<scene3d::SceneModel>>,
    pub meshes: Option<&'a scene3d::SceneMeshPreload>,
    pub textures: Option<&'a Arc<scene3d::effect::PreloadTextures>>,
}

/// Structural features used by layout's scene-wide passes. Visibility and
/// interaction state are resolved by the pass itself.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum SceneFeature {
    VirtualList = 1,
    ListPreparation = 2,
    FontFamilyChoice = 4,
    WindowOverlay = 8,
    AttachedScrollBar = 16,
    ScrollEndpoint = 32,
    SceneTextureSource = 64,
    SceneViewport = 128,
    ScenePreload = 256,
    SceneImageTexture = 512,
    WindowEffects = 2048,
    GeometryObservation = 4096,
    PageTransition = 8192,
    CustomItem = 16384,
    ScaleRotateGesture = 1024,
    MountedItem = 32768,
    CanvasFrame = 65536,
    SpatialPhysics = 131072,
    ModelBoundsObservation = 262144,
    Area2D = 524288,
    ComponentObserver = 1048576,
    TextLinks = 2097152,
    Anchor = 4194304,
}

/// Optional local translation segment for each row of a visual model.
/// This is an encoding hint. CPU layout, picking and gameplay always read
/// the sampled rows. Renderers must verify the actual instance before use.
#[derive(Clone, Debug, PartialEq)]
pub struct TranslationSample {
    pub endpoints: std::sync::Arc<[[[f64; 3]; 2]]>,
    pub fraction: f64,
}

/// An item ID can come from compiled code or a loaded document.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum ElementId {
    Static(&'static str),
    Shared(Arc<str>),
}
impl ElementId {
    pub fn of(node: &Node) -> Option<Self> {
        node.element.clone()
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Static(id) => id,
            Self::Shared(id) => id,
        }
    }
}
impl PartialEq for ElementId {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for ElementId {}

/// Scene data shared by clones of a node. Mutating a node detaches its data.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct NodeData {
    pub children: NodeChildren,
    item: ItemData,
}

impl std::ops::Deref for NodeData {
    type Target = ItemData;

    fn deref(&self) -> &ItemData {
        &self.item
    }
}

impl std::ops::DerefMut for NodeData {
    fn deref_mut(&mut self) -> &mut ItemData {
        &mut self.item
    }
}

/// Values of a single item. Its children and transient frame caches are
/// compared or invalidated separately.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemData {
    pub kind: ItemKind,
    #[doc(hidden)]
    pub application_window: bool,
    pub(crate) repeat_group: bool,
    // A declaration has a static or runtime ID, never both.
    element: Option<ElementId>,
    // Keep small compiler hints with the node flags. The update plan grants
    // permissions and is intersected separately from structural comparisons.
    update_plan: UpdatePlan,
    natural_order: bool,
    pub properties: NodeProperties,
    pub row_key: Option<RowKey>,
    #[doc(hidden)]
    pub row_scope: u64,
    plans: NodePlans,
    /// Typography and animation declarations shared by all item families.
    pub common: NodeViewState,
    pub(crate) metadata: NodeMetadata,
}

impl std::ops::Deref for Node {
    type Target = NodeData;

    fn deref(&self) -> &Self::Target {
        &self.0.data
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl ItemData {
    fn same_structure(&self, other: &Self) -> bool {
        // Keep this exhaustive so new scene fields opt in to comparison.
        let Self {
            plans: _,
            common: _,
            metadata: _,
            application_window: _,
            element: _,
            update_plan: _,
            natural_order: _,
            kind: _,
            repeat_group: _,
            properties: _,
            row_key: _,
            row_scope: _,
        } = self;
        self.kind == other.kind
            && self.application_window == other.application_window
            && self.repeat_group == other.repeat_group
            && self.element == other.element
            && self.natural_order == other.natural_order
            && self.row_key == other.row_key
            && self.row_scope == other.row_scope
            && self.plans == other.plans
    }
}

impl Node {
    #[inline]
    fn storage_mut(&mut self) -> &mut NodeStorage {
        let storage = Rc::make_mut(&mut self.0);
        // Rc::make_mut moves the allocation when only weak observers remain.
        // The cached model then still points at the retired identity even
        // though SpatialLeafCache::clone did not run.
        if storage.snapshot.frozen && storage.data.kind == ItemKind::Model3D {
            storage.snapshot.cache.spatial_leaf = Default::default();
        }
        storage
    }

    /// Compare the authored value of this item without examining its children.
    #[doc(hidden)]
    pub fn same_item_data(&self, other: &Node) -> bool {
        self.shares_storage_with(other) || self.0.data.item == other.0.data.item
    }

    /// Preparing a virtual descendant can discard only a parent's child
    /// order and grid plans. All other authored data must still agree.
    #[doc(hidden)]
    pub fn same_projection_parent(&self, projected: &Self) -> bool {
        if self.same_item_data(projected) {
            return true;
        }
        let mut parent = self.0.data.item.clone();
        parent.invalidate_child_plans();
        parent == projected.0.data.item
    }

    pub(crate) fn spatial_leaf_cache(&self) -> &scene3d::SpatialLeafCache {
        &self.0.snapshot.cache.spatial_leaf
    }

    pub(crate) fn render_inputs(&self) -> Option<&property::RenderInputs> {
        self.0.snapshot.render_inputs.as_ref()
    }

    pub(crate) fn set_render_inputs(&mut self, inputs: Option<property::RenderInputs>) {
        if inputs.is_some() || self.0.snapshot.render_inputs.is_some() {
            self.storage_mut().snapshot.render_inputs = inputs;
        }
    }

    /// Compiler hint only. The renderer must still validate live eligibility.
    #[doc(hidden)]
    pub fn mark_instance_fill(&mut self) {
        self.storage_mut().snapshot.instance_fill = true;
    }

    #[doc(hidden)]
    pub fn is_instance_fill(&self) -> bool {
        self.0.snapshot.instance_fill
    }

    /// Mark a subtree for scene caches that retain explicitly frozen nodes.
    #[doc(hidden)]
    pub fn into_shared(mut self) -> Self {
        self.freeze();
        self
    }

    fn freeze(&mut self) {
        if !self.0.snapshot.frozen || self.0.snapshot.needs_child_freeze {
            let storage = self.storage_mut();
            storage.data.children.freeze();
            storage.snapshot.frozen = true;
            storage.snapshot.needs_child_freeze = false;
        }
    }

    #[inline]
    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Whether this node is the sole owner of its copy-on-write storage.
    #[doc(hidden)]
    pub fn owns_storage(&self) -> bool {
        Rc::strong_count(&self.0) == 1
    }

    /// Whether the subtree was explicitly frozen for scene caches.
    #[doc(hidden)]
    pub fn has_shared_storage(&self) -> bool {
        self.0.snapshot.frozen
    }

    #[doc(hidden)]
    pub fn shared_identity(&self) -> Option<SharedNodeIdentity> {
        self.0.snapshot.frozen.then(|| self.snapshot_identity())
    }

    /// Track this copy-on-write snapshot without keeping its data alive.
    #[doc(hidden)]
    pub fn snapshot_identity(&self) -> SharedNodeIdentity {
        SharedNodeIdentity(Rc::downgrade(&self.0))
    }

    /// Whether an automatic repeat can contribute its children to a parent layout.
    #[doc(hidden)]
    pub fn is_layout_repeat_group(&self) -> bool {
        self.repeat_group && self.kind == ItemKind::VerticalLayout
    }

    /// The compiler's scene wrapper for a repeat, sharing stacking with siblings.
    #[doc(hidden)]
    pub fn is_repeat_group(&self) -> bool {
        self.repeat_group
    }

    #[doc(hidden)]
    pub fn set_row_key(&mut self, key: Option<RowKey>) {
        if self.row_key != key {
            self.storage_mut().data.row_key = key;
        }
    }

    /// An empty slot keeps the generated event paths stable across conditional renders.
    pub fn hidden() -> Self {
        Self::builder(ItemKind::Empty, None)
            .input(PropertyId::VISIBLE, false)
            .build()
    }
    /// The source ID of a named element, including elements loaded at runtime.
    pub fn element_id(&self) -> Option<&str> {
        self.element.as_ref().map(ElementId::as_str)
    }

    #[doc(hidden)]
    pub fn static_element_id(&self) -> Option<&'static str> {
        match &self.element {
            Some(ElementId::Static(id)) => Some(*id),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn shared_element_id(&self) -> Option<Arc<str>> {
        match &self.element {
            Some(ElementId::Shared(id)) => Some(id.clone()),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn element_id_owned(&self) -> Option<std::borrow::Cow<'static, str>> {
        use std::borrow::Cow;
        Some(match &self.element {
            Some(ElementId::Static(id)) => Cow::Borrowed(*id),
            Some(ElementId::Shared(id)) => Cow::Owned(id.to_string()),
            None => return None,
        })
    }

    #[doc(hidden)]
    pub fn set_owned_id(&mut self, id: Option<Arc<str>>) {
        self.set_element_id(id.map(ElementId::Shared));
    }

    #[doc(hidden)]
    pub fn set_static_id(&mut self, id: Option<&'static str>) {
        self.set_element_id(id.map(ElementId::Static));
    }

    fn set_element_id(&mut self, id: Option<ElementId>) {
        let unchanged = match (&self.element, &id) {
            (None, None) => true,
            (Some(ElementId::Static(a)), Some(ElementId::Static(b))) => a == b,
            (Some(ElementId::Shared(a)), Some(ElementId::Shared(b))) => a == b,
            _ => false,
        };
        if !unchanged {
            self.storage_mut().data.element = id;
        }
    }
}

#[cfg(test)]
mod tests;

mod queries;
pub use queries::editable_table_cell;
