use super::container::{ContentLayout, LineOrFlow};
use super::{
    ArrangeContext, ButtonStyle, ContainerPaint, DeferredLayout, HitBehavior, ItemAction,
    ItemEvent, ItemLayout, ItemPaint, ItemRef, MeasureContext, OverlayLayout, PageLayout,
    PartPaint, RowLayout, ScrollContainer, ToggleStyle, TypedItem, container, overlays, views,
};
use crate::{
    ImageRegion, NavigationKey, Size, ToggleGeometry,
    grid::Placement,
    linear::{Axis, Padding},
};
use xrack_runtime::ItemKind;
use xrack_runtime::items::{
    Area2D, Camera2D, CustomRender, Media, RadioGroup, Rectangle, SceneView3D, TableCell, Text,
};
use xrack_runtime::{ControlBehavior as B, Node, Orientation, is_multiline_text_input};

impl TypedItem for Camera2D {
    type Properties = xrack_runtime::CommonProperties;
    fn reuses_placement(&self) -> bool {
        true
    }

    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(Size::new(320., 180.))
    }

    fn paint_role(&self, _node: &Node) -> ItemPaint {
        ItemPaint::Rectangle
    }
}

impl TypedItem for Area2D {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::Default
    }
}

impl TypedItem for Media {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.content(super::visual::Content::Video)
    }
    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(Size::new(320., 180.))
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::Media
    }
}

struct ScrollBar {
    interactive: bool,
}

impl TypedItem for ScrollBar {
    type Properties = xrack_runtime::InteractiveProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.with_properties(self, |cx, props| {
            let mut plan = cx.plain();
            plan.overlay.scroll_focus = self.interactive && cx.input.is_focused(cx.path);
            plan.overlay.indicator = !self.interactive || !props.interactive;
            plan
        })
    }

    fn focus_bounds(&self, item: super::ItemRef<'_, '_>) -> Option<crate::Rect> {
        let layout = item.layout;
        if !self.interactive
            || !item
                .node
                .interactive_properties()
                .is_some_and(|p| p.interactive)
            || !layout
                .scroll_control_geometry(item.node)
                .is_some_and(crate::ScrollBarGeometry::scrollable)
        {
            return None;
        }
        layout.visible.then_some(layout.bounds)
    }

    fn paint_role(&self, node: &Node) -> ItemPaint {
        ItemPaint::ScrollBar {
            interactive: self
                .interactive
                .then(|| node.interactive_properties().is_some_and(|p| p.interactive)),
        }
    }

    fn hit_behavior(&self, node: &Node) -> HitBehavior {
        if self.interactive && node.interactive_properties().is_some_and(|p| p.interactive) {
            HitBehavior::ScrollBar
        } else {
            HitBehavior::Transparent
        }
    }

    fn event(&self, item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        let ItemEvent::Navigate(key) = event else {
            return None;
        };
        if !self.interactive {
            return None;
        }
        let geometry = item.layout.scroll_control_geometry(item.node)?;
        let page = if geometry.page > 0.0 {
            geometry.page
        } else {
            geometry.step
        };
        let offset = match (key, geometry.orientation) {
            (NavigationKey::Home, _) => 0.0,
            (NavigationKey::End, _) => geometry.scroll.max_offset,
            (NavigationKey::PageUp, _) => geometry.scroll.offset - page,
            (NavigationKey::PageDown, _) => geometry.scroll.offset + page,
            (NavigationKey::Left, Orientation::Horizontal)
            | (NavigationKey::Up, Orientation::Vertical) => {
                geometry.scroll.offset + geometry.logical_delta(-geometry.step)
            }
            (NavigationKey::Right, Orientation::Horizontal)
            | (NavigationKey::Down, Orientation::Vertical) => {
                geometry.scroll.offset + geometry.logical_delta(geometry.step)
            }
            _ => return None,
        };
        Some(ItemAction::ScrollBar { geometry, offset })
    }

    fn focusable(&self, _node: &Node) -> bool {
        self.interactive
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let size = match cx.node.orientation() {
            Orientation::Horizontal => Size::new(160.0, 12.0),
            Orientation::Vertical => Size::new(12.0, 160.0),
        };
        cx.intrinsic(size)
    }
}

