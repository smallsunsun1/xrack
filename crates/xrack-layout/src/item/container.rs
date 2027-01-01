use super::{
    ArrangeContext, ContainerPaint, ItemLayout, ItemPaint, ItemRef, MeasureContext, PageLayout,
    ScrollContainer, TypedItem,
};
use crate::{
    Size, dimension, flow,
    grid::Placement,
    linear::{Axis, AxisInfo, Metrics, Padding},
    participates_in_flow,
};
use xrack_runtime::{LayoutDirection, Node, Orientation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentLayout {
    Line(Axis),
    Flow,
    Flex,
    DialogButtons,
    ToolBar,
    RadioGroup,
}

#[derive(Clone, Copy)]
enum Algorithm {
    Line(Axis),
    Flow,
}

impl ContentLayout {
    fn algorithm(self, node: &Node) -> Algorithm {
        match self {
            Self::Line(axis) => Algorithm::Line(axis),
            Self::Flow | Self::Flex => Algorithm::Flow,
            Self::DialogButtons
                if node
                    .field(xrack_runtime::fields::dialog_button_box::WRAP)
                    .unwrap_or(true) =>
            {
                Algorithm::Flow
            }
            Self::DialogButtons => Algorithm::Line(Axis::Horizontal),
            Self::ToolBar
                if node
                    .field(xrack_runtime::fields::tool_bar::WRAP)
                    .unwrap_or(false) =>
            {
                Algorithm::Flow
            }
            Self::ToolBar => Algorithm::Line(match node.orientation() {
                Orientation::Horizontal => Axis::Horizontal,
                Orientation::Vertical => Axis::Vertical,
            }),
            Self::RadioGroup
                if node
                    .properties
                    .contains_key(xrack_runtime::PropertyId::ORIENTATION)
                    && node.orientation() == Orientation::Horizontal =>
            {
                Algorithm::Line(Axis::Horizontal)
            }
            Self::RadioGroup => Algorithm::Line(Axis::Vertical),
        }
    }

    pub(crate) fn wraps(self, node: &Node) -> bool {
        matches!(self.algorithm(node), Algorithm::Flow)
    }
}

pub(super) struct LineOrFlow {
    pub(super) content: ContentLayout,
    pub(super) paint: ItemPaint,
}

impl LineOrFlow {
    pub(super) const fn new(content: ContentLayout, paint: ItemPaint) -> Self {
        Self { content, paint }
    }
}

impl super::menu::MenuItem for LineOrFlow {
    fn role(&self) -> super::menu::MenuRole {
        super::menu::MenuRole::Bar
    }
}

impl TypedItem for LineOrFlow {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::{Content, Surface};
        match self.paint {
            ItemPaint::GroupHeader { expander } => cx.compose(
                Surface {
                    boxed: true,
                    group: Some(expander),
                    ..Default::default()
                },
                Content::Empty,
            ),
            ItemPaint::Boxed | ItemPaint::MenuBar => cx.framed(true, Content::Empty),
            _ => cx.plain(),
        }
    }

    fn reuses_placement(&self) -> bool {
        matches!(
            self.paint,
            ItemPaint::Container(ContainerPaint::Horizontal | ContainerPaint::Vertical)
        )
    }

    fn focus_bounds(&self, item: super::ItemRef<'_, '_>) -> Option<crate::Rect> {
        if !item.layout.visible {
            return None;
        }
        Some(if matches!(self.paint, ItemPaint::GroupHeader { .. }) {
            item.layout.group_header(item.node)
        } else {
            item.layout.bounds
        })
    }

    fn reading_order(&self, node: &Node, _count: usize) -> Option<Vec<usize>> {
        if !matches!(
            self.content,
            ContentLayout::DialogButtons | ContentLayout::Flex
        ) {
            return None;
        }
        let mut slots = (0..node.children.len()).collect::<Vec<_>>();
        slots.sort_by_key(|&slot| crate::linear::item_order(node, &node.children[slot]));
        Some(slots)
    }

    fn menu(&self) -> Option<&dyn super::menu::MenuItem> {
        matches!(self.paint, ItemPaint::MenuBar).then_some(self)
    }

    fn hit_behavior(&self, _node: &Node) -> super::HitBehavior {
        if matches!(self.paint, ItemPaint::GroupHeader { .. }) {
            super::HitBehavior::ChildrenOnly
        } else {
            super::HitBehavior::Normal
        }
    }

    fn event(&self, item: ItemRef<'_, '_>, event: super::ItemEvent) -> Option<super::ItemAction> {
        let super::ItemEvent::HitTest(point) = event else {
            return None;
        };
        let ItemPaint::GroupHeader { expander } = self.paint else {
            return None;
        };
        ((expander || item.node.group_checkable())
            && item
                .layout
                .group_header(item.node)
                .contains(item.layout.local_to_layout(point)))
        .then_some(super::ItemAction::Target)
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::LineOrFlow(self.content)
    }

    fn focusable(&self, node: &Node) -> bool {
        matches!(self.paint, ItemPaint::GroupHeader { expander: true })
            || matches!(self.paint, ItemPaint::GroupHeader { expander: false })
                && node.group_checkable()
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        match self.content.algorithm(cx.node) {
            Algorithm::Line(axis) => cx.layout.measure_line(cx.node, cx.available, axis),
            Algorithm::Flow => cx.layout.measure_flow(cx.node, cx.available),
        }
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        self.paint
    }
}

