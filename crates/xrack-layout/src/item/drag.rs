use super::{ItemPaint, TypedItem};
use xrack_runtime::Node;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragRole {
    Source,
    Target,
}

pub(crate) fn role(node: &Node) -> Option<DragRole> {
    super::item(node.kind).drag_role()
}

pub(super) struct DragArea(pub(super) DragRole);

impl TypedItem for DragArea {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        let mut plan = cx.plain();
        plan.overlay.outline =
            matches!(self.0, DragRole::Target) && cx.input.is_drop_target(cx.node, cx.path);
        plan
    }

    fn drag_role(&self) -> Option<DragRole> {
        Some(self.0)
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        match self.0 {
            DragRole::Target => ItemPaint::DropArea,
            DragRole::Source => ItemPaint::Default,
        }
    }
}
