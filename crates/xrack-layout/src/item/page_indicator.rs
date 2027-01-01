use super::{ItemAction, ItemEvent, ItemPaint, ItemRef, MeasureContext, TypedItem};
use crate::{NavigationKey, input::navigation_axis};
use crate::{Point, Rect, Size};
use xrack_runtime::{ControlAction, page_indicator_step};
use xrack_runtime::{
    LayoutDirection, Node, Orientation, page_indicator_count, page_indicator_index,
};

const MAX_MARKERS: usize = 64;

/// A logical page index and its marker in the current viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageMarker {
    pub index: usize,
    pub center: Point,
    pub diameter: f32,
    pub selected: bool,
}

/// A bounded window of markers. Painting and pointer selection use the same slots.
#[derive(Clone, Copy, PartialEq)]
pub struct PageIndicatorGeometry {
    track: Rect,
    orientation: Orientation,
    mirrored: bool,
    first: usize,
    len: usize,
    count: usize,
    selected: Option<usize>,
    step: f32,
    diameter: f32,
}

impl PageIndicatorGeometry {
    pub fn new(node: &Node, bounds: Rect) -> Option<Self> {
        Self::with_layout_direction(node, bounds, node.layout_direction().unwrap_or_default())
    }

    pub fn with_layout_direction(
        node: &Node,
        bounds: Rect,
        direction: LayoutDirection,
    ) -> Option<Self> {
        let count = page_indicator_count(node);
        if count == 0
            || !bounds.width.is_finite()
            || !bounds.height.is_finite()
            || bounds.width <= 0.0
            || bounds.height <= 0.0
        {
            return None;
        }
        let orientation = node.orientation();
        let (main, cross) = match orientation {
            Orientation::Horizontal => (bounds.width, bounds.height),
            Orientation::Vertical => (bounds.height, bounds.width),
        };
        let (preferred_step, preferred_cross, dot) = sizing(node);
        let capacity = (main / preferred_step).floor().max(1.0) as usize;
        let len = count.min(capacity).min(MAX_MARKERS);
        let step = preferred_step.min(main / len as f32);
        let diameter = dot.min(step).min(cross);
        let selected = page_indicator_index(node);
        let first = selected
            .unwrap_or(0)
            .saturating_sub(len / 2)
            .min(count - len);
        let main = step * len as f32;
        let cross = cross.min(preferred_cross);
        let (width, height) = match orientation {
            Orientation::Horizontal => (main, cross),
            Orientation::Vertical => (cross, main),
        };
        let track = Rect::new(
            bounds.x + (bounds.width - width) * 0.5,
            bounds.y + (bounds.height - height) * 0.5,
            width,
            height,
        );
        Some(Self {
            track,
            orientation,
            mirrored: orientation == Orientation::Horizontal
                && direction == LayoutDirection::RightToLeft,
            first,
            len,
            count,
            selected,
            step,
            diameter,
        })
    }

    pub fn marker_at(&self, point: Point) -> Option<usize> {
        if !self.track.contains(point) {
            return None;
        }
        let distance = match self.orientation {
            Orientation::Horizontal => point.x - self.track.x,
            Orientation::Vertical => point.y - self.track.y,
        };
        let physical_slot = ((distance / self.step) as usize).min(self.len - 1);
        Some(self.first + self.project_slot(physical_slot))
    }

    fn project_slot(&self, slot: usize) -> usize {
        if self.mirrored {
            self.len - 1 - slot
        } else {
            slot
        }
    }

    pub fn markers(&self) -> impl Iterator<Item = PageMarker> + '_ {
        (0..self.len).map(|slot| {
            let index = self.first + slot;
            let distance = self.step * (self.project_slot(slot) as f32 + 0.5);
            let center = match self.orientation {
                Orientation::Horizontal => Point {
                    x: self.track.x + distance,
                    y: self.track.y + self.track.height * 0.5,
                },
                Orientation::Vertical => Point {
                    x: self.track.x + self.track.width * 0.5,
                    y: self.track.y + distance,
                },
            };
            let selected = self.selected == Some(index);
            let edge =
                (slot == 0 && self.first > 0) || (slot + 1 == self.len && index + 1 < self.count);
            let diameter = if edge && !selected && self.len > 1 {
                self.diameter * 0.65
            } else {
                self.diameter
            };
            PageMarker {
                index,
                center,
                diameter,
                selected,
            }
        })
    }

    pub(crate) fn preferred_size(node: &Node) -> Size {
        let (step, cross, _) = sizing(node);
        let main = step * page_indicator_count(node).min(12) as f32;
        match node.orientation() {
            Orientation::Horizontal => Size::new(main, cross),
            Orientation::Vertical => Size::new(cross, main),
        }
    }
}