impl TypedItem for xrack_runtime::items::RadioGroup {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.content(super::visual::Content::Title)
    }
    fn layout(&self) -> ItemLayout {
        ItemLayout::LineOrFlow(ContentLayout::RadioGroup)
    }
    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        LineOrFlow::new(ContentLayout::RadioGroup, ItemPaint::RadioGroup).measure(cx)
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::RadioGroup
    }
}

pub(super) struct Grid;

impl TypedItem for Grid {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn reuses_placement(&self) -> bool {
        true
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Grid
    }

    fn paint_role(&self, _node: &Node) -> ItemPaint {
        ItemPaint::Container(ContainerPaint::Grid)
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        cx.layout.measure_grid(cx.node, cx.available)
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        if cx.node.list_view().metrics.is_some() {
            return None;
        }
        Some(cx.layout.arrange_grid(cx.node, cx.bounds, cx.direction))
    }
}

pub(super) struct Row;

impl TypedItem for Row {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Row
    }

    fn paint_role(&self, _node: &Node) -> ItemPaint {
        ItemPaint::Container(ContainerPaint::Row)
    }
}

pub(super) struct Stack;

impl TypedItem for Stack {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Pages(PageLayout::StackLayout)
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        let padding = Padding::read(cx.node);
        let inner = padding.inner_size(cx.available);
        let mut x = AxisInfo::flexible(0.0);
        let mut y = AxisInfo::flexible(0.0);
        for child in cx.node.children.iter().filter(|child| child.is_visible()) {
            let measured = cx.layout.metrics(child, inner, None);
            x.min = x.min.max(measured.x.min);
            y.min = y.min.max(measured.y.min);
            x.preferred = x.preferred.max(measured.x.preferred);
            y.preferred = y.preferred.max(measured.y.preferred);
        }
        let padding = padding.size();
        x.min += padding.width;
        y.min += padding.height;
        x.preferred += padding.width;
        y.preferred += padding.height;
        Metrics { x, y }
    }
}

pub(super) struct Loader(pub(super) bool);

impl TypedItem for Loader {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        if self.0 {
            super::SizePolicy::PREFERRED
        } else {
            super::SizePolicy::FILL
        }
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Fill { padded: self.0 }
    }

    fn focusable(&self, _node: &Node) -> bool {
        self.0
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        let padding = Padding::read(cx.node);
        let child = cx.node.children.iter().find(|child| child.is_visible());
        let preferred = child.map_or(Size::default(), |child| {
            cx.layout
                .preferred_size(child, padding.inner_size(cx.available), None)
        });
        let padding = padding.size();
        cx.intrinsic(Size::new(
            preferred.width + padding.width,
            preferred.height + padding.height,
        ))
    }
}

pub(super) struct ScrollView(pub(super) ScrollContainer);

impl TypedItem for ScrollView {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Children;
        let mut plan = cx.plain();
        if matches!(self.0, ScrollContainer::ScrollView) {
            plan.children = Children::Viewport;
        }
        plan
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Scroll(self.0)
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        match self.0 {
            ScrollContainer::ScrollView => ItemPaint::ScrollView,
            ScrollContainer::Flickable => ItemPaint::Flickable,
        }
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        let size = if self.0 == ScrollContainer::ScrollView
            && cx
                .node
                .boolean(xrack_runtime::PropertyId::PICKER_VIEWPORT, false)
        {
            cx.node.children.first().map_or(Size::default(), |child| {
                cx.layout.preferred_size(child, cx.available, None)
            })
        } else {
            Size::default()
        };
        cx.intrinsic(size)
    }
}

