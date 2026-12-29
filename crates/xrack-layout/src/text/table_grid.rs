//! A shared grid for label and editor geometry. Cell paragraphs keep their
//! logical order and byte offsets. All cells in a row share one baseline.
use super::typography::LineBox;
use crate::Rect;
use std::{ops::Range, sync::Arc};
use xrack_runtime::{StyledText, TableCell};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TableGrid(Option<Arc<[Cell]>>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    line: usize,
    pub meta: TableCell,
    pub rect: Rect,
    pub padding: f32,
    pub table_width: f32,
}

impl Cell {
    pub fn row(self) -> Range<usize> {
        let first = self.line - self.meta.column as usize;
        first..first + self.meta.columns as usize
    }
}

impl TableGrid {
    /// Use the same paragraph wrapping and row metrics as a text editor.
    /// Truncation and vertical alignment apply to complete rows, never
    /// to individual cells in the middle of a row.
    pub fn label(
        node: &xrack_runtime::Node,
        document: &StyledText,
        available: crate::Size,
        size: f32,
        mut advance: impl FnMut(Range<usize>, bool) -> f32,
        mut measure: impl FnMut(&Range<usize>) -> crate::InlineLineMetrics,
    ) -> (crate::LabelPlan, Vec<crate::InlineLineMetrics>, Self) {
        use crate::{LabelPlan, PlannedLabelLine, Point, Size, TextAreaLayout};
        let style = super::label::LabelStyle::for_node(node, node.layout_direction());
        let widths = std::cell::RefCell::new(&mut advance);
        let ranges = TextAreaLayout::wrap_document(document, available.width, style.wrap, |r| {
            widths.borrow_mut()(r, false)
        });
        let spans = ranges
            .iter()
            .map(|r| advance(r.clone(), false))
            .collect::<Vec<_>>();
        let mut y = 0.;
        let mut boxes = ranges
            .iter()
            .map(|r| {
                y += document.paragraph_gap_before(r.start);
                let entry = LineBox {
                    top: y,
                    metrics: measure(r),
                };
                y = entry.bottom();
                entry
            })
            .collect::<Vec<_>>();
        let grid = Self::place(document, &ranges, &mut boxes, size, |i| spans[i]);
        let mut count = 0;
        let mut limit = 0;
        while limit < ranges.len() && count < style.max_lines && available.width > 0. {
            let line = boxes[limit];
            if line.top >= available.height
                || style.elide && line.bottom() > available.height.next_up()
            {
                break;
            }
            limit = grid.at(limit).map_or(limit + 1, |cell| cell.row().end);
            count += 1;
        }
        let height = limit.checked_sub(1).map_or(0., |i| boxes[i].bottom());
        let free = if available.height.is_finite() {
            (available.height - height).max(0.)
        } else {
            0.
        };
        let top = match style.vertical {
            xrack_runtime::TextVerticalAlignment::Top => 0.,
            xrack_runtime::TextVerticalAlignment::Center => free * 0.5,
            xrack_runtime::TextVerticalAlignment::Bottom => free,
        };
        let mut width = 0.0f32;
        let lines = ranges[..limit]
            .iter()
            .enumerate()
            .map(|(i, range)| {
                let rtl = unicode_bidi::get_base_direction(&document.text()[range.clone()])
                    == unicode_bidi::Direction::Rtl;
                let align = style.horizontal.at_paragraph(Some(document), range.start);
                let cell = grid.at(i);
                let inset = super::paragraph_layout::Insets::at(document, range.start).total();
                let (x, space, extent) =
                    cell.map_or((0., available.width, spans[i] + inset), |c| {
                        (
                            c.rect.x + c.padding,
                            c.rect.width - 2. * c.padding,
                            c.table_width,
                        )
                    });
                width = width.max(extent);
                let offset = if space.is_finite() {
                    align.offset((space - spans[i] - inset).max(0.), rtl)
                } else {
                    0.
                };
                PlannedLabelLine {
                    range: range.clone(),
                    ellipsis: false,
                    origin: Point {
                        x: x + offset,
                        y: top + boxes[i].top,
                    },
                }
            })
            .collect();
        let metrics = xrack_runtime::TextViewMetrics {
            width,
            height,
            lines: count,
            truncated: limit < ranges.len() || width > available.width,
        };
        let plan = LabelPlan {
            lines,
            metrics,
            size: Size::new(width.min(available.width), height),
        };
        (
            plan,
            boxes[..limit].iter().map(|b| b.metrics).collect(),
            grid.shifted(limit, top),
        )
    }