impl TypedItem for Text {
    type Properties = xrack_runtime::TextProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.content(match self.paint_role(cx.node) {
            ItemPaint::StyledText => Content::Styled,
            ItemPaint::Label => Content::Label,
            _ => Content::Text { button: false },
        })
    }

    fn baseline(&self, node: &Node, size: Size, text: &mut dyn super::LayoutServices) -> f32 {
        let font_size = text.font_size(node);
        let ascent = text.font_ascent(node, font_size);
        if let Some(layout) = text.shared_styled_text_layout(node, size) {
            return layout
                .fragments
                .iter_range(0..layout.fragments.len())
                .next()
                .map_or(0.0, |fragment| fragment.bounds.y + ascent);
        }
        if !crate::uses_label_layout(node) {
            return ascent;
        }
        crate::LabelLayout::with_font_size(node, size, font_size, |line| {
            text.measure_node(node, line, f32::MAX).width
        })
        .lines
        .first()
        .map_or(0.0, |line| line.origin.y + ascent)
    }

    fn reuses_placement(&self) -> bool {
        matches!(self, Text::Plain | Text::Label)
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy {
            preferred_minimum: true,
            ..super::SizePolicy::INTRINSIC_HEIGHT
        }
    }

    fn focusable(&self, node: &Node) -> bool {
        node.selectable_styled_text()
    }

    fn paint_role(&self, node: &xrack_runtime::Node) -> ItemPaint {
        match self {
            Text::Plain if crate::uses_label_layout(node) => ItemPaint::Label,
            Text::Plain => ItemPaint::Text,
            Text::Label => ItemPaint::Label,
            Text::Styled => ItemPaint::StyledText,
        }
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.with_properties(self, |cx, props| {
            let _measurement = xrack_runtime::update_profile::work(
                "text-measure",
                cx.node.element_id().unwrap_or("<unnamed>"),
                None,
            );

            let size = if crate::uses_label_layout(cx.node) {
                cx.layout.measure_label(cx.node, cx.available.width)
            } else if cx.node.kind == ItemKind::Text {
                cx.layout.measure_node(
                    cx.node,
                    props.text.as_str().unwrap_or_default(),
                    cx.available.width,
                )
            } else {
                Size::default()
            };
            cx.intrinsic(size)
        })
    }
}

pub(super) use xrack_runtime::items::TextInput;

impl TypedItem for TextInput {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Editor;
        cx.editor(if is_multiline_text_input(cx.node.kind) {
            Editor::Area
        } else {
            Editor::Line
        })
    }

    fn baseline(&self, node: &Node, size: Size, text: &mut dyn super::LayoutServices) -> f32 {
        let font_size = text.font_size(node);
        let area = Padding::for_editor(node).inner_rect(crate::Rect::new(
            0.0,
            0.0,
            size.width,
            size.height,
        ));
        let line = font_size * 1.4;
        let top = if is_multiline_text_input(node.kind) {
            area.y
        } else {
            area.y + (area.height - line).max(0.0) * 0.5
        };
        top + text.font_ascent(node, font_size)
    }

    fn size_policy(&self, node: &xrack_runtime::Node) -> super::SizePolicy {
        if is_multiline_text_input(node.kind) {
            super::SizePolicy::FILL
        } else {
            super::SizePolicy::INTRINSIC_HEIGHT
        }
    }

    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn paint_role(&self, node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::Entry {
            multiline: is_multiline_text_input(node.kind),
        }
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let padding = Padding::for_editor(cx.node).size();
        let width = if matches!(cx.node.kind.behavior(), B::TextEntry) {
            168.0
        } else {
            228.0
        };
        let line = cx.layout.font_size(cx.node) * 1.4;
        let height = if is_multiline_text_input(cx.node.kind) {
            4.0 * line + padding.height
        } else {
            (line + padding.height).max(34.0)
        };
        cx.intrinsic(Size::new(width + padding.width, height))
    }
}

