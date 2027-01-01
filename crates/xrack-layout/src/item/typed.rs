//! A single object-safe interface. Only the concrete control needs to know
//! which fields it borrows. Structural callbacks need no field lookup.
use super::{
    ArrangeContext, HitBehavior, ItemAction, ItemEvent, ItemLayout, ItemPaint, ItemRef,
    LayoutServices, MeasureContext, Metrics, Node, PaintUpdate, Placement, Point, Rect, Size,
    SizePolicy, drag, menu, visual,
};
use crate::linear::AxisInfo;
use xrack_runtime::{ItemMismatch, ItemSchema, LogLevel};

/// The layout engine calls the same four methods that controls implement.
/// The associated type is used only by the concrete implementation, so a
/// heterogeneous registry can return a plain `&dyn TypedItem`.
pub(crate) trait TypedItem {
    type Properties: ItemSchema<Self>
    where
        Self: Sized;

    #[inline]
    fn properties<'n>(&self, node: &'n Node) -> Option<&'n Self::Properties>
    where
        Self: Sized,
    {
        Self::Properties::try_props(self, node)
            .inspect_err(|error| report(*error))
            .ok()
    }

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
    fn paint(&self, cx: PaintUpdate<'_>) -> visual::ItemPaintNode;

    /// Cheap classification for input, layout, damage and batch admission.
    /// Every family must choose a role, including structural items.
    fn paint_role(&self, node: &Node) -> ItemPaint;

    fn event(&self, _item: ItemRef<'_, '_>, _event: ItemEvent) -> Option<ItemAction> {
        None
    }
}

#[cold]
fn report(error: ItemMismatch) {
    xrack_runtime::log_ui(
        LogLevel::Error,
        &error.to_string(),
        "TypedItem",
        file!(),
        line!() as usize,
        0,
    );
}

// Resolve against the node already in this context. The fallback is local
// to the operation, and is never needed by controls using only common inputs.
impl MeasureContext<'_> {
    #[inline]
    pub(super) fn with_properties<D: TypedItem>(
        &mut self,
        descriptor: &D,
        run: impl FnOnce(&mut Self, &D::Properties) -> Metrics,
    ) -> Metrics {
        let Some(props) = descriptor.properties(self.node) else {
            let axis = AxisInfo::fixed(0.);
            return Metrics { x: axis, y: axis };
        };
        run(self, props)
    }
}

impl ArrangeContext<'_> {
    #[inline]
    pub(super) fn with_properties<D: TypedItem>(
        &mut self,
        descriptor: &D,
        run: impl FnOnce(&mut Self, &D::Properties) -> Option<Vec<Placement>>,
    ) -> Option<Vec<Placement>> {
        let Some(props) = descriptor.properties(self.node) else {
            return Some(Vec::new());
        };
        run(self, props)
    }
}

impl PaintUpdate<'_> {
    #[inline]
    pub(super) fn with_properties<D: TypedItem>(
        self,
        descriptor: &D,
        run: impl FnOnce(Self, &D::Properties) -> visual::ItemPaintNode,
    ) -> visual::ItemPaintNode {
        let Some(props) = descriptor.properties(self.node) else {
            return visual::ItemPaintNode {
                children: visual::Children::Hidden,
                ..Default::default()
            };
        };
        run(self, props)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::{
        ComboBoxProperties, ItemKind, TextProperties,
        items::{ComboBox, Text},
    };
    #[test]
    fn every_declared_receiver_uses_object_safe_dispatch() {
        fn exercise(descriptor: &dyn TypedItem, node: &Node) {
            let bounds = Rect::new(0., 0., 160., 48.);
            let layout =
                super::super::LayoutNode::leaf(node, bounds, bounds, true, true, None, 14.);
            let item = ItemRef {
                node,
                layout: &layout,
            };
            let _ = descriptor.paint_role(node);
            let _ = descriptor.event(item, ItemEvent::HitTest(Point::default()));
        }
        for kind in ItemKind::language_items() {
            exercise(crate::item::item(kind), &Node::new(kind, None));
        }
    }

    #[test]
    fn descriptors_reject_wrong_kind_even_with_the_same_storage_layout() {
        let label = Node::new(ItemKind::Label, None);
        assert!(TextProperties::try_props(&Text::Label, &label).is_ok());
        assert_eq!(
            TextProperties::try_props(&Text::Plain, &label).unwrap_err(),
            ItemMismatch {
                expected: ItemKind::Text,
                actual: ItemKind::Label
            }
        );
        assert!(ComboBoxProperties::try_props(&ComboBox, &label).is_err());
        assert!(ComboBox.properties(&label).is_none());
        assert!(Text::Plain.properties(&label).is_none());
        assert!(Text::Label.properties(&label).is_some());
    }
}
