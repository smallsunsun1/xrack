//! Resolve shared boundaries once, after row spans and column widths are known.
//! Offsets within a cell survive scrolling and translation of a nested grid.
use super::table_grid::Cell;
use crate::Rect;
use xrack_runtime::{TableBorder, TableBorderStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellSide {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderSegment {
    pub side: CellSide,
    pub start: f32,
    pub end: f32,
    pub border: TableBorder,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellBorders<'a> {
    Uniform(TableBorder),
    Segments(&'a [BorderSegment]),
}

impl CellSide {
    const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    fn along(self, bounds: Rect) -> (f32, f32) {
        match self {
            Self::Top | Self::Bottom => (bounds.x, bounds.width),
            _ => (bounds.y, bounds.height),
        }
    }

    fn opposite(self) -> usize {
        (self as usize + 2) % 4
    }
}

fn priority(border: TableBorder) -> u8 {
    use TableBorderStyle::*;
    match border.style.unwrap_or(Solid) {
        Double => 10,
        Solid => 9,
        Dashed => 8,
        DotDash => 7,
        DotDotDash => 6,
        Dotted => 5,
        Ridge => 4,
        Outset => 3,
        Groove => 2,
        Inset => 1,
        None => 0,
    }
}

fn preferred(a: TableBorder, b: TableBorder, earlier: bool) -> bool {
    a.pixels()
        .total_cmp(&b.pixels())
        .then_with(|| priority(a).cmp(&priority(b)))
        .then(earlier.cmp(&true))
        .is_ge()
}

struct Slots {
    width: usize,
    values: Vec<usize>,
}

impl Slots {
    fn new(cells: &[Cell]) -> Self {
        let width = cells[0].meta.columns as usize;
        let mut values = vec![0; width * cells[0].meta.rows as usize];
        for (i, cell) in cells.iter().enumerate() {
            let c = cell.meta;
            for row in c.row..c.row + c.row_span {
                let first = row as usize * width + c.column as usize;
                values[first..first + c.column_span as usize].fill(i);
            }
        }
        Self { width, values }
    }

    // Endpoints are in slot coordinates. A merged side can have several
    // neighbors, and the same neighbor can cover multiple consecutive slots.
    fn neighbors(&self, c: &Cell, side: CellSide) -> Option<impl Iterator<Item = usize> + '_> {
        let m = c.meta;
        let r = m.row as usize;
        let col = m.column as usize;
        let h = m.row_span as usize;
        let w = m.column_span as usize;
        let a = r * self.width + col;
        let (first, step, count) = match side {
            CellSide::Top if r > 0 => (a - self.width, 1, w),
            CellSide::Right if col + w < self.width => (a + w, self.width, h),
            CellSide::Bottom if r + h < m.rows as usize => (a + h * self.width, 1, w),
            CellSide::Left if col > 0 => (a - 1, self.width, h),
            _ => return None,
        };
        let mut previous = None;
        Some((0..count).filter_map(move |k| {
            let i = self.values[first + step * k];
            (previous.replace(i) != Some(i)).then_some(i)
        }))
    }
}

pub(super) fn resolve(cells: &mut [Cell]) {
    let slots = cells[0].meta.table.collapsed.then(|| Slots::new(cells));
    let mut lines = Vec::new();
    for i in 0..cells.len() {
        let cell = &cells[i];
        let borders = cell.meta.resolved_borders();
        if slots.is_none()
            && borders.iter().all(|b| *b == borders[0])
            && matches!(
                borders[0].style,
                None | Some(TableBorderStyle::Solid | TableBorderStyle::None)
            )
        {
            continue;
        }
        lines.clear();
        for (side, border) in CellSide::ALL.into_iter().zip(borders) {
            if border.pixels() == 0. {
                continue;
            }
            let (origin, size) = side.along(cell.rect);
            let Some(neighbors) = slots.as_ref().and_then(|s| s.neighbors(cell, side)) else {
                lines.push(BorderSegment {
                    side,
                    start: 0.,
                    end: size,
                    border,
                });
                continue;
            };
            for j in neighbors {
                let other = &cells[j];
                let opposing = other.meta.resolved_borders()[side.opposite()];
                if !preferred(
                    border,
                    opposing,
                    matches!(side, CellSide::Bottom | CellSide::Right),
                ) {
                    continue;
                }
                let (from, len) = side.along(other.rect);
                let start = (from - origin).max(0.);
                let end = (from + len - origin).min(size);
                if end <= start {
                    continue;
                }
                if let Some(prev) = lines.last_mut()
                    && prev.side == side
                    && (prev.end - start).abs() < 0.001
                {
                    prev.end = end;
                } else {
                    lines.push(BorderSegment {
                        side,
                        start,
                        end,
                        border,
                    });
                }
            }
        }
        cells[i].segments = Some(lines.as_slice().into());
    }
}