fn sizing(node: &Node) -> (f32, f32, f32) {
    let dot = node
        .field(xrack_runtime::fields::page_indicator::DOT_SIZE)
        .and_then(xrack_runtime::Dimension::pixels)
        .unwrap_or(8.0)
        .clamp(2.0, 32.0);
    let spacing = node
        .field(xrack_runtime::fields::page_indicator::SPACING)
        .and_then(xrack_runtime::Dimension::pixels)
        .unwrap_or(8.0)
        .clamp(0.0, 48.0);
    let (min_step, min_cross) = if node
        .page_indicator_properties()
        .is_some_and(|p| p.interactive)
    {
        (18.0, 22.0)
    } else {
        (6.0, 16.0)
    };
    (
        (dot + spacing).max(min_step),
        (dot + 6.0).max(min_cross),
        dot,
    )
}

impl PageMarker {
    fn tint_index(self, hovered: Option<usize>) -> usize {
        if self.selected {
            1
        } else if Some(self.index) == hovered {
            2
        } else {
            0
        }
    }
}

pub(super) struct PageIndicator;

impl TypedItem for PageIndicator {
    type Properties = xrack_runtime::PageIndicatorProperties;
    fn size_policy(&self, _node: &xrack_runtime::Node) -> super::SizePolicy {
        super::SizePolicy::INTRINSIC_HEIGHT
    }

    fn focusable(&self, node: &Node) -> bool {
        node.page_indicator_properties()
            .is_some_and(|p| p.interactive)
            && page_indicator_count(node) != 0
    }

    fn event(&self, item: ItemRef<'_, '_>, event: ItemEvent) -> Option<ItemAction> {
        let key = match event {
            ItemEvent::HitTest(point) => {
                if !self.focusable(item.node) {
                    return Some(ItemAction::SkipHit);
                }
                let marker = PageIndicatorGeometry::with_layout_direction(
                    item.node,
                    item.local_rect(),
                    item.layout.layout_direction,
                )
                .and_then(|geometry| geometry.marker_at(point));
                return Some(marker.map_or(ItemAction::SkipHit, |index| {
                    ItemAction::Control(ControlAction::Select(index))
                }));
            }
            ItemEvent::Navigate(key) => key,
            _ => return None,
        };
        let node = item.node;
        let last = page_indicator_count(node).checked_sub(1)?;
        let current = page_indicator_index(node);
        let vertical = node.orientation() == Orientation::Vertical;
        let direction = item.layout.layout_direction;
        let (previous, next) = navigation_axis(vertical, direction);
        let index = match key {
            NavigationKey::Home => 0,
            NavigationKey::End => last,
            key if key == previous => page_indicator_step(node, false)?,
            key if key == next => page_indicator_step(node, true)?,
            _ => return None,
        };
        (current != Some(index)).then_some(ItemAction::Control(ControlAction::Select(index)))
    }
    fn paint_role(&self, _node: &xrack_runtime::Node) -> ItemPaint {
        ItemPaint::PageIndicator
    }

    fn paint(&self, cx: super::PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        cx.with_properties(self, |cx, props| {
            let style = (cx.style)();
            let geometry = PageIndicatorGeometry::with_layout_direction(
                cx.node,
                Rect::new(0., 0., cx.bounds.width, cx.bounds.height),
                cx.direction,
            );
            let hovered = geometry.and_then(|g| {
                (cx.enabled && cx.input.is_hovered(cx.path))
                    .then(|| {
                        g.markers()
                            .find(|m| cx.input.page_marker_hovered(cx.path, m.index))
                            .map(|m| m.index)
                    })
                    .flatten()
            });
            let tints = if cx.enabled {
                [
                    props.color.unwrap_or(style.border),
                    props.current_color.unwrap_or(style.accent),
                    style.text,
                ]
            } else {
                [style.disabled, style.disabled_text, style.text]
            };
            let plan = cx.focus_ring(super::visual::Content::Empty);
            cx.retain(plan, (geometry, hovered, tints), |paint| {
                let Some(geometry) = geometry else {
                    paint.clear();
                    return;
                };
                let mut groups = [Vec::new(), Vec::new(), Vec::new()];
                for m in geometry.markers() {
                    let i = m.tint_index(hovered);
                    groups[i].push([m.center.x, m.center.y, m.diameter * 0.5]);
                }
                paint.replace_drawings(groups.into_iter().zip(tints).filter_map(
                    |(circles, color)| {
                        (!circles.is_empty())
                            .then_some(xrack_runtime::CustomItemDrawing::Circles { circles, color })
                    },
                ));
            })
        })
    }

    fn measure(&self, cx: &mut MeasureContext<'_>) -> crate::linear::Metrics {
        cx.intrinsic(crate::PageIndicatorGeometry::preferred_size(cx.node))
    }
}
