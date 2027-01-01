//! Batch disjoint paint operations while respecting intersecting regions.

use super::*;

pub(crate) fn batch_order(item: &Primitive<'_>) -> usize {
    match item {
        Primitive::Rectangle(rect) => usize::from(rect.rounded()),
        // A run has no single reorder bound. It joins its neighbors in
        // source order without sorting across any intervening content.
        Primitive::SquareRun(_) => 0,
        Primitive::OpacityBackground(_) | Primitive::RoundedSurface { .. } => 1,
        Primitive::Image {
            quad: Some(QuadBounds::Antialiased { .. }),
            ..
        } => 3,
        Primitive::Image { quad: Some(_), .. } | Primitive::Icon { .. } => 2,
        Primitive::Image { .. } => 4,
        _ => 5,
    }
}

pub(super) fn edge_reach(dpi: f32) -> f32 {
    0.5 / dpi + 1.0 / 64.0
}

fn reorder_bounds(item: &Primitive<'_>, transform: CanvasTransform, fringe: f32) -> Option<Rect> {
    let (bounds, antialiased) = match item {
        Primitive::Rectangle(rect) => (rect.square_bounds()?, rect.uses_mask()),
        // A surface clips its own raster, unlike a retained atlas tile. Use
        // the full shape (including the AA fringe) as a conservative barrier.
        Primitive::RoundedSurface { bounds, .. } => (*bounds, true),
        Primitive::Image {
            bounds,
            clip,
            colorize: crate::image_colorize::Colorize::Original,
            ..
        } => (clip.map_or(*bounds, |clip| bounds.intersect(clip)), true),
        Primitive::Icon {
            bounds,
            tint: None,
            enabled: true,
            ..
        } => (*bounds, true),
        Primitive::Label { clip, .. }
        | Primitive::Text {
            cell_clip: Some(clip),
            ..
        } => (*clip, true),
        _ => return None,
    };
    let bounds = transform.map_rect(bounds);
    (bounds.width > 0.0
        && bounds.height > 0.0
        && [bounds.x, bounds.y, bounds.width, bounds.height]
            .into_iter()
            .all(f32::is_finite))
    .then(|| {
        if antialiased {
            sampled_bounds(bounds, fringe)
        } else {
            bounds
        }
    })
}

pub(super) fn sampled_bounds(bounds: Rect, fringe: f32) -> Rect {
    let bounds = bounds.inset(-fringe);
    // The render target has one sample at the center of each pixel.
    // Intersecting fringes only prevent reordering if they reach the same sample.
    let left = (bounds.x - 0.5).ceil();
    let top = (bounds.y - 0.5).ceil();
    let right = (bounds.x + bounds.width - 0.5).floor() + 1.0;
    let bottom = (bounds.y + bounds.height - 0.5).floor() + 1.0;
    Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

pub(super) fn overlaps(first: Rect, second: Rect) -> bool {
    let overlap = first.intersect(second);
    overlap.width > 0.0 && overlap.height > 0.0
}

impl PaintRegions {
    pub(super) fn add(&mut self, bounds: Rect) {
        const MAX_REGIONS: usize = 32;
        let at_limit = self.bounds.len() == MAX_REGIONS;
        if let Some(last) = self.bounds.last_mut() {
            let bottom = last.y + last.height;
            if at_limit || bounds.y < bottom && last.y < bounds.y + bounds.height {
                *last = crate::shadow::union(*last, bounds);
                return;
            }
            self.earlier_bottom = Some(self.earlier_bottom.map_or(bottom, |y| y.max(bottom)));
        }
        self.bounds.push(bounds);
    }

    pub(super) fn overlaps(&self, bounds: Rect) -> bool {
        self.bounds.split_last().is_some_and(|(&latest, earlier)| {
            // In paint order a table usually advances one row at a time.
            // Skip older rows when all of them end above this draw.
            overlaps(latest, bounds)
                || (self.earlier_bottom.is_some_and(|y| y > bounds.y)
                    && earlier.iter().any(|&clip| overlaps(clip, bounds)))
        })
    }

    pub(super) fn clear(&mut self) {
        self.bounds.clear();
        self.earlier_bottom = None;
    }
}

pub(super) fn reorder_disjoint(items: &mut [Primitive<'_>], transform: CanvasTransform, dpi: f32) {
    let mut start = 0;
    let mut envelopes: [PaintRegions; 6] = Default::default();
    let mut highest_order = 0;
    let mut mixed = false;
    let fringe = edge_reach(dpi);
    for index in 0..items.len() {
        let order = batch_order(&items[index]);
        let bounds = reorder_bounds(&items[index], transform, fringe);
        // Moving a draw to an earlier batch must cross only disjoint draws.
        // Unknown paint extents and intersections end the sortable segment.
        if bounds.is_none_or(|bounds| {
            envelopes[order + 1..]
                .iter()
                .any(|later| later.overlaps(bounds))
        }) {
            if mixed {
                items[start..index].sort_by_key(batch_order);
            }
            start = index;
            envelopes.iter_mut().for_each(PaintRegions::clear);
            highest_order = 0;
            mixed = false;
        }
        if let Some(bounds) = bounds {
            mixed |= order < highest_order;
            highest_order = highest_order.max(order);
            // Keep disjoint rows separate so their combined bounding box does
            // not cover the empty space in the current row.
            envelopes[order].add(bounds);
        } else {
            start = index + 1;
        }
    }
    if mixed {
        items[start..].sort_by_key(batch_order);
    }
}
