//! The share of each pixel that outlines cover, worked out on the CPU: what
//! a clip that is no box, or a thin fill, takes its edge from.
//!
//! Each edge adds, row by row, the signed area it sweeps to its right into
//! the cells it crosses, so that a cell's winding is the sum of what the
//! cells up to it in its row hold - the accumulation of font-rs and of
//! FreeType's smooth rasterizer. The rows are resolved top to bottom from
//! the edges that cross each, into one row of cells and a bit for each cell
//! an edge touched: the touched cells are summed in order, and the cells
//! between two of them cost a fill and no arithmetic. An edge pixel gets the
//! exact area of the polygon inside it; where two contours cross in one
//! pixel their areas add before the fill rule folds them.

use crate::FillRule;

/// One part in this many of a pixel is what an outline's points are
/// rounded to before they are rasterized, so that an outline can be told
/// from another by its points.
pub(crate) const SUBPIXELS: f32 = 256.0;

/// An edge from its top to its bottom: `x` and `y` at the top, the change
/// in x a unit of y, and 1 if it was drawn downwards, -1 if upwards.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    x: f32,
    y: f32,
    bottom: f32,
    slope: f32,
    down: f32,
}

impl Edge {
    fn at(&self, y: f32) -> f32 {
        self.x + (y - self.y) * self.slope
    }
}

/// One row being resolved: its area by cell, which cells hold any, and the
/// first and last word of `touched` set.
struct Row<'a> {
    width: usize,
    area: &'a mut [f32],
    touched: &'a mut [u64],
    words: [usize; 2],
}

impl Row<'_> {
    /// Adds the piece of an edge inside the row: from `xa` at its top to
    /// `xb` at its bottom, `area` the height it spans there, signed. What
    /// lies left of the mask counts for every cell of the row, what lies
    /// right of it for none.
    fn span(&mut self, xa: f32, xb: f32, area: f32) {
        let width = self.width as f32;
        let (lo, hi) = if xa <= xb { (xa, xb) } else { (xb, xa) };
        if lo >= width {
            return;
        }
        if hi <= 0.0 {
            return self.add(0, area);
        }
        if lo < 0.0 {
            let outside = lo / (lo - hi);
            self.add(0, area * outside);
            let (xa, xb) = if xa < xb { (0.0, xb) } else { (xa, 0.0) };
            return self.span(xa, xb, area * (1.0 - outside));
        }
        if hi > width {
            let inside = (width - lo) / (hi - lo);
            let (xa, xb) = if xa < xb { (xa, width) } else { (width, xb) };
            return self.span(xa, xb, area * inside);
        }
        let first = lo.floor();
        let end = hi.ceil();
        let (cell, last) = (first as usize, end as usize);
        if last <= cell + 1 {
            // Inside one cell: what is right of the edge's middle is the cell's.
            let middle = 0.5 * (lo + hi) - first;
            self.add(cell, area * (1.0 - middle));
            self.add(cell + 1, area * middle);
            return;
        }
        // Across cells the edge's height is spread evenly along x: a
        // triangle in the first and the last cell, a trapezoid in between.
        let per_cell = (hi - lo).recip();
        let enters = 1.0 - (lo - first);
        let leaves = hi - (end - 1.0);
        let head = 0.5 * per_cell * enters * enters;
        let tail = 0.5 * per_cell * leaves * leaves;
        self.add(cell, area * head);
        if last == cell + 2 {
            self.add(cell + 1, area * (1.0 - head - tail));
        } else {
            let second = per_cell * (enters + 0.5);
            self.add(cell + 1, area * (second - head));
            for between in cell + 2..last - 1 {
                self.add(between, area * per_cell);
            }
            let before_last = second + (last - cell - 3) as f32 * per_cell;
            self.add(last - 1, area * (1.0 - before_last - tail));
        }
        self.add(last, area * tail);
    }

    fn add(&mut self, cell: usize, area: f32) {
        if cell < self.width && area != 0.0 {
            self.area[cell] += area;
            let word = cell / 64;
            self.touched[word] |= 1 << (cell % 64);
            self.words = [self.words[0].min(word), self.words[1].max(word)];
        }
    }
}

/// The edges added, and what resolving them reuses: the edges crossing the
/// row, the row's area by cell and which cells hold any. The buffers are
/// kept from one mask to the next.
#[derive(Debug, Default)]
pub(crate) struct Coverage {
    width: usize,
    height: usize,
    edges: Vec<Edge>,
    // Resolving: the edges by the row they start in, and those crossing it.
    starts: Vec<u32>,
    order: Vec<Edge>,
    active: Vec<Edge>,
    area: Vec<f32>,
    touched: Vec<u64>,
    /// A contour's points on their way in, kept for the next.
    pub(crate) points: Vec<[f32; 2]>,
}

impl Coverage {
    /// Starts a mask of another size, with nothing added.
    pub(crate) fn reset(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.edges.clear();
        // Resolving leaves every cell and bit as it found them: clear.
        if self.area.len() < width {
            self.area.resize(width, 0.0);
            self.touched.resize(width.div_ceil(64), 0);
        }
    }

    /// Adds a closed contour, its points in pixels from the mask's corner.
    pub(crate) fn contour(&mut self, points: &[[f32; 2]]) {
        let Some(&last) = points.last() else {
            return;
        };
        let mut from = last;
        for &to in points {
            self.edge(from, to);
            from = to;
        }
    }