pub(super) struct Pane(pub(super) ItemPaint);

impl TypedItem for Pane {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::{Content, Surface};
        cx.compose(
            Surface {
                boxed: true,
                frame_border: matches!(self.0, ItemPaint::ControlFrame),
                ..Default::default()
            },
            Content::Empty,
        )
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::PREFERRED
    }

    fn layout(&self) -> ItemLayout {
        ItemLayout::Pane
    }

    fn hit_behavior(&self, _node: &Node) -> super::HitBehavior {
        super::HitBehavior::BlockBehind
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        self.0
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        let node = cx.node;
        let padding = Padding::read(node);
        let mut inner = padding.inner_size(cx.available);
        let content_width = dimension(node, "content-width");
        let content_height = dimension(node, "content-height");
        if cx.assigned_width.is_none()
            && node.relative_length("width", cx.reference.width).is_none()
            && let Some(width) = content_width
        {
            inner.width = inner.width.min(width);
        }
        let mut natural = Size::default();
        for child in node
            .children
            .iter()
            .filter(|child| participates_in_flow(child))
        {
            let size = cx.layout.preferred_size(child, inner, None);
            natural.width = natural
                .width
                .max(child.length(xrack_runtime::PropertyId::X).unwrap_or(0.0) + size.width);
            natural.height = natural
                .height
                .max(child.length(xrack_runtime::PropertyId::Y).unwrap_or(0.0) + size.height);
        }
        let padding = padding.size();
        cx.intrinsic(Size::new(
            content_width.unwrap_or(natural.width) + padding.width,
            content_height.unwrap_or(natural.height) + padding.height,
        ))
    }
}

pub(super) struct ToolSeparator;

impl TypedItem for ToolSeparator {
    type Properties = xrack_runtime::ToolSeparatorProperties;
    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::PREFERRED
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
        let padding = dimension(cx.node, "padding").unwrap_or(6.0);
        let thickness = dimension(cx.node, "stroke-width").unwrap_or(1.0);
        let long = AxisInfo::flexible(28.0_f32.max(2.0 * padding + 1.0));
        let short = AxisInfo::fixed(12.0_f32.max(thickness));
        match cx.node.orientation() {
            Orientation::Horizontal => Metrics { x: long, y: short },
            Orientation::Vertical => Metrics { x: short, y: long },
        }
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::LocalDrawing
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.with_properties(self, |cx, props| {
            let style = (cx.style)();
            use xrack_runtime::CustomItemRect;
            let bounds = cx.bounds;
            let padding = props.padding.pixels().unwrap_or(6.).max(0.);
            let stroke = props.stroke_width.pixels().unwrap_or(1.).max(0.);
            let foreground = props.color.unwrap_or(if cx.enabled {
                style.border
            } else {
                style.disabled_text
            });
            let orientation = cx.node.orientation();
            let plan = super::visual::ItemPaintNode::default();
            cx.retain(plan, (orientation, padding, stroke, foreground), |paint| {
                let (w, h) = (bounds.width, bounds.height);
                let line = match orientation {
                    Orientation::Horizontal => {
                        let stroke = stroke.min(h);
                        CustomItemRect::new(padding, (h - stroke) * 0.5, w - 2. * padding, stroke)
                    }
                    Orientation::Vertical => {
                        let stroke = stroke.min(w);
                        CustomItemRect::new((w - stroke) * 0.5, padding, stroke, h - 2. * padding)
                    }
                };
                paint.clear();
                if line.width > 0. && line.height > 0. {
                    paint.fill(line, foreground);
                }
            })
        })
    }
}

/// Arrange a container's ordinary content after the host has reserved chrome and overlays.
pub(crate) fn arrange_content(
    layout: ItemLayout,
    node: &Node,
    content: crate::Rect,
    direction: LayoutDirection,
    text: &mut impl crate::TextMeasurer,
) -> Option<Vec<Placement>> {
    let algorithm = match layout {
        ItemLayout::LineOrFlow(content) => content.algorithm(node),
        ItemLayout::Overlay(_) => Algorithm::Line(Axis::Vertical),
        _ => return None,
    };
    Some(crate::engine::repeat_layout::arrange(
        node,
        content,
        |node| {
            let bounds = match algorithm {
                Algorithm::Flow => flow::children(node, content, direction, text),
                Algorithm::Line(axis) => {
                    crate::linear::children(node, axis, content, direction, text)
                }
            };
            bounds.into_iter().map(Placement::plain).collect()
        },
    ))
}
