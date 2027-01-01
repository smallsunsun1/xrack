//! Accumulate physical damage regions and generate direct solid updates.

use super::*;

impl DamageRect {
    pub(super) fn from_rect(rect: Rect) -> Self {
        Self {
            x: rect.x as u32,
            y: rect.y as u32,
            width: rect.width as u32,
            height: rect.height as u32,
        }
    }

    pub(crate) fn as_rect(self) -> Rect {
        Rect::new(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

impl Default for DamageRegions {
    fn default() -> Self {
        Self {
            rects: [DamageRect::default(); MAX_REGIONS],
            len: 0,
            max_height: 0,
            merged_to_fit: false,
        }
    }
}

impl DamageRegions {
    pub fn rectangles(&self) -> &[DamageRect] {
        &self.rects[..self.len]
    }

    pub(super) fn intersects(&self, extent: Rect) -> bool {
        self.rectangles()
            .iter()
            .any(|rect| overlap(rect.as_rect(), extent))
    }

    pub(super) fn extend(&mut self, other: &Self) -> bool {
        self.merged_to_fit |= other.merged_to_fit;
        other
            .rectangles()
            .iter()
            .all(|rect| self.insert(rect.as_rect()))
    }

    pub(super) fn extend_or_union(&mut self, other: &Self) {
        if self.extend(other) {
            return;
        }
        let extent = self
            .rectangles()
            .iter()
            .chain(other.rectangles())
            .map(|rect| rect.as_rect())
            .reduce(shadow::union)
            .unwrap_or_default();
        *self = Self::default();
        self.insert(extent);
    }

    // Keep crossing strokes disjoint. Replacing an intersection by its
    // bounding box can turn two one-pixel lines into a full-window redraw.
    pub(super) fn insert_local(&mut self, extent: Rect) -> bool {
        if !shadow::nonempty(extent) {
            return true;
        }
        if self.len >= 16 {
            return false;
        }
        if let Some(cover) = self
            .rectangles()
            .iter()
            .map(|r| r.as_rect().intersect(extent))
            .find(|&r| shadow::nonempty(r))
        {
            return uncovered(extent, cover).all(|piece| self.insert_local(piece));
        }
        self.insert(extent)
    }

    // Restart when a union grows. That union may reach an earlier rectangle.
    pub(super) fn insert(&mut self, mut extent: Rect) -> bool {
        if !shadow::nonempty(extent) {
            return true;
        }
        let mut index = self.first_possible_overlap(extent.y);
        while index < self.len {
            let region = self.rects[index].as_rect();
            if region.y >= extent.y + extent.height {
                break;
            }
            if region.y + region.height <= extent.y {
                index += 1;
                continue;
            }
            if overlap(region, extent) {
                if shadow::union(extent, region) == region {
                    return true;
                }
                extent = shadow::union(extent, region);
                self.remove(index);
                index = self.first_possible_overlap(extent.y);
            } else {
                index += 1;
            }
        }
        if matches!(self.len, COMPACT_REGIONS | MAX_REGIONS) {
            if let Some((neighbor, merged)) = self.neighbor_union(extent) {
                self.remove(neighbor);
                extent = merged;
                self.merged_to_fit = true;
            } else if self.merge_existing_neighbors(extent) {
                self.merged_to_fit = true;
            } else if self.len == MAX_REGIONS {
                return false;
            }
        }
        let region = DamageRect::from_rect(extent);
        let index = self
            .rectangles()
            .partition_point(|rect| (rect.y, rect.x) < (region.y, region.x));
        self.insert_at(index, region);
        true
    }

    fn first_possible_overlap(&self, y: f32) -> usize {
        if self.len < COMPACT_REGIONS {
            return 0;
        }
        // Regions are sorted by y. Even the tallest one in this prefix ends
        // above the new rectangle, so none can take part in the merge.
        self.rectangles()
            .partition_point(|rect| rect.y as f32 + self.max_height as f32 <= y)
    }

    pub(super) fn insert_at(&mut self, index: usize, region: DamageRect) {
        self.rects.copy_within(index..self.len, index + 1);
        self.rects[index] = region;
        self.len += 1;
        self.max_height = self.max_height.max(region.height);
    }

    pub(super) fn remove(&mut self, index: usize) {
        self.len -= 1;
        self.rects.copy_within(index + 1..=self.len, index);
        self.rects[self.len] = DamageRect::default();
    }

    fn neighbor_union(&self, extent: Rect) -> Option<(usize, Rect)> {
        let mut best: Option<(usize, Rect, f32)> = None;
        for (index, neighbor) in self.rectangles().iter().enumerate() {
            let Some(merged) = bounded_union(extent, neighbor.as_rect()) else {
                continue;
            };
            let size = merged.width * merged.height;
            if best.is_some_and(|(_, _, cost)| cost <= size)
                || self
                    .rectangles()
                    .iter()
                    .enumerate()
                    .any(|(other, rect)| index != other && overlap(rect.as_rect(), merged))
            {
                continue;
            }
            best = Some((index, merged, size));
        }
        best.map(|(index, merged, _)| (index, merged))
    }

    fn merge_existing_neighbors(&mut self, incoming: Rect) -> bool {
        let mut best: Option<(usize, usize, Rect, f32)> = None;
        let mut check = |first: usize, second: usize| {
            let Some(merged) =
                bounded_union(self.rects[first].as_rect(), self.rects[second].as_rect())
            else {
                return;
            };
            let size = merged.width * merged.height;
            if best.is_none_or(|(_, _, _, cost)| size < cost)
                && !overlap(merged, incoming)
                && !self.rectangles().iter().enumerate().any(|(index, rect)| {
                    index != first && index != second && overlap(merged, rect.as_rect())
                })
            {
                best = Some((first, second, merged, size));
            }
        };
        for left in 0..self.len - 1 {
            check(left, left + 1);
        }
        // The row order finds horizontal neighbors. Also look along columns
        // without searching all pairs in an overflowing plan.
        let mut columns: [usize; MAX_REGIONS] = std::array::from_fn(|index| index);
        let columns = &mut columns[..self.len];
        columns.sort_unstable_by_key(|&index| (self.rects[index].x, self.rects[index].y));
        for pair in columns.windows(2) {
            check(pair[0], pair[1]);
        }
        let Some((a, b, merged, _)) = best else {
            return false;
        };
        self.remove(a.max(b));
        self.remove(a.min(b));
        self.insert(merged)
    }
}

fn bounded_union(first: Rect, second: Rect) -> Option<Rect> {
    // Small gaps are cheaper to replay than a complete window. Bound both
    // the absolute and relative increase for each merge.
    const MAX_EXTRA_PIXELS: f32 = 256.0;
    let merged = shadow::union(first, second);
    let sum = first.width * first.height + second.width * second.height;
    let extra = merged.width * merged.height - sum;
    (extra <= MAX_EXTRA_PIXELS.min(sum / 3.0)).then_some(merged)
}

impl SolidUpdate {
    pub(super) fn write_pixels(&self, destination: &mut [u8], stride: usize, bgra: bool) {
        let texture_color = |mut color: [u8; 4]| {
            if bgra {
                color.swap(0, 2);
            }
            color
        };
        let fill_pixels = |bytes: &mut [u8], color: [u8; 4]| {
            for pixel in bytes.chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
        };
        let region = self.region;
        let row_bytes = region.width as usize * 4;
        match &self.pixels {
            SolidPixels::Single(color) => {
                let color = texture_color(*color);
                if stride == row_bytes {
                    fill_pixels(destination, color);
                } else {
                    for row in destination.chunks_exact_mut(stride) {
                        fill_pixels(&mut row[..row_bytes], color);
                    }
                }
            }
            SolidPixels::Pieces(fills) => {
                for &(fill, color) in fills {
                    let color = texture_color(color);
                    let left = (fill.x - region.x) as usize * 4;
                    let width = fill.width as usize * 4;
                    let first_row = (fill.y - region.y) as usize;
                    for row in first_row..first_row + fill.height as usize {
                        let start = row * stride + left;
                        fill_pixels(&mut destination[start..start + width], color);
                    }
                }
            }
        }
    }

    pub(super) fn destination<'a>(
        &self,
        texture: &'a wgpu::Texture,
    ) -> wgpu::TexelCopyTextureInfo<'a> {
        let rect = self.region;
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: rect.x,
                y: rect.y,
                z: 0,
            },
            ..texture.as_image_copy()
        }
    }

    pub(super) fn extent(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.region.width,
            height: self.region.height,
            depth_or_array_layers: 1,
        }
    }
}

pub(super) fn split_uncovered(piece: Rect, covered: Rect, rest: &mut Vec<Rect>) {
    rest.extend(uncovered(piece, covered));
}

fn uncovered(piece: Rect, covered: Rect) -> impl Iterator<Item = Rect> {
    let right = covered.x + covered.width;
    let bottom = covered.y + covered.height;
    let pieces = [
        Rect::new(piece.x, piece.y, piece.width, covered.y - piece.y),
        Rect::new(
            piece.x,
            bottom,
            piece.width,
            piece.y + piece.height - bottom,
        ),
        Rect::new(piece.x, covered.y, covered.x - piece.x, covered.height),
        Rect::new(
            right,
            covered.y,
            piece.x + piece.width - right,
            covered.height,
        ),
    ];
    pieces.into_iter().filter(|&piece| shadow::nonempty(piece))
}

pub(super) fn overlap(first: Rect, second: Rect) -> bool {
    shadow::nonempty(first.intersect(second))
}
