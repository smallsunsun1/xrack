use super::{ArrangeContext, ItemPaint, MeasureContext, TypedItem};
use crate::{Size, grid::Placement, progress_fill_bounds, table::PaneClip};
use std::rc::Rc;
use xrack_runtime::ItemKind;
use xrack_runtime::{IndicatorState, Node, indicator_state};

pub(super) fn indicator_paint(node: &Node) -> ItemPaint {
    if node.has_progress_parts() {
        ItemPaint::Default
    } else {
        indicator_state(node).map_or(ItemPaint::Default, ItemPaint::Indicator)
    }
}

pub(super) use xrack_runtime::items::Progress;

impl TypedItem for Progress {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.progress(indicator_state(cx.node).unwrap_or(IndicatorState::Hidden))
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn paint_role(&self, node: &Node) -> ItemPaint {
        ItemPaint::Progress(indicator_state(node).unwrap_or(IndicatorState::Hidden))
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(Size::new(160.0, 10.0))
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        if !cx.node.has_progress_parts() {
            return None;
        }
        let fill = progress_fill_bounds(
            cx.bounds,
            cx.direction,
            indicator_state(cx.node).unwrap_or(IndicatorState::Hidden),
            None,
        );
        Some(
            cx.node
                .children
                .iter()
                .map(|child| {
                    Placement::plain(match child.kind {
                        ItemKind::ProgressTrack => cx.bounds,
                        ItemKind::ProgressFill => fill,
                        _ => cx.layout.absolute_child(child, cx.bounds),
                    })
                })
                .collect(),
        )
    }
}

pub(super) struct CalendarCells;

impl TypedItem for CalendarCells {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.plain()
    }

    fn paint_role(&self, _: &xrack_runtime::Node) -> super::ItemPaint {
        super::ItemPaint::Default
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        let cells = (0..cx.node.children.len()).map(|slot| {
            let bounds = crate::calendar::month_cell(cx.bounds, slot, cx.direction);
            Placement {
                bounds,
                clip: Some(Rc::new(PaneClip {
                    bounds,
                    space: cx.space.clone(),
                })),
                row_children: None,
            }
        });
        Some(cells.collect())
    }
}

pub(super) struct SplitHandle;

impl TypedItem for SplitHandle {
    type Properties = xrack_runtime::CommonProperties;
    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn hit_behavior(&self, _node: &Node) -> super::HitBehavior {
        super::HitBehavior::SplitHandle
    }

    fn focusable(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::SplitHandle
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        let style = (cx.style)();
        use xrack_runtime::{CustomItemRect, Orientation};
        let active = cx.enabled && (cx.input.is_hovered(cx.path) || cx.input.is_focused(cx.path));
        let base = if active { style.hover } else { style.inset };
        let color = cx
            .node
            .color(xrack_runtime::PropertyId::COLOR)
            .unwrap_or(if active { style.focus } else { style.divider });
        let bounds = cx.bounds;
        let orientation = cx.node.orientation();
        let custom = !cx.node.children.is_empty();
        let plan = {
            let mut plan = super::visual::ItemPaintNode::default();
            plan.overlay.outline = !cx.node.children.is_empty() && cx.input.is_focused(cx.path);
            plan
        };
        cx.retain(plan, (custom, orientation, base, color), |paint| {
            paint.clear();
            if custom {
                return;
            }
            paint.fill(bounds, base);
            let (w, h) = (bounds.width, bounds.height);
            let strip = match orientation {
                Orientation::Horizontal => {
                    CustomItemRect::new((w - w.min(2.)) * 0.5, 0., w.min(2.), h)
                }
                Orientation::Vertical => {
                    CustomItemRect::new(0., (h - h.min(2.)) * 0.5, w, h.min(2.))
                }
            };
            paint.fill(strip, color);
        })
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        Some(
            cx.node
                .children
                .iter()
                .map(|_| Placement::plain(cx.bounds))
                .collect(),
        )
    }
}
