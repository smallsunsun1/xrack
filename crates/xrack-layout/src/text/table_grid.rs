//! Cells stay in document order for editing. A separate row index maps
//! painted coordinates to anchors so wrapped lines and row spans do not
//! require sorting or splitting the underlying string.
use super::typography::LineBox;
use crate::Rect;
use std::{ops::Range, sync::Arc};
use xrack_runtime::{Color, StyledParagraph, StyledText, TableCell, TextWrap};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TableGrid(Option<Arc<GridData>>);

#[derive(Clone, Debug, Default, PartialEq)]
struct GridData {
    cells: Vec<Cell>,
    rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    top: f32,
    bottom: f32,
    lines: Range<usize>,
    cells: Vec<usize>,
    // A clipped label cannot expose half of a vertically merged region.
    complete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cell {
    bytes: Range<usize>,
    pub lines: Range<usize>,
    pub meta: TableCell,
    pub rect: Rect,
    pub padding: [f32; 4],
    pub table_width: f32,
    background: Option<Color>,
}

impl Cell {
    pub fn new(p: &StyledParagraph, meta: TableCell, padding: [f32; 4]) -> Self {
        Self {
            bytes: p.start..p.end,
            lines: 0..0,
            meta,
            rect: Rect::default(),
            padding,
            table_width: 0.,
            background: p.style.background,
        }
    }
    pub fn inner_width(&self) -> f32 {
        (self.rect.width - self.padding[1] - self.padding[3]).max(1.)
    }
    fn line_at_y(&self, boxes: &[LineBox], y: f32) -> usize {
        let local = boxes[self.lines.clone()].partition_point(|b| b.bottom() <= y);
        (self.lines.start + local).min(self.lines.end - 1)
    }
    pub fn frame(&self) -> TableCellFrame {
        let meta = self.meta;
        TableCellFrame {
            bounds: self.rect,
            header: meta.header,
            background: self.background,
            border: meta
                .format
                .border
                .or(meta.table.border)
                .map_or(1., |v| v.pixels()),
            border_color: meta.format.border_color.or(meta.table.border_color),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableCellFrame {
    pub bounds: Rect,
    pub header: bool,
    pub background: Option<Color>,
    pub border: f32,
    pub border_color: Option<Color>,
}

impl TableGrid {
    pub fn measure(
        document: &StyledText,
        width: f32,
        size: f32,
        wrap: TextWrap,
        advance: &impl Fn(Range<usize>) -> f32,
    ) -> Self {
        let mut grid = GridData::default();
        for p in document.paragraphs() {
            if p.style.cell.is_some_and(|c| c.index() == 0)
                && let Some(table) = document.table_at(p.start)
            {
                super::table_columns::measure(
                    document,
                    table,
                    width,
                    size,
                    wrap,
                    advance,
                    &mut grid.cells,
                );
            }
        }
        Self((!grid.cells.is_empty()).then(|| Arc::new(grid)))
    }
    pub fn inner_width(&self, offset: usize) -> Option<f32> {
        let cells = &self.0.as_ref()?.cells;
        cells
            .get(cells.partition_point(|c| c.bytes.end < offset))
            .filter(|c| c.bytes.start <= offset)
            .map(Cell::inner_width)
    }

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
        let (ranges, mut grid) =
            TextAreaLayout::wrap_document(document, available.width, size, style.wrap, |r| {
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
        grid.place(&ranges, &mut boxes);
        let (count, limit, height) = grid.label_limit(&boxes, style, available);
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
                let (x, space, extent) = cell
                    .map_or((0., available.width, spans[i] + inset), |c| {
                        (c.rect.x + c.padding[3], c.inner_width(), c.table_width)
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

    pub fn place(&mut self, lines: &[Range<usize>], boxes: &mut [LineBox]) {
        let Some(data) = self.0.as_mut().map(Arc::make_mut) else {
            return;
        };
        let cells = &mut data.cells;
        for cell in cells.iter_mut() {
            let start = lines.partition_point(|r| r.start < cell.bytes.start);
            let end = lines.partition_point(|r| r.start <= cell.bytes.end);
            if start >= end || lines[start].start != cell.bytes.start {
                *self = Self::default();
                return;
            }
            cell.lines = start..end;
        }
        data.rows.clear();
        let mut i = 0;
        let mut cursor = 0;
        let mut shift = 0.;
        while i < boxes.len() {
            if !cells.get(cursor).is_some_and(|c| c.lines.start == i) {
                boxes[i].top += shift;
                data.rows.push(Row {
                    top: boxes[i].top,
                    bottom: boxes[i].bottom(),
                    lines: i..i + 1,
                    cells: Vec::new(),
                    complete: true,
                });
                i += 1;
                continue;
            }
            let first = cells[cursor].meta;
            let limit = cursor + first.count();
            let end = cells[limit - 1].lines.end;
            let old_end = boxes[end - 1].bottom();
            let top = boxes[i].top + shift;
            let bottom = layout_table(
                &mut cells[cursor..limit],
                cursor,
                top,
                boxes,
                &mut data.rows,
            );
            shift = bottom - old_end;
            i = end;
            cursor = limit;
        }
    }

    pub fn at(&self, line: usize) -> Option<&Cell> {
        let cells = &self.0.as_ref()?.cells;
        cells
            .get(cells.partition_point(|c| c.lines.end <= line))
            .filter(|c| c.lines.start <= line)
    }

    pub fn line_at(&self, x: f32, y: f32, boxes: &[LineBox]) -> Option<usize> {
        let grid = self.0.as_ref()?;
        let rows = &grid.rows;
        let mut index = rows
            .partition_point(|row| row.bottom <= y)
            .min(rows.len().checked_sub(1)?);
        if index > 0 && y - rows[index - 1].bottom < rows[index].top - y {
            index -= 1;
        }
        let row = &rows[index];
        let mut candidates = row.cells.iter().map(|i| &grid.cells[*i]);
        let Some(mut cell) = candidates.next() else {
            return Some(row.lines.start);
        };
        for next in candidates {
            let edge = (cell.rect.x + cell.rect.width + next.rect.x) * 0.5;
            if x < edge {
                break;
            }
            cell = next;
        }
        Some(cell.line_at_y(boxes, y))
    }

    pub fn visible(&self, top: f32, bottom: f32) -> Option<Range<usize>> {
        let rows = &self.0.as_ref()?.rows;
        let i = rows.partition_point(|row| row.bottom <= top);
        let end = rows.partition_point(|row| row.top < bottom);
        if i >= end {
            return Some(0..0);
        }
        let mut range = rows[i].lines.clone();
        for row in &rows[i + 1..end] {
            range.start = range.start.min(row.lines.start);
            range.end = range.end.max(row.lines.end);
        }
        Some(range)
    }

    pub fn bottom(&self) -> Option<f32> {
        self.0.as_ref()?.rows.last().map(|r| r.bottom)
    }

    fn label_limit(
        &self,
        boxes: &[LineBox],
        style: super::label::LabelStyle,
        available: crate::Size,
    ) -> (usize, usize, f32) {
        let fits = |top: f32, bottom: f32| {
            available.width > 0.
                && top < available.height
                && (!style.elide || bottom <= available.height.next_up())
        };
        let mut chosen = (0, 0, 0.);
        if let Some(grid) = &self.0 {
            for (i, row) in grid.rows.iter().take(style.max_lines).enumerate() {
                if !fits(row.top, row.bottom) {
                    break;
                }
                if row.complete {
                    chosen = (i + 1, row.lines.end, row.bottom);
                }
            }
        } else {
            for (i, line) in boxes.iter().take(style.max_lines).enumerate() {
                if !fits(line.top, line.bottom()) {
                    break;
                }
                chosen = (i + 1, i + 1, line.bottom());
            }
        }
        chosen
    }

    pub fn frames(&self) -> impl Iterator<Item = TableCellFrame> + '_ {
        self.0
            .iter()
            .flat_map(|data| data.cells.iter().map(Cell::frame))
    }
    pub fn shifted(mut self, limit: usize, top: f32) -> Self {
        if let Some(data) = &mut self.0 {
            let grid = Arc::make_mut(data);
            grid.cells.retain(|cell| cell.lines.end <= limit);
            for cell in &mut grid.cells {
                cell.rect.y += top;
            }
            // Only cell ink is consumed by labels after clipping.
            grid.rows = Vec::new();
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn allocated_bytes(&self) -> usize {
        self.0.as_ref().map_or(0, |data| {
            std::mem::size_of_val(&*data.cells)
                + std::mem::size_of_val(&*data.rows)
                + data
                    .rows
                    .iter()
                    .map(|row| std::mem::size_of_val(&*row.cells))
                    .sum::<usize>()
        })
    }
    pub fn row_count(&self, lines: usize) -> usize {
        self.0.as_ref().map_or(lines, |grid| grid.rows.len())
    }
}

/// First lines share a baseline across columns, including images and
/// different font sizes. Satisfy the single-row heights before distributing
/// any additional height required by cells spanning several rows.
fn layout_table(
    cells: &mut [Cell],
    base: usize,
    top: f32,
    boxes: &mut [LineBox],
    rows: &mut Vec<Row>,
) -> f32 {
    let first = cells[0].meta;
    let n = usize::from(first.rows);
    let spacing = first.table.spacing.pixels();
    let mut baselines = vec![0f32; n];
    let mut heights = vec![0f32; n];
    let mut columns = vec![Vec::new(); n];
    let mut complete = vec![true; n];
    for (j, cell) in cells.iter().enumerate() {
        let r = usize::from(cell.meta.row);
        let end = r + usize::from(cell.meta.row_span);
        for items in &mut columns[r..end] {
            items.push(base + j);
        }
        complete[r..end - 1].fill(false);
        baselines[r] = baselines[r].max(cell.padding[0] + boxes[cell.lines.start].metrics.above);
    }
    for merged in [false, true] {
        for cell in cells.iter().filter(|c| (c.meta.row_span > 1) == merged) {
            let r = usize::from(cell.meta.row);
            let span = usize::from(cell.meta.row_span);
            let lines = &boxes[cell.lines.clone()];
            let content = baselines[r]
                + lines[0].metrics.below
                + lines[1..].iter().map(|l| l.metrics.height()).sum::<f32>()
                + cell.padding[2];
            let slice = &mut heights[r..r + span];
            let left = content - slice.iter().sum::<f32>() - spacing * (span - 1) as f32;
            if left > 0. {
                for h in slice {
                    *h += left / span as f32;
                }
            }
        }
    }
    let mut y = top;
    let mut starts = Vec::new();
    for (r, mut items) in columns.into_iter().enumerate() {
        starts.push(y);
        items.sort_unstable_by_key(|i| cells[*i - base].meta.column);
        let start = items
            .iter()
            .map(|i| cells[*i - base].lines.start)
            .min()
            .unwrap_or_default();
        let end = items
            .iter()
            .map(|i| cells[*i - base].lines.end)
            .max()
            .unwrap_or_default();
        let bottom = y + heights[r].max(1.);
        rows.push(Row {
            top: y,
            bottom,
            lines: start..end,
            cells: items,
            complete: complete[r],
        });
        y = bottom + spacing;
    }
    starts.push(y);
    for cell in cells {
        let r = usize::from(cell.meta.row);
        cell.rect.y = starts[r];
        cell.rect.height = starts[r + usize::from(cell.meta.row_span)] - spacing - starts[r];
        let mut top = cell.rect.y;
        for i in cell.lines.clone() {
            let line = &mut boxes[i];
            line.top = top;
            if i == cell.lines.start {
                line.metrics.above = baselines[r];
            }
            if i + 1 == cell.lines.end {
                line.metrics.below += cell.padding[2];
            }
            top = line.bottom();
        }
    }
    y - spacing
}