struct Toggle {
    decoration: f32,
    style: ToggleStyle,
}

impl TypedItem for Toggle {
    type Properties = xrack_runtime::ToggleProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.focus_ring(Content::Toggle)
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn layout(&self) -> ItemLayout {
        if self.style == ToggleStyle::Switch {
            ItemLayout::Switch
        } else {
            ItemLayout::Absolute
        }
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        cx.with_properties(self, |cx, props| {
            if cx.node.control_part(ItemKind::ToggleIndicator).is_none()
                && cx.node.control_part(ItemKind::SwitchThumb).is_none()
            {
                return None;
            }
            let geometry = ToggleGeometry::new(cx.node, cx.bounds, cx.direction);
            let checked = props.checked.unwrap_or(false);
            Some(
                cx.node
                    .children
                    .iter()
                    .map(|child| {
                        Placement::plain(match child.kind {
                            ItemKind::ToggleIndicator => geometry.indicator,
                            ItemKind::SwitchThumb => {
                                geometry.switch_thumb(checked, cx.switch_position)
                            }
                            _ => cx.layout.absolute_child(child, cx.bounds),
                        })
                    })
                    .collect(),
            )
        })
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::Toggle(self.style)
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.with_properties(self, |cx, props| {
            let indicator = crate::toggle_indicator_size(cx.node);
            let decoration = indicator.map_or(self.decoration, |size| {
                size.width
                    + if cx.node.is_item_delegate() {
                        34.0
                    } else {
                        13.0
                    }
            });
            let label = cx.layout.measure_node(
                cx.node,
                props.text.as_deref().map_or("", String::as_str),
                (cx.available.width - decoration).max(0.0),
            );
            let size = Size::new(
                label.width + decoration,
                label
                    .height
                    .max(indicator.map_or(26.0, |size| size.height.max(26.0))),
            );
            cx.intrinsic(size)
        })
    }
}

pub(super) use xrack_runtime::items::Image;

struct TileMap;

impl TypedItem for TileMap {
    type Properties = xrack_runtime::CommonProperties;
    fn reuses_placement(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.content(Content::Tiles)
    }

    fn size_policy(&self, _node: &Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC
    }

    fn paint_role(&self, _node: &Node) -> ItemPaint {
        ItemPaint::TileMap
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let size = match (
            xrack_runtime::TileGrid::for_node(cx.node),
            xrack_runtime::tile_map_cell_size(cx.node),
        ) {
            (Some(grid), Some([w, h])) => {
                let [cols, rows] = grid.size();
                Size::new((cols as f64 * w) as f32, (rows as f64 * h) as f32)
            }
            _ => Size::default(),
        };
        cx.intrinsic(size)
    }
}

impl TypedItem for Image {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.content(Content::Image {
            animated: self.animated,
        })
    }

    fn reuses_placement(&self) -> bool {
        !self.animated
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::Image {
            animated: self.animated,
        }
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let source = cx.node.image_size("source");
        let [width, height] = ImageRegion::for_node(cx.node, source).size();
        if width == 0 || height == 0 {
            return cx.intrinsic(Size::default());
        }
        let (width, height) = (width as f32, height as f32);
        let scale = cx
            .node
            .relative_length("width", cx.reference.width)
            .map(|size| size.max(0.0) / width)
            .or_else(|| {
                cx.node
                    .relative_length("height", cx.reference.height)
                    .map(|size| size.max(0.0) / height)
            })
            .unwrap_or(1.0);
        cx.intrinsic(Size::new(width * scale, height * scale))
    }
}

