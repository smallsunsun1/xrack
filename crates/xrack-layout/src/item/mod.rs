//! Behavior of individual scene nodes. Components still own bindings and callbacks.
pub(crate) mod custom_item;
pub use custom_item::custom_item_context;
mod builtin;
mod paint_node;
pub mod visual;
pub(crate) use builtin::item;
use paint_node::PaintUpdate;
pub use paint_node::{ItemPaintCache, ItemPaintSlot, ItemPaintStyle};
pub(crate) mod button;
pub(crate) mod calendar;
pub(crate) mod choice;
mod combo_box;
pub(crate) mod container;
mod control_content;
pub(crate) mod delay_button;
pub(crate) mod drag;
pub(crate) mod group_box;
pub(crate) mod menu;
mod overlays;
pub(crate) mod page;
pub(crate) mod page_indicator;
mod parts;
pub(crate) mod path_view;
pub(crate) mod range;
pub(crate) mod search;
pub(crate) mod selection;
mod slider;
pub(crate) mod spin;
pub(crate) mod swipe_delegate;
pub(crate) mod tumbler;
pub(crate) mod views;
use crate::{
    Interaction, LayoutNode, NavigationKey, Point, Rect, Size, TextMeasurer, flow,
    grid::{self, Placement},
    linear::{self, Axis, Metrics},
    transform::TransformSpace,
};
use std::rc::Rc;
use xrack_runtime::{ControlAction, IndicatorState, LayoutDirection, Node, RangeAction};

/// A node and its corresponding layout, borrowed for the current operation.
#[derive(Clone, Copy)]
pub struct ItemRef<'a, 'b> {
    pub node: &'a Node,
    pub layout: &'b LayoutNode,
}

impl<'a, 'b> ItemRef<'a, 'b> {
    /// Fetch a child by its scene index. Virtualized children outside the
    /// prepared range have no item in this frame.
    pub fn child_at(self, index: usize) -> Option<Self> {
        Some(Self {
            node: self.node.child_at(index)?,
            layout: self.layout.child_at(index)?,
        })
    }

    /// Unclipped bounds in the item's own logical coordinates.
    pub fn local_rect(self) -> Rect {
        Rect::new(
            0.0,
            0.0,
            self.layout.bounds.width,
            self.layout.bounds.height,
        )
    }

    /// Map a point relative to the item's top-left corner into window coordinates.
    pub fn local_to_window(self, point: Point) -> Point {
        self.layout
            .map_to_window(self.layout.local_to_layout(point))
    }

    /// Map a window point back into item coordinates. Returns `None` when
    /// the mapping is non-invertible or the result is non-finite.
    pub fn window_to_local(self, point: Point) -> Option<Point> {
        self.layout.window_to_local(point)
    }

    /// Map an item-local point into another item's local coordinates.
    /// Both items must belong to the same prepared window frame.
    pub fn map_to_item(self, target: ItemRef<'_, '_>, point: Point) -> Option<Point> {
        target.window_to_local(self.local_to_window(point))
    }

    /// Test a point in the item's local coordinates.
    pub fn contains(self, point: Point) -> bool {
        item(self.node.kind).contains(self, point)
    }

    /// Apply the same hit shape used at press time, with ancestor clipping.
    pub fn contains_window(self, point: Point) -> bool {
        self.layout.visible
            && self.layout.contains_clip_point(point)
            && self
                .window_to_local(point)
                .is_some_and(|local| self.contains(local))
    }

    pub(crate) fn event(self, event: ItemEvent) -> Option<ItemAction> {
        item(self.node.kind).event(self, event)
    }
}

/// Semantic classification used by layout, input and renderer fast paths.
pub fn paint(node: &Node) -> ItemPaint {
    item(node.kind).paint_role(node)
}

