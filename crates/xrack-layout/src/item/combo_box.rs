use super::{
    ArrangeContext, ControlPartPlacement, ItemAction, ItemEvent, ItemPaint, ItemRef,
    MeasureContext, TypedItem,
};
use crate::{ComboGeometry, Rect, grid::Placement};
use xrack_runtime::ControlAction;
use xrack_runtime::ItemKind;

pub(super) use xrack_runtime::items::ComboBox;

impl TypedItem for ComboBox {
    type Properties = xrack_runtime::ComboBoxProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.with_properties(self, |cx, props| {
            use super::visual::Editor;
            cx.editor(Editor::Combo {
                editable: props.editable,
                open: cx.input.choice_is_open_for(cx.path),
            })
        })
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn reserves_pointer_drag(&self, node: &xrack_runtime::Node) -> bool {
        xrack_runtime::combo_editable(node)
    }

    fn focusable(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.with_properties(self, |cx, props| {
            let size = ComboGeometry::preferred_size(cx.node, props, cx.available, cx.layout);
            cx.intrinsic(size)
        })
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        if cx.node.children.is_empty() {
            return None;
        }
        let geometry = ComboGeometry::for_control(cx.node, cx.bounds, cx.direction);
        let direction = cx.direction;
        let empty = Rect::new(cx.bounds.x, cx.bounds.y, 0.0, 0.0);
        Some(cx.control_children(|child| {
            Some(match child.kind {
                ItemKind::ComboIndicator => {
                    ControlPartPlacement::Plain(geometry.indicator_bounds(child))
                }
                ItemKind::ComboPopup => ControlPartPlacement::Plain(empty),
                ItemKind::ComboContent => {
                    ControlPartPlacement::Clipped(geometry.label_bounds(direction))
                }
                _ => return None,
            })
        }))
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::Combo
    }

    fn event(&self, item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        let props = self.properties(item.node)?;
        match event {
            ItemEvent::ChoiceTrigger { press, release } => {
                if props.editable {
                    let geometry = ComboGeometry::for_control(
                        item.node,
                        item.local_rect(),
                        item.layout.layout_direction,
                    );
                    let (press, release) = press.zip(release)?;
                    if !geometry.trigger.contains(press) || !geometry.trigger.contains(release) {
                        return None;
                    }
                }
                Some(ItemAction::OpenChoice)
            }
            ItemEvent::ChoiceSelected(index) => {
                Some(ItemAction::Control(ControlAction::Select(index)))
            }
            _ => None,
        }
    }
}