    /// Adds one edge: rows above and below the mask take nothing from it.
    fn edge(&mut self, [x0, y0]: [f32; 2], [x1, y1]: [f32; 2]) {
        if y0 == y1 || !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return;
        }
        // Downwards the edge has what is inside to its right counted up.
        let (down, (xa, ya), (xb, yb)) = if y0 < y1 {
            (1.0, (x0, y0), (x1, y1))
        } else {
            (-1.0, (x1, y1), (x0, y0))
        };
        if yb <= 0.0 || ya >= self.height as f32 {
            return;
        }
        self.edges.push(Edge {
            x: xa,
            y: ya,
            bottom: yb,
            slope: (xb - xa) / (yb - ya),
            down,
        });
    }

    /// Folds what was added by `rule` into coverage and adds it to `mask`,
    /// `width` bytes a row, up to full: outlines resolved one after another
    /// come to their union, each under its own rule, and two that share an
    /// edge leave no seam along it. Leaves nothing added.
    pub(crate) fn resolve(&mut self, rule: FillRule, mask: &mut [u8]) {
        debug_assert_eq!(mask.len(), self.width * self.height);
        let covered = |winding: f32| -> u8 {
            let winding = winding.abs();
            let share = match rule {
                FillRule::NonZero => winding.min(1.0),
                FillRule::EvenOdd => {
                    let folded = winding % 2.0;
                    if folded > 1.0 { 2.0 - folded } else { folded }
                }
            };
            (share * 255.0 + 0.5) as u8
        };
        let fill = |cells: &mut [u8], coverage: u8| match coverage {
            0 => {}
            255 => cells.fill(255),
            _ => cells
                .iter_mut()
                .for_each(|cell| *cell = cell.saturating_add(coverage)),
        };
        // Top to bottom, an edge joining the rows it crosses as they come:
        // gathered by the row it starts in with a counting sort.
        let row_of = |edge: &Edge| edge.y.max(0.0) as usize;
        self.starts.clear();
        self.starts.resize(self.height + 1, 0);
        for edge in &self.edges {
            self.starts[row_of(edge) + 1] += 1;
        }
        for row in 0..self.height {
            self.starts[row + 1] += self.starts[row];
        }
        self.order.clear();
        self.order.resize(self.edges.len(), Edge::default());
        for edge in &self.edges {
            let at = &mut self.starts[row_of(edge)];
            self.order[*at as usize] = *edge;
            *at += 1;
        }
        // Filling moved each row's start to its end: its edges are those before.
        let height = self.height as f32;
        let mut next = 0;
        for (row, line) in mask.chunks_exact_mut(self.width.max(1)).enumerate() {
            let end = self.starts[row] as usize;
            self.active.extend_from_slice(&self.order[next..end]);
            next = end;
            if self.active.is_empty() {
                continue;
            }
            let width = self.width;
            let mut cells = Row {
                width,
                area: &mut self.area[..width],
                touched: &mut self.touched[..width.div_ceil(64)],
                words: [usize::MAX, 0],
            };
            let (top, bottom) = (row as f32, (row + 1) as f32);
            let mut kept = 0;
            for index in 0..self.active.len() {
                let edge = self.active[index];
                let (y, next) = (edge.y.max(top), bottom.min(edge.bottom).min(height));
                cells.span(edge.at(y), edge.at(next), (next - y) * edge.down);
                if edge.bottom > bottom {
                    self.active[kept] = edge;
                    kept += 1;
                }
            }
            self.active.truncate(kept);

            let (mut winding, mut from) = (0.0, 0);
            let words = cells.words;
            for word in words[0]..=words[1] {
                let mut bits = std::mem::take(&mut cells.touched[word]);
                while bits != 0 {
                    let cell = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    if cell > from {
                        fill(&mut line[from..cell], covered(winding));
                    }
                    winding += std::mem::take(&mut cells.area[cell]);
                    line[cell] = line[cell].saturating_add(covered(winding));
                    from = cell + 1;
                }
            }
            // Past the last edge the winding is what the mask's right side cut off.
            fill(&mut line[from..], covered(winding));
        }
        self.edges.clear();
        self.active.clear();
    }
}

/// Multiplies `mask` by `other` where the two overlap, and clears it
/// elsewhere: the coverage of what both cover, as a product. `offset` is
/// where `mask`'s corner lies in `other`.
pub(crate) fn intersect(
    mask: &mut [u8],
    size: [usize; 2],
    other: &[u8],
    other_size: [usize; 2],
    offset: [i32; 2],
) {
    let [width, height] = size;
    let [other_width, other_height] = other_size;
    for row in 0..height {
        let line = &mut mask[row * width..][..width];
        let other_row = row as i64 + i64::from(offset[1]);
        if other_row < 0 || other_row >= other_height as i64 {
            line.fill(0);
            continue;
        }
        // The columns of this row that lie inside `other`.
        let start = (-i64::from(offset[0])).clamp(0, width as i64) as usize;
        let end = (other_width as i64 - i64::from(offset[0])).clamp(0, width as i64) as usize;
        line[..start].fill(0);
        line[end.max(start)..].fill(0);
        if start >= end {
            continue;
        }
        let other_start = (start as i64 + i64::from(offset[0])) as usize;
        let other_line = &other[other_row as usize * other_width + other_start..][..end - start];
        for (cell, &by) in line[start..end].iter_mut().zip(other_line) {
            if by != 255 && *cell != 0 {
                *cell = ((u16::from(*cell) * u16::from(by) + 127) / 255) as u8;
            }
        }
    }
}