struct SwipeDelegate;

impl TypedItem for SwipeDelegate {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        let mut plan = cx.plain();
        plan.overlay.outline = cx.input.is_focused(cx.path);
        plan
    }

    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn layout(&self) -> super::ItemLayout {
        super::ItemLayout::SwipeDelegate
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::SwipeDelegate
    }

    fn event(&self, item: ItemRef<'_, '_>, event: super::ItemEvent) -> Option<super::ItemAction> {
        let super::ItemEvent::HitTest(point) = event else {
            return None;
        };
        let (rect, action) = item.layout.swipe_delegate.as_deref()?.toggle()?;
        rect.contains(item.layout.local_to_layout(point))
            .then_some(super::ItemAction::Control(action))
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let size = cx
            .node
            .children
            .iter()
            .find(|child| child.kind == ItemKind::SwipeContent)
            .map_or(Size::default(), |content| {
                cx.layout.preferred_size(content, cx.available, None)
            });
        cx.intrinsic(size)
    }
}

impl TypedItem for TableCell {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::{Content, Editor, Surface};
        let editing = cx.input.table_cell_editing(cx.path);
        let invalid = cx.input.table_cell_edit_invalid(cx.node, cx.path);
        cx.compose(
            Surface {
                field: editing,
                invalid,
                focus: true,
                ..Default::default()
            },
            Content::Editor(Editor::Cell { editing }),
        )
    }
    fn reserves_pointer_drag(&self, _: &Node) -> bool {
        true
    }
    fn hit_behavior(&self, node: &Node) -> HitBehavior {
        if self.tree && !xrack_runtime::editable_table_cell(node) {
            HitBehavior::ChildrenOnly
        } else {
            HitBehavior::Normal
        }
    }
    fn focusable(&self, _: &Node) -> bool {
        true
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::Cell { tree: self.tree }
    }
}

struct FocusItem(ItemPaint, HitBehavior);

impl TypedItem for FocusItem {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::{Children, Content};
        match self.0 {
            ItemPaint::FocusScope => cx.focus_ring(Content::Empty),
            ItemPaint::TabButton => super::visual::ItemPaintNode {
                children: Children::Tab,
                ..cx.plain()
            },
            _ => cx.plain(),
        }
    }

    fn focus_bounds(&self, item: super::ItemRef<'_, '_>) -> Option<crate::Rect> {
        if self.1 == HitBehavior::TabHeader {
            item.layout.tab_header
        } else {
            item.layout.visible.then_some(item.layout.bounds)
        }
    }

    fn hit_behavior(&self, node: &Node) -> HitBehavior {
        match self.0 {
            ItemPaint::FocusScope
                if !node
                    .field(xrack_runtime::fields::focus_scope::FOCUS_ON_CLICK)
                    .unwrap_or(true) =>
            {
                HitBehavior::ChildrenOnly
            }
            _ => self.1,
        }
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        self.0
    }
}

struct Indicator;

impl TypedItem for Indicator {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        match self.paint_role(cx.node) {
            ItemPaint::Indicator(state) => cx.progress(state),
            _ => cx.plain(),
        }
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(Size::new(36.0, 36.0))
    }

    fn paint_role(&self, node: &xrack_runtime::Node) -> ItemPaint {
        super::parts::indicator_paint(node)
    }
}

struct PointerItem(HitBehavior);

impl TypedItem for PointerItem {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }

    fn hit_behavior(&self, _node: &Node) -> HitBehavior {
        self.0
    }
}

struct DefaultItem;
impl TypedItem for DefaultItem {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }
}

impl TypedItem for Rectangle {
    type Properties = xrack_runtime::RectangleProperties;
    fn reuses_placement(&self) -> bool {
        true
    }
    fn node_only_descriptor(&self) -> bool {
        true
    }
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::Rectangle
    }
}