pub(crate) fn layout(node: &Node) -> ItemLayout {
    item(node.kind).layout()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ItemLayout {
    #[default]
    Absolute,
    Grid,
    Row,
    LineOrFlow(container::ContentLayout),
    Fill {
        padded: bool,
    },
    Page,
    Window,
    Pane,
    Switch,
    Wheel {
        path: bool,
    },
    SwipeDelegate,
    Split,
    TabBar,
    Pages(PageLayout),
    Scroll(ScrollContainer),
    Rows(RowLayout),
    Overlay(OverlayLayout),
    Deferred(DeferredLayout),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayLayout {
    Modal,
    Drawer,
    Popup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeferredLayout {
    Menu,
    Tooltip,
    Shortcut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageLayout {
    Tabs,
    Swipe,
    Stack,
    StackLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollContainer {
    ScrollView,
    Flickable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowLayout {
    List,
    StandardList,
    Grid,
    Tree,
    Table,
    Row,
}

/// How the shared pointer router visits this item and its children.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitBehavior {
    Normal,
    ChildrenOnly,
    Transparent,
    TabHeader,
    ScrollBar,
    SplitHandle,
    BlockBehind,
    SceneTexture,
    WindowMove,
    TouchArea,
    ProxyTarget,
    WheelHandler,
}

/// Drawing requested by an item and executed by the renderer in scene order.
#[derive(Clone, Copy)]
pub enum ItemPaint {
    Default,
    Rectangle,
    Window,
    Pane,
    Container(ContainerPaint),
    Rows,
    TableView,
    TableRow,
    ViewportPart,
    Part(PartPaint),
    Shortcut,
    Media,
    Image { animated: bool },
    TileMap,
    Vector,
    Combo,
    SceneView3D,
    CustomRender,
    CustomItem,
    ColorPlane,
    LocalDrawing,
    SplitHandle,
    Menu,
    MenuBar,
    RadioGroup,
    Tabs { standalone: bool },
    TabButton,
    Calendar { framed: bool },
    Wheel { framed: bool },
    Slider,
    RangeSlider,
    Dial,
    PageIndicator,
    StandardListItem,
    ListRow,
    Toggle(ToggleStyle),
    StyledText,
    Text,
    Label,
    Button(ButtonStyle),
    Entry { multiline: bool },
    SearchEntry,
    SpinEntry,
    Cell { tree: bool },
    GroupHeader { expander: bool },
    Boxed,
    ControlFrame,
    FocusScope,
    ScrollView,
    Flickable,
    ScrollBar { interactive: Option<bool> },
    SwipeView,
    SwipeDelegate,
    DropArea,
    Indicator(IndicatorState),
    Progress(IndicatorState),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContainerPaint {
    Empty,
    Row,
    Column,
    Horizontal,
    Vertical,
    Grid,
    BoxOrFlow,
    Split,
    ButtonContent,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PartPaint {
    ProgressTrack,
    ProgressFill,
    ScrollTrack,
    ScrollThumb,
    SwitchThumb,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToggleStyle {
    Check,
    Radio,
    Switch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Push,
    Dialog,
    Tool,
    Round,
    Delay,
}

pub(crate) trait LayoutServices: TextMeasurer {
    fn metrics(&mut self, node: &Node, available: Size, width: Option<f32>) -> Metrics;

    fn preferred_size(&mut self, node: &Node, available: Size, width: Option<f32>) -> Size {
        let metrics = self.metrics(node, available, width);
        Size::new(metrics.x.preferred, metrics.y.preferred)
    }

    fn measure_children(&mut self, content: &Node, available: Size) -> Size;
    fn measure_line(&mut self, node: &Node, available: Size, axis: Axis) -> Metrics;
    fn measure_flow(&mut self, node: &Node, available: Size) -> Metrics;
    fn measure_grid(&mut self, node: &Node, available: Size) -> Metrics;
    fn arrange_grid(
        &mut self,
        node: &Node,
        bounds: Rect,
        direction: LayoutDirection,
    ) -> Vec<Placement>;
    fn absolute_child(&mut self, node: &Node, bounds: Rect) -> Rect;
}

impl<T: TextMeasurer> LayoutServices for T {
    fn metrics(&mut self, node: &Node, available: Size, width: Option<f32>) -> Metrics {
        linear::measure_with_width(node, available, width, self)
    }

    fn measure_children(&mut self, content: &Node, available: Size) -> Size {
        linear::measure_replacement_content(content, available, self)
    }

    fn measure_line(&mut self, node: &Node, available: Size, axis: Axis) -> Metrics {
        let projected = crate::engine::repeat_layout::project(node);
        let node = projected.as_ref().unwrap_or(node);
        linear::measure_axis(node, available, axis, self)
    }

    fn measure_flow(&mut self, node: &Node, available: Size) -> Metrics {
        let projected = crate::engine::repeat_layout::project(node);
        let node = projected.as_ref().unwrap_or(node);
        flow::measure(node, available, self)
    }

    fn measure_grid(&mut self, node: &Node, available: Size) -> Metrics {
        let projected = crate::engine::repeat_layout::project(node);
        let node = projected.as_ref().unwrap_or(node);
        grid::measure(node, available, self)
    }

    fn arrange_grid(
        &mut self,
        node: &Node,
        bounds: Rect,
        direction: LayoutDirection,
    ) -> Vec<Placement> {
        crate::engine::repeat_layout::arrange(node, bounds, |node| {
            grid::children(node, bounds, direction, self)
        })
    }

    fn absolute_child(&mut self, node: &Node, bounds: Rect) -> Rect {
        crate::absolute_child(self, node, bounds)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SizePolicy {
    pub preferred_width: bool,
    pub preferred_height: bool,
    pub intrinsic: bool,
    pub preferred_minimum: bool,
}

impl SizePolicy {
    pub const FILL: Self = Self {
        preferred_width: false,
        preferred_height: false,
        intrinsic: false,
        preferred_minimum: false,
    };

    pub const PREFERRED: Self = Self {
        preferred_width: true,
        preferred_height: true,
        ..Self::FILL
    };

    pub const INTRINSIC_HEIGHT: Self = Self {
        preferred_height: true,
        intrinsic: true,
        ..Self::FILL
    };

    pub const INTRINSIC: Self = Self {
        preferred_width: true,
        ..Self::INTRINSIC_HEIGHT
    };
}

pub(crate) struct MeasureContext<'a> {
    pub node: &'a Node,
    pub available: Size,
    pub reference: Size,
    pub assigned_width: Option<f32>,
    pub size_policy: SizePolicy,
    pub layout: &'a mut dyn LayoutServices,
}

impl MeasureContext<'_> {
    fn intrinsic(&self, size: Size) -> Metrics {
        linear::intrinsic_metrics(self.node, size, self.size_policy)
    }
}

pub(crate) struct ArrangeContext<'a> {
    pub node: &'a Node,
    pub bounds: Rect,
    pub direction: LayoutDirection,
    pub space: &'a Option<Rc<TransformSpace>>,
    pub enabled: bool,
    pub input: Option<&'a Interaction>,
    pub path: &'a [usize],
    pub switch_position: Option<f32>,
    pub layout: &'a mut dyn LayoutServices,
}

pub(super) enum ControlPartPlacement {
    Plain(Rect),
    Clipped(Rect),
}

impl ArrangeContext<'_> {
    pub(super) fn control_children(
        &mut self,
        mut part: impl FnMut(&Node) -> Option<ControlPartPlacement>,
    ) -> Vec<Placement> {
        self.node
            .children
            .iter()
            .map(|child| {
                if child.kind == xrack_runtime::ItemKind::ControlBackground {
                    return self.clipped_child(self.bounds);
                }
                match part(child) {
                    Some(ControlPartPlacement::Plain(bounds)) => Placement::plain(bounds),
                    Some(ControlPartPlacement::Clipped(bounds)) => self.clipped_child(bounds),
                    None => Placement::plain(self.layout.absolute_child(child, self.bounds)),
                }
            })
            .collect()
    }

    fn clipped_child(&self, bounds: Rect) -> Placement {
        Placement {
            clip: Some(Rc::new(crate::table::PaneClip {
                bounds,
                space: self.space.clone(),
            })),
            ..Placement::plain(bounds)
        }
    }
}

/// Pointer positions in these events are relative to the item's top-left corner.
pub(crate) enum ItemEvent {
    ChoiceTrigger {
        press: Option<Point>,
        release: Option<Point>,
    },
    ChoiceSelected(usize),
    HitTest(Point),
    HitAfterScroll(Point),
    HitTarget(Point),
    Navigate(NavigationKey),
    NavigateRow(NavigationKey),
    NavigateColumn {
        key: NavigationKey,
        focused_column: Option<usize>,
    },
    SelectRows(crate::TableSelectionKey),
    Activate,
}

#[derive(PartialEq)]
pub(crate) enum ItemAction {
    OpenChoice,
    Control(ControlAction),
    Range(RangeAction),
    Target,
    TableRowGrip(usize),
    TableColumnNavigation {
        next: Option<usize>,
        current_visible: Option<usize>,
    },
    ScrollBar {
        geometry: crate::ScrollBarGeometry,
        offset: f32,
    },
    BlockHit,
    SkipHit,
}

pub(crate) fn baseline(node: &Node, size: Size, text: &mut dyn LayoutServices) -> f32 {
    let value = item(node.kind).baseline(node, size, text);
    if value.is_finite() { value } else { 0.0 }
}

pub(crate) trait Item {
    fn baseline(&self, _node: &Node, _size: Size, _text: &mut dyn LayoutServices) -> f32 {
        0.0
    }

    /// Whether a transform-only edit can reuse this item's measured bounds.
    fn reuses_placement(&self) -> bool {
        false
    }

    fn contains(&self, item: ItemRef<'_, '_>, point: Point) -> bool {
        item.local_rect().contains(point)
    }

    fn size_policy(&self, _node: &Node) -> SizePolicy {
        SizePolicy::FILL
    }

    fn menu(&self) -> Option<&dyn menu::MenuItem> {
        None
    }

    fn drag_role(&self) -> Option<drag::DragRole> {
        None
    }

    fn reserves_pointer_drag(&self, _node: &Node) -> bool {
        false
    }

    fn reading_order(&self, _node: &Node, _count: usize) -> Option<Vec<usize>> {
        None
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Absolute
    }

    fn focusable(&self, _node: &Node) -> bool {
        false
    }

    fn focus_bounds(&self, item: ItemRef<'_, '_>) -> Option<Rect> {
        item.layout.visible.then_some(item.layout.bounds)
    }

    fn hit_behavior(&self, _node: &Node) -> HitBehavior {
        HitBehavior::Normal
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        cx.intrinsic(Size::default())
    }

    fn arrange(&self, _cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        None
    }

    /// Opt in only for descriptors derived solely from this node's own
    /// properties. The renderer still draws content using current resources
    /// and layout. Delegates always consult the live interaction state.
    fn node_only_descriptor(&self) -> bool {
        false
    }

    /// Every family supplies a node. Use shared surfaces for structural
    /// items and retain only geometry or resource data that can go stale.
    fn update_paint_node(&self, cx: PaintUpdate<'_>) -> visual::ItemPaintNode;

    /// Cheap classification for input, layout, damage and batch admission.
    /// Every family must choose a role, including structural items.
    fn paint_role(&self, node: &Node) -> ItemPaint;

    fn event(&self, _item: ItemRef<'_, '_>, _event: ItemEvent) -> Option<ItemAction> {
        None
    }
}
