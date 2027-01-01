use super::{ArrangeContext, ItemAction, ItemEvent, ItemPaint, ItemRef, MeasureContext, TypedItem};
use crate::{DialGeometry, NavigationKey, Rect, Size, SliderGeometry, grid::Placement};
use xrack_runtime::ItemKind;
use xrack_runtime::{LayoutDirection, Node, Orientation, RangeAction, SliderInterval, SliderRange};

pub(super) use xrack_runtime::items::Slider;

impl TypedItem for Slider {
    type Properties = xrack_runtime::SliderProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.with_properties(self, |cx, props| {
            use super::visual::Content;
            if self.interval {
                let preview = cx
                    .enabled
                    .then(|| cx.input.interval_preview(cx.node, cx.path))
                    .flatten();
                return cx.content(Content::Interval { preview });
            }
            let active = cx.input.pressed.as_ref().is_some_and(|t| t.path == cx.path)
                || cx.input.is_scene_control_pressed(cx.path);
            let preview = if cx.enabled && !props.live {
                cx.input.slider_preview(cx.path)
            } else {
                None
            };
            cx.focus_ring(Content::Slider { active, preview })
        })
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn hit_behavior(&self, _node: &Node) -> super::HitBehavior {
        if self.interval {
            super::HitBehavior::ProxyTarget
        } else {
            super::HitBehavior::Normal
        }
    }

    fn focusable(&self, _node: &Node) -> bool {
        !self.interval
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        let size = match cx.node.orientation() {
            Orientation::Horizontal => Size::new(160.0, 28.0),
            Orientation::Vertical => Size::new(28.0, 160.0),
        };
        cx.intrinsic(size)
    }

    fn arrange(&self, cx: &mut ArrangeContext<'_>) -> Option<Vec<Placement>> {
        cx.with_properties(self, |cx, props| {
            if self.interval {
                return Some(arrange_interval(cx));
            }
            cx.node.control_part(ItemKind::SliderHandle)?;
            let geometry = SliderGeometry::with_layout_direction(cx.bounds, cx.node, cx.direction);
            let range = SliderRange::from_node(cx.node);
            let preview = cx
                .input
                .filter(|_| !props.live)
                .and_then(|input| input.slider_preview(cx.path));
            let fraction =
                preview.map_or_else(|| range.fraction(), |value| range.preview_fraction(value));
            Some(
                cx.node
                    .children
                    .iter()
                    .map(|child| {
                        Placement::plain(if child.kind == ItemKind::SliderHandle {
                            geometry.thumb_bounds(0, fraction)
                        } else {
                            cx.layout.absolute_child(child, cx.bounds)
                        })
                    })
                    .collect(),
            )
        })
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        if self.interval {
            ItemPaint::RangeSlider
        } else {
            ItemPaint::Slider
        }
    }

    fn event(&self, item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        let ItemEvent::Navigate(key) = event else {
            return None;
        };
        let horizontal = item.node.orientation() == Orientation::Horizontal;
        let mirrored = item.layout.layout_direction == LayoutDirection::RightToLeft;
        range_key(key, horizontal, !horizontal, mirrored)
    }
}

pub(super) struct Dial;

impl TypedItem for Dial {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.content(Content::Dial {
            active: cx.input.is_focused(cx.path) || cx.input.is_pressed(cx.path),
        })
    }

    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(Size::new(96.0, 96.0))
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::Dial
    }

    fn contains(&self, item: ItemRef<'_, '_>, point: crate::Point) -> bool {
        DialGeometry::new(item.local_rect(), item.node).contains(point)
    }

    fn event(&self, _item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        match event {
            ItemEvent::Navigate(key) => range_key(key, true, true, false),
            _ => None,
        }
    }
}

pub(super) struct ColorPlane;

impl TypedItem for ColorPlane {
    type Properties = xrack_runtime::CommonProperties;
    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        use super::visual::Content;
        cx.focus_ring(Content::ColorPlane)
    }

    fn reserves_pointer_drag(&self, _node: &xrack_runtime::Node) -> bool {
        true
    }

    fn focusable(&self, _node: &Node) -> bool {
        true
    }

    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::ColorPlane
    }

    fn event(&self, item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        let ItemEvent::Navigate(key) = event else {
            return None;
        };
        let saturation = item
            .node
            .number(xrack_runtime::PropertyId::SATURATION)
            .unwrap_or_default();
        let brightness = item
            .node
            .number(xrack_runtime::PropertyId::BRIGHTNESS)
            .unwrap_or_default();
        let step = 0.01;
        let (x, y) = match key {
            NavigationKey::Left => (saturation - step, brightness),
            NavigationKey::Right => (saturation + step, brightness),
            NavigationKey::Up => (saturation, brightness + step),
            NavigationKey::Down => (saturation, brightness - step),
            _ => return None,
        };
        Some(ItemAction::Range(RangeAction::SetPoint {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
        }))
    }
}

pub(super) fn range_key(
    key: NavigationKey,
    horizontal: bool,
    vertical: bool,
    mirrored: bool,
) -> Option<ItemAction> {
    let action = match key {
        NavigationKey::Left if horizontal && mirrored => RangeAction::Increase,
        NavigationKey::Right if horizontal && mirrored => RangeAction::Decrease,
        NavigationKey::Left if horizontal => RangeAction::Decrease,
        NavigationKey::Right if horizontal => RangeAction::Increase,
        NavigationKey::Down if vertical => RangeAction::Decrease,
        NavigationKey::Up if vertical => RangeAction::Increase,
        NavigationKey::Home => RangeAction::Minimum,
        NavigationKey::End => RangeAction::Maximum,
        _ => return None,
    };
    Some(ItemAction::Range(action))
}

fn arrange_interval(cx: &ArrangeContext<'_>) -> Vec<Placement> {
    let geometry = SliderGeometry::with_layout_direction(cx.bounds, cx.node, cx.direction);
    let interval = SliderInterval::from_node(cx.node);
    let preview = cx
        .input
        .filter(|_| cx.enabled)
        .and_then(|input| input.interval_preview(cx.node, cx.path));
    let fractions = preview.map_or_else(
        || interval.fractions(),
        |(index, fraction)| interval.preview_fractions(index, fraction),
    );
    cx.node
        .children
        .iter()
        .enumerate()
        .map(|(slot, child)| {
            let index = if slot < Node::RANGE_THUMBS {
                Some(slot)
            } else {
                Node::RANGE_HANDLE_PARTS
                    .iter()
                    .position(|kind| *kind == child.kind)
            };
            Placement::plain(index.map_or(Rect::default(), |index| {
                geometry.thumb_bounds(index, fractions[index])
            }))
        })
        .collect()
}