impl TypedItem for SceneView3D {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.content(super::visual::Content::Scene)
    }
    fn hit_behavior(&self, _: &Node) -> HitBehavior {
        HitBehavior::SceneTexture
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::SceneView3D
    }
}

impl TypedItem for CustomRender {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.content(super::visual::Content::External)
    }
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::CustomRender
    }
}

struct Draw(ItemPaint);

impl TypedItem for Draw {
    type Properties = xrack_runtime::CommonProperties;
    fn node_only_descriptor(&self) -> bool {
        true
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        match self.0 {
            ItemPaint::Vector => cx.content(Content::Path),
            ItemPaint::StandardListItem => cx.content(Content::RowLabel),
            _ => cx.plain(),
        }
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        self.0
    }
}

/// Shared control behavior selects the item. Only visual variants need a
/// concrete kind. A new behavior must explicitly opt into structural layout.
pub(crate) fn item(kind: ItemKind) -> &'static dyn TypedItem {
    match kind.behavior() {
        B::ComboBox => &super::combo_box::ComboBox,
        B::SearchField => &super::search::SearchField,
        B::CustomDrawing => &CustomRender,
        B::CustomItem => &super::custom_item::Native,
        B::RadioGroup => &RadioGroup,
        B::StackLayout => &container::Stack,
        B::Loader => &container::Loader(true),
        B::GroupBox => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Vertical),
                    ItemPaint::GroupHeader { expander: false },
                )
            }
        }
        B::Expander => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Vertical),
                    ItemPaint::GroupHeader { expander: true },
                )
            }
        }
        B::Window => &overlays::Window,
        B::Dialog => &overlays::Overlay(OverlayLayout::Modal),
        B::Drawer => &overlays::Overlay(OverlayLayout::Drawer),
        B::Popup => &overlays::Overlay(OverlayLayout::Popup),
        B::Shortcut => &overlays::Deferred(DeferredLayout::Shortcut),
        B::TimePicker => {
            &const { LineOrFlow::new(ContentLayout::Line(Axis::Horizontal), ItemPaint::Default) }
        }
        B::FocusScope => &FocusItem(ItemPaint::FocusScope, HitBehavior::Normal),
        B::TabOption => match kind {
            ItemKind::Tab => &FocusItem(ItemPaint::Default, HitBehavior::TabHeader),
            _ => &FocusItem(ItemPaint::TabButton, HitBehavior::Normal),
        },
        B::WheelHandler => &PointerItem(HitBehavior::WheelHandler),
        B::TableCell => &TableCell { tree: false },
        B::TreeCell => &TableCell { tree: true },
        B::Slider => &super::slider::Slider { interval: false },
        B::RangeSlider => &super::slider::Slider { interval: true },
        B::Dial => &super::slider::Dial,
        B::StyledText => &Text::Styled,
        B::PushButton => match kind {
            ItemKind::ToolButton => &ButtonStyle::Tool,
            ItemKind::RoundButton => &ButtonStyle::Round,
            _ => &ButtonStyle::Push,
        },
        B::DialogButton => &ButtonStyle::Dialog,
        B::DelayButton => &ButtonStyle::Delay,
        B::CheckBox => &Toggle {
            decoration: 30.0,
            style: ToggleStyle::Check,
        },
        B::RadioButton => &Toggle {
            decoration: 30.0,
            style: ToggleStyle::Radio,
        },
        B::Switch => &Toggle {
            decoration: 50.0,
            style: ToggleStyle::Switch,
        },
        B::SpinBox => &super::spin::SpinBox(88.0),
        B::DoubleSpinBox => &super::spin::SpinBox(120.0),
        B::ScrollBar => &ScrollBar { interactive: true },
        B::WheelSelection => match kind {
            ItemKind::PathView => &super::tumbler::TumblerItem(true),
            _ => &super::tumbler::TumblerItem(false),
        },
        B::SwipeView => &views::PageView(PageLayout::Swipe),
        B::StackView => &views::PageView(PageLayout::Stack),
        B::ListSelection => match kind {
            ItemKind::StandardListView => &views::Rows(RowLayout::StandardList),
            ItemKind::GridView => &views::Rows(RowLayout::Grid),
            _ => &views::Rows(RowLayout::List),
        },
        B::TreeView => &views::Rows(RowLayout::Tree),
        B::TableSelection => &views::Rows(RowLayout::Table),
        B::SplitView => &views::SplitView,
        B::CalendarSelection => &super::calendar::Calendar,
        B::TabGroup => match kind {
            ItemKind::TabWidget => &super::selection::Tabs { standalone: false },
            _ => &super::selection::Tabs { standalone: true },
        },
        B::IndexedSelection => &super::page_indicator::PageIndicator,
        B::SwipeDelegate => &SwipeDelegate,
        B::MenuItem => &super::menu::MenuEntry(super::menu::MenuRole::Action),
        B::AnimatedImage => &Image { animated: true },
        B::TextEntry | B::MultilineEntry => &TextInput,
        B::Action
        | B::ActionGroup
        | B::ButtonGroup
        | B::Clock
        | B::ColorPickerPopup
        | B::ComboPopup
        | B::DatePickerPopup
        | B::Delegate
        | B::Display
        | B::DragDrop
        | B::FontPickerPopup
        | B::Gesture
        | B::Internal
        | B::Layout
        | B::Media
        | B::Menu
        | B::Part
        | B::Platform
        | B::Pointer
        | B::Scene
        | B::SecondaryWindow
        | B::StackPage
        | B::StandardButton
        | B::TimePickerPopup
        | B::Viewport => structural_item(kind),
    }
}

