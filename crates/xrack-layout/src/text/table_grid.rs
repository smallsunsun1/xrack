//! Cells stay in document order for editing. A separate row index maps
//! painted coordinates to anchors so wrapped lines and row spans do not
//! require sorting or splitting the underlying string.
use super::float_layout::{Band, Floats, Picture};
use super::table_borders::{BorderSegment, CellBorders};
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
    carets: Vec<TableCaret>,
    // Only the outer grid owns the final image/line index. Inner groups
    // may still need to hit-test beside an out-of-flow table.
    floats: Option<Arc<Floats>>,
    overlap: bool,
    extent: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TableCaret {
    line: usize,
    x: f32,
    before: bool,
}

impl GridData {
    fn caret(&self, line: usize) -> Option<&TableCaret> {
        let i = self
            .carets
            .binary_search_by_key(&line, |entry| entry.line)
            .ok()?;
        self.carets.get(i)
    }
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
    pub(super) segments: Option<Arc<[BorderSegment]>>,
    children: TableGrid,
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
            background: meta.format.background,
            segments: None,
            children: TableGrid::default(),
        }
    }
    pub fn inner_width(&self) -> f32 {
        (self.rect.width - self.padding[1] - self.padding[3]).max(1.)
    }
    fn line_at_y(&self, boxes: &[LineBox], y: f32) -> usize {
        let local = boxes[self.lines.clone()].partition_point(|b| b.bottom() <= y);
        (self.lines.start + local).min(self.lines.end - 1)
    }
    pub fn frame(&self) -> TableCellFrame<'_> {
        let meta = self.meta;
        TableCellFrame {
            bounds: self.rect,
            header: meta.header,
            background: self.background,
            borders: match &self.segments {
                Some(segments) => CellBorders::Segments(segments),
                None => CellBorders::Uniform(meta.resolved_borders()[0]),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableCellFrame<'a> {
    pub bounds: Rect,
    pub header: bool,
    pub background: Option<Color>,
    pub borders: CellBorders<'a>,
}

impl TableGrid {
    pub fn measure(
        document: &StyledText,
        width: f32,
        size: f32,
        wrap: TextWrap,
        advance: &impl Fn(Range<usize>) -> f32,
    ) -> Self {
        let tables = document.tables().collect::<Vec<_>>();
        let mut sizes = std::collections::BTreeMap::<usize, (f32, f32)>::new();
        // Children constrain a flexible column before a percentage is
        // resolved against that column's final content box.
        let mut scratch = Vec::new();
        for &table in tables.iter().rev() {
            let Some(p) = table
                .first()
                .filter(|p| p.style.cell.is_some_and(|m| m.depth > 0))
            else {
                continue;
            };
            let Some(parent) = p
                .start
                .checked_sub('\u{2029}'.len_utf8())
                .and_then(|at| document.table_cell_at(at))
            else {
                continue;
            };
            scratch.clear();
            let (floor, natural) = super::table_columns::measure(
                document,
                table,
                f32::INFINITY,
                size,
                wrap,
                advance,
                &sizes,
                &mut scratch,
            );
            let slot = sizes.entry(parent.start).or_default();
            slot.0 = slot.0.max(floor);
            slot.1 = slot.1.max(natural);
        }
        let mut grid = Self::default();
        for table in tables {
            let Some(first) = table.first() else { continue };
            let mut target = &mut grid;
            let (mut available, mut x, mut extent) = (width, 0., None);
            for _ in 0..first.style.cell.map_or(0, |c| c.depth) {
                let Some(parent) = target.0.as_mut().map(Arc::make_mut).and_then(|data| {
                    let i = data.cells.partition_point(|c| c.bytes.end < first.start);
                    data.cells
                        .get_mut(i)
                        .filter(|c| c.bytes.start < first.start)
                }) else {
                    return Self::default();
                };
                available = parent.inner_width();
                x = parent.rect.x + parent.padding[3];
                extent = Some(parent.table_width);
                target = &mut parent.children;
            }
            let data = Arc::make_mut(target.0.get_or_insert_with(Default::default));
            let start = data.cells.len();
            super::table_columns::measure(
                document,
                table,
                available,
                size,
                wrap,
                advance,
                &sizes,
                &mut data.cells,
            );
            if available.is_finite()
                && let Some(cell) = data.cells.get(start)
                && cell.meta.table.float == Some(xrack_runtime::FloatSide::Right)
            {
                x += (available - cell.table_width).max(0.);
            }
            for cell in &mut data.cells[start..] {
                cell.rect.x += x;
                if let Some(outer) = extent {
                    cell.table_width = outer;
                }
            }
        }
        grid
    }
    pub fn inner_width(&self, offset: usize) -> Option<f32> {
        let cells = &self.0.as_ref()?.cells;
        let cell = cells
            .get(cells.partition_point(|c| c.bytes.end < offset))
            .filter(|c| c.bytes.start <= offset)?;
        Some(
            cell.children
                .inner_width(offset)
                .unwrap_or_else(|| cell.inner_width()),
        )
    }

    /// Locate a whole grid in its own coordinate system, even inside a
    /// cell with a different width. The first pass needs only its width.
    pub(super) fn table_size(&self, at: usize) -> Option<[f32; 2]> {
        let cells = &self.0.as_ref()?.cells;
        let i = cells.partition_point(|c| c.bytes.end < at);
        let first = cells.get(i)?;
        if first.bytes.start != at {
            return first.children.table_size(at);
        }
        let group = cells.get(i..i + first.meta.count())?;
        let mut size = [0.0f32; 2];
        for cell in group {
            size[0] = size[0].max(cell.rect.x + cell.rect.width - first.rect.x);
            size[1] = size[1].max(cell.rect.y + cell.rect.height - first.rect.y);
        }
        Some(size)
    }

    pub(super) fn prepare_edges(&mut self, doc: &StyledText, lines: &[Range<usize>]) {
        self.assign(doc, lines, 0..lines.len());
    }
    pub(super) fn band(&self, index: usize) -> Band {
        self.0
            .as_ref()
            .and_then(|data| data.floats.as_ref()?.bands.get(index))
            .copied()
            .unwrap_or_default()
    }
    pub(super) fn pictures(&self) -> &[Picture] {
        self.0
            .as_ref()
            .and_then(|data| data.floats.as_ref())
            .map_or(&[], |f| f.pictures.as_slice())
    }
    pub(super) fn picture(&self, at: usize) -> Option<Rect> {
        let items = self.pictures();
        let i = items.binary_search_by_key(&at, |item| item.at).ok()?;
        Some(items[i].bounds)
    }
    pub(super) fn finish_floats(&mut self, boxes: &[LineBox], mut plan: Floats) {
        for pic in &mut plan.pictures {
            let i = pic.line;
            if let Some(c) = self.at(i) {
                pic.bounds.x += c.rect.x + c.padding[3];
            }
            let line = boxes[i];
            pic.bounds.y = line.top + (line.metrics.above - plan.bands[i].above).max(0.);
        }
        Arc::make_mut(self.0.get_or_insert_with(Default::default)).floats = Some(Arc::new(plan));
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
        let width_of = |r| widths.borrow_mut()(r, false);
        let (ranges, grid, boxes) = if super::float_layout::needed(document) {
            let result = super::float_layout::compose(
                document,
                available.width,
                size,
                style.wrap,
                &width_of,
                &mut measure,
            );
            (result.ranges, result.grid, result.boxes)
        } else {
            let (ranges, mut grid) = TextAreaLayout::wrap_document(
                document,
                available.width,
                size,
                style.wrap,
                width_of,
            );
            let mut y = 0.;
            let mut boxes = ranges
                .iter()
                .map(|r| {
                    y += document.paragraph_gap_before(r.start);
                    let line = LineBox {
                        top: y,
                        metrics: measure(r),
                    };
                    y = line.bottom();
                    line
                })
                .collect::<Vec<_>>();
            grid.place(document, &ranges, &mut boxes);
            (ranges, grid, boxes)
        };
        let spans = ranges
            .iter()
            .map(|r| advance(r.clone(), false))
            .collect::<Vec<_>>();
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
                let band = grid.band(i);
                let x = x + band.left;
                let space = (space - band.width()).max(0.);
                width = width.max(if cell.is_some() {
                    extent
                } else {
                    extent + band.width()
                });
                let offset = if space.is_finite() {
                    align.offset((space - spans[i] - inset).max(0.), rtl)
                } else {
                    0.
                };
                PlannedLabelLine {
                    range: range.clone(),
                    ellipsis: false,
                    origin: Point {
                        x: grid.edge_x(i).unwrap_or(x + offset),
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

    pub fn place(&mut self, document: &StyledText, lines: &[Range<usize>], boxes: &mut [LineBox]) {
        self.place_plan(document, lines, boxes, None)
    }
    pub(super) fn place_with_floats(
        &mut self,
        document: &StyledText,
        lines: &[Range<usize>],
        boxes: &mut [LineBox],
        floats: &Floats,
    ) {
        self.0.get_or_insert_with(Default::default);
        self.place_plan(document, lines, boxes, Some(floats));
    }
    fn place_plan(
        &mut self,
        document: &StyledText,
        lines: &[Range<usize>],
        boxes: &mut [LineBox],
        floats: Option<&Floats>,
    ) {
        if self.is_empty() {
            return;
        }
        if !self.assign(document, lines, 0..lines.len()) {
            *self = Self::default();
            return;
        }
        // Preserve authored paragraph gaps independently of the original
        // vertical positions. Adjacent cells do not share flow space.
        let gaps = boxes
            .iter()
            .enumerate()
            .map(|(i, line)| {
                if i == 0 {
                    0.
                } else {
                    (line.top - boxes[i - 1].bottom()).max(0.)
                }
            })
            .collect::<Vec<_>>();
        self.flow(0..boxes.len(), boxes, &gaps, [0.; 2], floats);
    }

    fn assign(
        &mut self,
        document: &StyledText,
        lines: &[Range<usize>],
        range: Range<usize>,
    ) -> bool {
        let Some(data) = self.0.as_mut().map(Arc::make_mut) else {
            return true;
        };
        for cell in &mut data.cells {
            let start = lines.partition_point(|r| r.start < cell.bytes.start);
            let end = lines.partition_point(|r| r.start <= cell.bytes.end);
            if start >= end
                || lines[start].start != cell.bytes.start
                || !cell.children.assign(document, lines, start..end)
            {
                return false;
            }
            cell.lines = start..end;
        }
        // Empty paragraphs at the boundaries of a table are insertion
        // positions. Their carets share the first and last row rectangles.
        // Authored paragraph formatting and empty cells still take space.
        let depth = data.cells.first().map_or(0, |cell| cell.meta.depth);
        let empty = |i: usize| {
            let Some(r) = lines.get(i).filter(|r| r.is_empty()) else {
                return false;
            };
            let mut p = document.paragraph_style_at(r.start);
            if p.cell.is_some_and(|cell| cell.depth >= depth) {
                return false;
            }
            p.cell = None;
            p == xrack_runtime::ParagraphStyle::default()
        };
        data.carets.clear();
        let mut remaining = &data.cells[..];
        while let Some(first) = remaining.first() {
            let Some((table, rest)) = remaining.split_at_checked(first.meta.count()) else {
                return false;
            };
            let Some(last) = table.last() else {
                return false;
            };
            if let Some(line) = first.lines.start.checked_sub(1)
                && line >= range.start
                && empty(line)
                && data.carets.last().is_none_or(|caret| caret.line < line)
            {
                data.carets.push(TableCaret {
                    line,
                    x: first.rect.x,
                    before: true,
                });
            }
            let line = last.lines.end;
            if line < range.end && empty(line) {
                let x = table
                    .iter()
                    .map(|c| c.rect.x + c.rect.width)
                    .fold(0., f32::max);
                data.carets.push(TableCaret {
                    line,
                    x,
                    before: false,
                });
            }
            remaining = rest;
        }
        true
    }

    /// Return the edge of the current table, even when the logical line
    /// also belongs to the containing cell of a larger grid.
    pub fn edge_x(&self, line: usize) -> Option<f32> {
        let data = self.0.as_ref()?;
        if let Some(caret) = data.caret(line) {
            return Some(caret.x);
        }
        let i = data.cells.partition_point(|c| c.lines.end <= line);
        data.cells
            .get(i)
            .filter(|c| c.lines.start <= line)?
            .children
            .edge_x(line)
    }

    /// Lay out one flow at a local origin. Inner tables are independent
    /// rows inside the parent and participate in its intrinsic height.
    fn flow(
        &mut self,
        range: Range<usize>,
        boxes: &mut [LineBox],
        gaps: &[f32],
        padding: [f32; 2],
        floats: Option<&Floats>,
    ) -> f32 {
        let mut data = self.0.as_mut().map(Arc::make_mut);
        if let Some(d) = &mut data {
            d.rows.clear();
            d.overlap = false;
        }
        let mut floating_bottom = 0.0f32;
        let mut last_grid_edge = 0.0f32;
        let mut i = range.start;
        let mut cursor = 0;
        let mut top = 0.;
        let mut edge = 0;
        let mut before = None;
        while i < range.end {
            if let Some(d) = data.as_mut()
                && let Some(caret) = d.carets.get(edge).filter(|caret| caret.line == i)
            {
                if caret.before {
                    top += if i == range.start {
                        padding[0]
                    } else {
                        gaps[i]
                    };
                    boxes[i].top = top;
                    before = Some(i);
                } else if let Some(row) = d.rows.last_mut() {
                    boxes[i].top = (last_grid_edge - boxes[i].metrics.height()).max(0.);
                    row.lines.end = i + 1;
                    if i + 1 == range.end {
                        top += padding[1];
                    }
                }
                edge += 1;
                i += 1;
                continue;
            }
            if i > range.start {
                top += gaps[i];
            }
            if let Some(d) = data.as_mut()
                && let Some(first) = d.cells.get(cursor).filter(|c| c.lines.start == i)
            {
                let limit = cursor + first.meta.count();
                let end = d.cells[limit - 1].lines.end;
                let row_start = d.rows.len();
                let floating = floats.is_some() && first.meta.table.float.is_some();
                if let Some(clear) = floats.and_then(|plan| plan.clearance.get(&first.bytes.start))
                {
                    top += *clear;
                }
                last_grid_edge = layout_table(
                    &mut d.cells[cursor..limit],
                    cursor,
                    top,
                    boxes,
                    gaps,
                    &mut d.rows,
                    floats,
                );
                if floating {
                    d.overlap = true;
                    floating_bottom = floating_bottom.max(last_grid_edge);
                } else {
                    top = last_grid_edge;
                }
                if let Some(start) = before.take()
                    && let Some(row) = d.rows.get_mut(row_start)
                {
                    row.lines.start = start;
                }
                i = end;
                cursor = limit;
            } else {
                if let Some(floats) = floats {
                    let band = floats.bands[i];
                    top += band.skip;
                    if band.picture_height > 0. {
                        let pad = (boxes[i].metrics.above - band.above).max(0.);
                        floating_bottom = floating_bottom.max(top + pad + band.picture_height);
                    }
                }
                boxes[i].top = top;
                top = boxes[i].bottom();
                if let Some(d) = &mut data {
                    d.rows.push(Row {
                        top: boxes[i].top,
                        bottom: top,
                        lines: i..i + 1,
                        cells: Vec::new(),
                        complete: true,
                    });
                }
                i += 1;
            }
        }
        if floating_bottom > 0. {
            top = top.max(floating_bottom + padding[1]);
        }
        if let Some(d) = data {
            d.extent = top;
        }
        top
    }

    fn translate(&mut self, y: f32) {
        if let Some(data) = self.0.as_mut().map(Arc::make_mut) {
            if let Some(floats) = data.floats.as_mut().map(Arc::make_mut) {
                for pic in &mut floats.pictures {
                    pic.bounds.y += y;
                }
            }
            for cell in &mut data.cells {
                cell.rect.y += y;
                cell.children.translate(y);
            }
            for row in &mut data.rows {
                row.top += y;
                row.bottom += y;
            }
        }
    }

    pub fn at(&self, line: usize) -> Option<&Cell> {
        let cells = &self.0.as_ref()?.cells;
        let cell = cells
            .get(cells.partition_point(|c| c.lines.end <= line))
            .filter(|c| c.lines.start <= line)?;
        cell.children.at(line).or(Some(cell))
    }

    pub fn band_bounds(&self, line: usize, mut bounds: Rect) -> Rect {
        if let Some(cell) = self.at(line) {
            bounds.x = cell.rect.x + cell.padding[3];
            bounds.width = cell.inner_width();
            if line == cell.lines.start {
                bounds.y += cell.padding[0];
                bounds.height -= cell.padding[0];
            }
            if line + 1 == cell.lines.end {
                bounds.height -= cell.padding[2];
            }
            bounds.height = bounds.height.max(0.);
        }
        let band = self.band(line);
        bounds.x += band.left;
        bounds.width = (bounds.width - band.width()).max(0.);
        bounds
    }

    pub fn line_at(&self, x: f32, y: f32, boxes: &[LineBox]) -> Option<usize> {
        let grid = self.0.as_ref()?;
        let rows = &grid.rows;
        let row = if grid.overlap {
            // Flow rows overlap the table on its free side. Keep source
            // order for editing and choose the occupied rectangle here.
            rows.iter().min_by(|a, b| {
                let distance = |row: &Row| {
                    let dy = (row.top - y).max(y - row.bottom).max(0.);
                    let dx = if row.cells.is_empty() {
                        0.
                    } else {
                        row.cells
                            .iter()
                            .map(|&i| {
                                let r = grid.cells[i].rect;
                                (r.x - x).max(x - r.x - r.width).max(0.)
                            })
                            .fold(f32::INFINITY, f32::min)
                    };
                    dx * dx + dy * dy
                };
                distance(a).total_cmp(&distance(b))
            })?
        } else {
            let mut index = rows
                .partition_point(|row| row.bottom <= y)
                .min(rows.len().checked_sub(1)?);
            if index > 0 && y - rows[index - 1].bottom < rows[index].top - y {
                index -= 1;
            }
            &rows[index]
        };
        for line in [row.lines.start, row.lines.end.saturating_sub(1)] {
            if let Some(caret) = grid.caret(line)
                && (x - caret.x).abs() <= 0.5
                && boxes
                    .get(line)
                    .is_some_and(|b| y >= b.top && y < b.bottom())
            {
                return Some(line);
            }
        }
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
        cell.children
            .line_at(x, y, boxes)
            .or_else(|| Some(cell.line_at_y(boxes, y)))
    }

    pub fn visible(&self, top: f32, bottom: f32) -> Option<Range<usize>> {
        let grid = self.0.as_ref()?;
        let rows = &grid.rows;
        if grid.overlap {
            let mut matches = rows
                .iter()
                .filter(|row| row.bottom > top && row.top < bottom);
            let Some(row) = matches.next() else {
                return Some(0..0);
            };
            return Some(matches.fold(row.lines.clone(), |range, row| {
                range.start.min(row.lines.start)..range.end.max(row.lines.end)
            }));
        }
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
        self.0
            .as_ref()
            .filter(|g| !g.rows.is_empty())
            .map(|g| g.extent)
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
            let mut bottom = 0.0f32;
            let mut pictures = self.pictures().iter().peekable();
            for (i, row) in grid.rows.iter().take(style.max_lines).enumerate() {
                if !fits(row.top, row.bottom) {
                    break;
                }
                bottom = bottom.max(row.bottom);
                while let Some(item) = pictures.next_if(|item| item.line < row.lines.end) {
                    bottom = bottom.max(item.bounds.y + item.bounds.height);
                }
                if row.complete {
                    chosen = (i + 1, row.lines.end, bottom);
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

    pub fn frames(&self) -> impl Iterator<Item = TableCellFrame<'_>> + '_ {
        let mut levels: [&[Cell]; TableCell::MAX_DEPTH as usize] =
            [&[]; TableCell::MAX_DEPTH as usize];
        if let Some(data) = &self.0 {
            levels[0] = &data.cells;
        }
        let mut depth = 0usize;
        std::iter::from_fn(move || {
            loop {
                if let Some((next, tail)) = levels[depth].split_first() {
                    levels[depth] = tail;
                    if let Some(children) = &next.children.0
                        && depth + 1 < levels.len()
                    {
                        depth += 1;
                        levels[depth] = &children.cells;
                    }
                    return Some(next.frame());
                }
                depth = depth.checked_sub(1)?;
            }
        })
    }
    pub fn shifted(mut self, limit: usize, top: f32) -> Self {
        self.translate(top);
        if let Some(data) = &mut self.0 {
            let grid = Arc::make_mut(data);
            grid.cells.retain(|cell| cell.lines.end <= limit);
            if let Some(floats) = grid.floats.as_mut().map(Arc::make_mut) {
                floats.pictures.retain(|p| p.line < limit);
                floats.bands.truncate(limit);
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
            data.floats.as_ref().map_or(0, |f| {
                std::mem::size_of_val(&*f.pictures) + std::mem::size_of_val(&*f.bands)
            }) + std::mem::size_of_val(&*data.cells)
                + data
                    .cells
                    .iter()
                    .map(|c| {
                        c.children.allocated_bytes()
                            + c.segments.as_deref().map_or(0, std::mem::size_of_val)
                    })
                    .sum::<usize>()
                + std::mem::size_of_val(&*data.carets)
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
    gaps: &[f32],
    rows: &mut Vec<Row>,
    floats: Option<&Floats>,
) -> f32 {
    let first = cells[0].meta;
    let n = usize::from(first.rows);
    let spacing = first.table.gap();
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
        if cell.meta.format.vertical == xrack_runtime::TextVerticalAlignment::Top
            && cell.children.edge_x(cell.lines.start).is_none()
        {
            baselines[r] =
                baselines[r].max(cell.padding[0] + boxes[cell.lines.start].metrics.above);
        }
    }
    for cell in cells.iter_mut() {
        if cell.children.edge_x(cell.lines.start).is_none() {
            let line = &mut boxes[cell.lines.start];
            if cell.meta.format.vertical == xrack_runtime::TextVerticalAlignment::Top {
                line.metrics.above = baselines[usize::from(cell.meta.row)];
            } else {
                line.metrics.above += cell.padding[0];
            }
        }
        if cell.children.edge_x(cell.lines.end - 1).is_none() {
            boxes[cell.lines.end - 1].metrics.below += cell.padding[2];
        }
        cell.rect.height = cell.children.flow(
            cell.lines.clone(),
            boxes,
            gaps,
            [cell.padding[0], cell.padding[2]],
            floats,
        );
    }
    for merged in [false, true] {
        for cell in cells.iter().filter(|c| (c.meta.row_span > 1) == merged) {
            let r = usize::from(cell.meta.row);
            let span = usize::from(cell.meta.row_span);
            let content = cell.rect.height;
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
    for cell in cells.iter_mut() {
        let r = usize::from(cell.meta.row);
        cell.rect.y = starts[r];
        let content = cell.rect.height;
        cell.rect.height = starts[r + usize::from(cell.meta.row_span)] - spacing - starts[r];
        let free = (cell.rect.height - content).max(0.);
        let origin = cell.rect.y
            + match cell.meta.format.vertical {
                xrack_runtime::TextVerticalAlignment::Top => 0.,
                xrack_runtime::TextVerticalAlignment::Center => free * 0.5,
                xrack_runtime::TextVerticalAlignment::Bottom => free,
            };
        for line in &mut boxes[cell.lines.clone()] {
            line.top += origin;
        }
        cell.children.translate(origin);
    }
    super::table_borders::resolve(cells);
    y - spacing
}