    /// Resolve natural column widths across the complete table. Wide cells
    /// extend the horizontal scroll extent instead of obscuring a neighbor.
    pub fn place(
        document: &StyledText,
        lines: &[Range<usize>],
        boxes: &mut [LineBox],
        size: f32,
        width: impl Fn(usize) -> f32,
    ) -> Self {
        if !document.paragraphs().iter().any(|p| p.style.cell.is_some()) {
            return Self::default();
        }
        let mut entries = Vec::new();
        let mut i = 0;
        let mut shift = 0.;
        let pad = (size * 0.42).max(1.);
        let vertical = (size * 0.23).max(1.);
        while i < lines.len() {
            let Some(first) = document
                .paragraph_style_at(lines[i].start)
                .cell
                .filter(|cell| {
                    cell.is_valid() && cell.index() == 0 && i + cell.count() <= lines.len()
                })
            else {
                boxes[i].top += shift;
                i += 1;
                continue;
            };
            let n = first.columns as usize;
            let end = i + first.count();
            let mut columns = vec![size * 2.5; n];
            for index in i..end {
                let x = &mut columns[(index - i) % n];
                *x = x.max(width(index) + 2. * pad);
            }
            let table_width = columns.iter().sum();
            let old_end = boxes[end - 1].bottom();
            let mut y = boxes[i].top + shift;
            while i < end {
                let mut metrics = boxes[i].metrics;
                for line in &boxes[i + 1..i + n] {
                    metrics.above = metrics.above.max(line.metrics.above);
                    metrics.below = metrics.below.max(line.metrics.below);
                }
                metrics.above += vertical;
                metrics.below += vertical;
                let mut x = 0.;
                for &span in &columns {
                    boxes[i] = LineBox { top: y, metrics };
                    if let Some(meta) = document.paragraph_style_at(lines[i].start).cell {
                        entries.push(Cell {
                            line: i,
                            rect: Rect::new(x, y, span, metrics.height()),
                            meta,
                            padding: pad,
                            table_width,
                        });
                    }
                    i += 1;
                    x += span;
                }
                y += metrics.height();
            }
            shift = y - old_end;
        }
        Self((!entries.is_empty()).then(|| entries.into()))
    }

    pub fn at(&self, line: usize) -> Option<&Cell> {
        let entries = self.0.as_ref()?;
        let i = entries.partition_point(|c| c.line < line);
        entries.get(i).filter(|c| c.line == line)
    }
    pub fn line_at_x(&self, line: usize, x: f32) -> usize {
        let Some(cell) = self.at(line) else {
            return line;
        };
        let row = cell.row();
        let last = row.end - 1;
        row.into_iter()
            .find(|&i| self.at(i).is_some_and(|c| x < c.rect.x + c.rect.width))
            .unwrap_or(last)
    }
    pub fn frames(&self) -> impl Iterator<Item = (Rect, bool)> + '_ {
        self.0
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|c| (c.rect, c.meta.header))
    }
    pub fn shifted(mut self, limit: usize, top: f32) -> Self {
        if let Some(cells) = &self.0 {
            let end = cells.partition_point(|c| c.line < limit);
            if top != 0. || end != cells.len() {
                let mut placed = cells[..end].to_vec();
                for c in &mut placed {
                    c.rect.y += top;
                }
                self.0 = Some(placed.into());
            }
        }
        self
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn allocated_bytes(&self) -> usize {
        std::mem::size_of_val(self.0.as_deref().unwrap_or_default())
    }
    pub fn row_count(&self, lines: usize) -> usize {
        lines
            - self
                .0
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter(|c| c.meta.column != 0)
                .count()
    }
}