fn structural_item(kind: ItemKind) -> &'static dyn TypedItem {
    match kind {
        ItemKind::SceneView3D => &SceneView3D,
        ItemKind::Path => &Draw(ItemPaint::Vector),
        ItemKind::ColorPlane => &super::slider::ColorPlane,
        ItemKind::ColorPreview => &super::paint_node::ColorPreview,
        ItemKind::GridLayout => &container::Grid,
        ItemKind::LoaderCandidate => &container::Loader(false),
        ItemKind::Pane => &container::Pane(ItemPaint::Pane),
        ItemKind::ControlFrame => &container::Pane(ItemPaint::ControlFrame),
        ItemKind::ScrollView => &container::ScrollView(ScrollContainer::ScrollView),
        ItemKind::Flickable => &container::ScrollView(ScrollContainer::Flickable),
        ItemKind::ToolSeparator => &container::ToolSeparator,
        ItemKind::Tooltip => &overlays::Deferred(DeferredLayout::Tooltip),
        ItemKind::ToolBar => &const { LineOrFlow::new(ContentLayout::ToolBar, ItemPaint::Boxed) },
        ItemKind::MenuBar => {
            &const { LineOrFlow::new(ContentLayout::Line(Axis::Horizontal), ItemPaint::MenuBar) }
        }
        ItemKind::HorizontalLayout => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Horizontal),
                    ItemPaint::Container(ContainerPaint::Horizontal),
                )
            }
        }
        ItemKind::VerticalLayout => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Vertical),
                    ItemPaint::Container(ContainerPaint::Vertical),
                )
            }
        }
        ItemKind::HorizontalBox => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Horizontal),
                    ItemPaint::Container(ContainerPaint::BoxOrFlow),
                )
            }
        }
        ItemKind::VerticalBox => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Line(Axis::Vertical),
                    ItemPaint::Container(ContainerPaint::BoxOrFlow),
                )
            }
        }
        ItemKind::FlowLayout => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Flow,
                    ItemPaint::Container(ContainerPaint::BoxOrFlow),
                )
            }
        }
        ItemKind::FlexboxLayout => {
            &const {
                LineOrFlow::new(
                    ContentLayout::Flex,
                    ItemPaint::Container(ContainerPaint::BoxOrFlow),
                )
            }
        }
        ItemKind::DialogButtonBox => {
            &const { LineOrFlow::new(ContentLayout::DialogButtons, ItemPaint::Default) }
        }
        ItemKind::DynamicContainer | ItemKind::PageHeader | ItemKind::PageFooter => {
            &const { LineOrFlow::new(ContentLayout::Line(Axis::Vertical), ItemPaint::Default) }
        }
        ItemKind::SwipeContent | ItemKind::SwipeLeft | ItemKind::SwipeRight => {
            &const { LineOrFlow::new(ContentLayout::Line(Axis::Horizontal), ItemPaint::Default) }
        }
        ItemKind::RangeThumb | ItemKind::ContextMenuArea => {
            &FocusItem(ItemPaint::Default, HitBehavior::Normal)
        }
        ItemKind::WindowMoveArea => &PointerItem(HitBehavior::WindowMove),
        ItemKind::TouchArea => &PointerItem(HitBehavior::TouchArea),
        ItemKind::Rectangle | ItemKind::ControlBackground => &Rectangle,
        ItemKind::TableRow => &views::TableRow,
        ItemKind::TableColumn
        | ItemKind::TreeRow
        | ItemKind::ItemDelegate
        | ItemKind::ScrollBarTrack
        | ItemKind::ScrollBarThumb => &Draw(ItemPaint::ViewportPart),
        ItemKind::Empty => &Draw(ItemPaint::Container(ContainerPaint::Empty)),
        ItemKind::Row => &container::Row,
        ItemKind::Column => &Draw(ItemPaint::Container(ContainerPaint::Column)),
        ItemKind::ButtonContent => &Draw(ItemPaint::Container(ContainerPaint::ButtonContent)),
        ItemKind::ProgressTrack => &Draw(ItemPaint::Part(PartPaint::ProgressTrack)),
        ItemKind::ProgressFill => &Draw(ItemPaint::Part(PartPaint::ProgressFill)),
        ItemKind::ScrollTrack => &Draw(ItemPaint::Part(PartPaint::ScrollTrack)),
        ItemKind::ScrollThumb => &Draw(ItemPaint::Part(PartPaint::ScrollThumb)),
        ItemKind::SwitchThumb => &Draw(ItemPaint::Part(PartPaint::SwitchThumb)),
        ItemKind::DragArea => &super::drag::DragArea(super::drag::DragRole::Source),
        ItemKind::DropArea => &super::drag::DragArea(super::drag::DragRole::Target),
        ItemKind::StandardListItem => &Draw(ItemPaint::StandardListItem),
        ItemKind::CalendarCells => &super::parts::CalendarCells,
        ItemKind::SplitHandle => &super::parts::SplitHandle,
        ItemKind::ProgressIndicator => &super::parts::Progress,
        ItemKind::Text => &Text::Plain,
        ItemKind::Label => &Text::Label,
        ItemKind::ScrollIndicator => &ScrollBar { interactive: false },
        ItemKind::ListRow => &views::Rows(RowLayout::Row),
        ItemKind::MediaPlayer => &Media,
        ItemKind::BusyIndicator | ItemKind::Spinner => &Indicator,
        ItemKind::DayOfWeekRow | ItemKind::WeekNumberColumn => &super::calendar::Calendar,
        ItemKind::Page => &super::page::Page,
        ItemKind::Menu => &super::menu::Menu,
        ItemKind::MenuSeparator => &super::menu::MenuEntry(super::menu::MenuRole::Separator),
        ItemKind::Image | ItemKind::Sprite2D => &Image { animated: false },
        ItemKind::TileMap2D => &TileMap,
        ItemKind::Camera2D => &Camera2D,
        ItemKind::Area2D => &Area2D,
        _ => &DefaultItem,
    }
}
