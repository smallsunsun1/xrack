//! A table holds a sequence of editable anchors in row-major order. Covered
//! slots never introduce a dummy character, selection stop or extra tab stop.
//! LF separates top-level anchors. U+2028 breaks a line. U+2029 separates
//! paragraphs and nested anchors inside the same outer cell.
use super::{
    DocumentBlock, DocumentBlockKind, ParagraphStyle, StyledParagraph, StyledText, StyledTextError,
};
use crate::{Color, ParagraphSpace};
use StyledTextError::InvalidTable;
use std::ops::Range;

/// A preferred width. Percent values are in hundredths of one percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableWidth {
    #[default]
    Auto,
    Pixels(u16),
    Percent(u16),
}

impl TableWidth {
    pub fn pixels(width: f64) -> Option<Self> {
        (1.0..=16384.)
            .contains(&width)
            .then(|| Self::Pixels(width.round() as u16))
    }
    pub fn percent(width: f64) -> Option<Self> {
        (0.01..=100.)
            .contains(&width)
            .then(|| Self::Percent((width * 100.).round() as u16))
    }
    pub fn percent_value(self) -> f64 {
        match self {
            Self::Percent(n) => f64::from(n) / 100.,
            _ => 0.,
        }
    }
    pub fn pixels_value(self) -> f64 {
        match self {
            Self::Pixels(n) => f64::from(n),
            _ => 0.,
        }
    }
    pub fn is_valid(self) -> bool {
        matches!(
            self,
            Self::Auto | Self::Pixels(1..=16384) | Self::Percent(1..=10000)
        )
    }

    pub fn preferred(self, available: f32) -> Option<f32> {
        match self {
            Self::Pixels(n) => Some(f32::from(n)),
            Self::Percent(n) if available.is_finite() && available < f32::MAX => {
                Some(available * (f32::from(n) / 10000.))
            }
            _ => None,
        }
    }
}

/// CSS line styles accepted by the rich text importer and the table painter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableBorderStyle {
    None,
    Dotted,
    Dashed,
    DotDash,
    DotDotDash,
    Solid,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

impl TableBorderStyle {
    pub const fn css(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Dotted => "dotted",
            Self::Dashed => "dashed",
            Self::DotDash => "dot-dash",
            Self::DotDotDash => "dot-dot-dash",
            Self::Solid => "solid",
            Self::Double => "double",
            Self::Groove => "groove",
            Self::Ridge => "ridge",
            Self::Inset => "inset",
            Self::Outset => "outset",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::None,
            Self::Dotted,
            Self::Dashed,
            Self::DotDash,
            Self::DotDotDash,
            Self::Solid,
            Self::Double,
            Self::Groove,
            Self::Ridge,
            Self::Inset,
            Self::Outset,
        ]
        .into_iter()
        .find(|s| s.css().eq_ignore_ascii_case(value))
    }
}

/// An absent component inherits the corresponding table setting. An explicit
/// zero width or "none" style hides the line without losing the other values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableBorder {
    pub width: Option<ParagraphSpace>,
    pub color: Option<Color>,
    pub style: Option<TableBorderStyle>,
}

impl TableBorder {
    pub fn pixels(self) -> f32 {
        if self.style == Some(TableBorderStyle::None) {
            0.
        } else {
            self.width.map_or(1., |v| v.pixels())
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableFormat {
    pub float: Option<super::FloatSide>,
    pub page_breaks: super::PageBreaks,
    pub width: TableWidth,
    pub spacing: ParagraphSpace,
    pub padding: Option<ParagraphSpace>,
    pub border: TableBorder,
    pub collapsed: bool,
}

impl TableFormat {
    pub fn gap(self) -> f32 {
        if self.collapsed {
            0.
        } else {
            self.spacing.pixels()
        }
    }
}

/// Cell padding and borders are in top, right, bottom, left order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableCellFormat {
    pub vertical: crate::TextVerticalAlignment,
    pub background: Option<Color>,
    pub width: TableWidth,
    pub padding: Option<[ParagraphSpace; 4]>,
    pub borders: [TableBorder; 4],
}

/// Zero-based coordinates of the top-left slot, with the anchor ordinal
/// kept separately to support constant-time lookup of the enclosing grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCell {
    /// Zero for an outer table. Child grids use the parent's depth plus one.
    pub depth: u8,
    pub rows: u16,
    pub columns: u16,
    pub row: u16,
    pub column: u16,
    pub row_span: u16,
    pub column_span: u16,
    pub header: bool,
    pub ordinal: u16,
    pub anchors: u16,
    pub table: TableFormat,
    pub format: TableCellFormat,
}

impl TableCell {
    pub const MAX_DEPTH: u8 = 8;
    pub const MAX_CELLS: usize = 4096;
    pub const MAX_COLUMNS: usize = 64;

    pub fn single(rows: u16, columns: u16, row: u16, column: u16) -> Self {
        Self {
            depth: 0,
            rows,
            columns,
            row,
            column,
            header: false,
            row_span: 1,
            column_span: 1,
            ordinal: row.saturating_mul(columns).saturating_add(column),
            anchors: rows.saturating_mul(columns),
            table: TableFormat::default(),
            format: TableCellFormat::default(),
        }
    }

    pub fn resolved_borders(self) -> [TableBorder; 4] {
        self.format.borders.map(|b| TableBorder {
            width: b.width.or(self.table.border.width),
            style: b.style.or(self.table.border.style),
            color: b.color.or(self.table.border.color),
        })
    }

    pub fn index(self) -> usize {
        usize::from(self.ordinal)
    }
    pub fn count(self) -> usize {
        usize::from(self.anchors)
    }

    pub fn is_valid(self) -> bool {
        let slots = usize::from(self.rows) * usize::from(self.columns);
        self.depth < Self::MAX_DEPTH
            && self.columns as usize <= Self::MAX_COLUMNS
            && slots <= Self::MAX_CELLS
            && self.row_span > 0
            && self.column_span > 0
            && self
                .row
                .checked_add(self.row_span)
                .is_some_and(|n| n <= self.rows)
            && self
                .column
                .checked_add(self.column_span)
                .is_some_and(|n| n <= self.columns)
            && self.ordinal < self.anchors
            && self.count() <= slots
            && self.table.width.is_valid()
            && self.format.width.is_valid()
    }
    pub fn covers(self, row: u16, column: u16) -> bool {
        self.row <= row
            && row - self.row < self.row_span
            && self.column <= column
            && column - self.column < self.column_span
    }
}

fn mask(columns: u16) -> u64 {
    if columns == 64 {
        u64::MAX
    } else {
        (1u64 << columns) - 1
    }
}

/// One 64-bit occupancy mask per logical row. Validate rectangles before
/// allocating or resolving images, even when every remaining slot is covered.
#[derive(Default)]
struct Coverage(Vec<u64>);
impl Coverage {
    fn used(&self, row: u16) -> u64 {
        self.0.get(usize::from(row)).copied().unwrap_or(0)
    }
    fn claim(&mut self, cell: TableCell) -> Result<(), StyledTextError> {
        let last = cell.row.checked_add(cell.row_span).ok_or(InvalidTable)?;
        let end = cell
            .column
            .checked_add(cell.column_span)
            .ok_or(InvalidTable)?;
        if cell.row_span == 0
            || cell.column_span == 0
            || usize::from(end) > TableCell::MAX_COLUMNS
            || usize::from(last) * usize::from(end) > TableCell::MAX_CELLS
        {
            return Err(InvalidTable);
        }
        let bits = mask(cell.column_span) << cell.column;
        if self.0.len() < last as usize {
            self.0.resize(last as usize, 0);
        }
        for row in &mut self.0[usize::from(cell.row)..usize::from(last)] {
            if *row & bits != 0 {
                return Err(InvalidTable);
            }
            *row |= bits;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct TableBuilder {
    alignments: Vec<pulldown_cmark::Alignment>,
    width: Option<u16>,
    cells: Vec<StyledParagraph>,
    depth: u8,
    anchors: u16,
    base: ParagraphStyle,
    rows: u16,
    in_row: bool,
    header: bool,
    current: Option<(usize, ParagraphStyle, TableCell)>,
    paragraph_started: bool,
    occupied: Coverage,
    pub format: TableFormat,
}

impl TableBuilder {
    pub fn new(
        depth: usize,
        alignments: Vec<pulldown_cmark::Alignment>,
    ) -> Result<Self, StyledTextError> {
        if depth >= usize::from(TableCell::MAX_DEPTH) || alignments.len() > TableCell::MAX_COLUMNS {
            return Err(InvalidTable);
        }
        Ok(Self {
            depth: depth as u8,
            // Pipe tables use a single grid line between adjacent cells.
            // HTML provides its own format, including the separate model.
            format: if alignments.is_empty() {
                TableFormat::default()
            } else {
                TableFormat {
                    collapsed: true,
                    padding: ParagraphSpace::from_pixels(4.),
                    border: TableBorder {
                        width: ParagraphSpace::from_pixels(1.),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            },
            width: (!alignments.is_empty()).then_some(alignments.len() as u16),
            alignments,
            ..Default::default()
        })
    }
    pub fn in_cell(&self) -> bool {
        self.current.is_some()
    }
    pub fn begin_row(&mut self, header: bool) -> Result<(), StyledTextError> {
        if self.in_row || usize::from(self.rows) >= TableCell::MAX_CELLS {
            return Err(InvalidTable);
        }
        self.in_row = true;
        self.header = header;
        Ok(())
    }
    pub fn begin_cell(
        &mut self,
        text: &mut String,
        mut style: ParagraphStyle,
        header: bool,
        span: (u16, u16),
        format: TableCellFormat,
    ) -> Result<(), StyledTextError> {
        if !self.in_row || self.in_cell() || usize::from(self.anchors) >= TableCell::MAX_CELLS {
            return Err(InvalidTable);
        }
        let column = self.occupied.used(self.rows).trailing_ones() as u16;
        let mut cell = TableCell::single(0, 0, self.rows, column);
        cell.depth = self.depth;
        cell.ordinal = self.anchors;
        self.anchors += 1;
        cell.header = header || self.header;
        (cell.row_span, cell.column_span) = span;
        cell.format = format;
        cell.table = self.format;
        self.occupied.claim(cell)?;
        if self.width.is_some_and(|w| column + cell.column_span > w) {
            return Err(InvalidTable);
        }
        use crate::TextHorizontalAlignment as H;
        use pulldown_cmark::Alignment as A;
        if let Some(align) = self.alignments.get(column as usize) {
            style.alignment = match align {
                A::Left | A::None => Some(H::Left),
                A::Center => Some(H::Center),
                A::Right => Some(H::Right),
            };
        }
        text.push(if self.depth == 0 { '\n' } else { '\u{2029}' });
        self.base = style;
        self.current = Some((text.len(), style, cell));
        self.paragraph_started = false;
        Ok(())
    }

    pub fn paragraph(
        &mut self,
        style: ParagraphStyle,
        text: &mut String,
    ) -> Result<(), StyledTextError> {
        let (start, _, cell) = self.current.ok_or(InvalidTable)?;
        if self.paragraph_started || text.len() != start {
            self.finish_part(text)?;
            text.push('\u{2029}');
        }
        self.current = Some((text.len(), style, cell));
        self.paragraph_started = true;
        Ok(())
    }

    pub fn style_at_mut(&mut self, offset: usize) -> Option<&mut ParagraphStyle> {
        if let Some((_, style, _)) = self
            .current
            .as_mut()
            .filter(|(start, _, _)| *start == offset)
        {
            return Some(style);
        }
        self.cells
            .binary_search_by_key(&offset, |p| p.start)
            .ok()
            .map(|i| &mut self.cells[i].style)
    }

    pub fn update(&mut self, style: ParagraphStyle) {
        if let Some((_, current, _)) = self.current.as_mut() {
            *current = style;
        }
    }

    fn finish_part(&mut self, text: &str) -> Result<(), StyledTextError> {
        let (start, mut style, cell) = self.current.ok_or(InvalidTable)?;
        if text[start..].contains(['\r', '\n', '\u{2029}']) {
            return Err(InvalidTable);
        }
        style.cell = Some(cell);
        self.cells.push(StyledParagraph {
            start,
            end: text.len(),
            style,
        });
        Ok(())
    }

    pub fn begin_child(&mut self, text: &str) -> Result<(), StyledTextError> {
        self.finish_part(text)
    }

    pub fn keep_child_break(&mut self) {
        self.paragraph_started = true;
    }

    pub fn end_child(
        &mut self,
        parts: Vec<StyledParagraph>,
        text: &mut String,
    ) -> Result<(), StyledTextError> {
        let (_, _, cell) = self.current.ok_or(InvalidTable)?;
        self.cells.extend(parts);
        text.push('\u{2029}');
        self.current = Some((text.len(), self.base, cell));
        self.paragraph_started = false;
        Ok(())
    }

    pub fn end_cell(&mut self, text: &str) -> Result<(), StyledTextError> {
        self.finish_part(text)?;
        self.current = None;
        Ok(())
    }

    pub fn end_row(&mut self) -> Result<(), StyledTextError> {
        let used = self.occupied.used(self.rows);
        let width = *self.width.get_or_insert(used.trailing_ones() as u16);
        if !self.in_row
            || self.in_cell()
            || width == 0
            || used != mask(width)
            || usize::from(width) * (usize::from(self.rows) + 1) > TableCell::MAX_CELLS
        {
            return Err(InvalidTable);
        }
        self.rows += 1;
        self.in_row = false;
        Ok(())
    }

    pub fn finish(mut self) -> Result<Vec<StyledParagraph>, StyledTextError> {
        let columns = self.width.ok_or(InvalidTable)?;
        if self.in_row
            || self.in_cell()
            || self.cells.is_empty()
            || self.occupied.0.len() != usize::from(self.rows)
        {
            return Err(InvalidTable);
        }
        for p in &mut self.cells {
            let cell = p.style.cell.as_mut().ok_or(InvalidTable)?;
            if cell.depth != self.depth {
                continue;
            }
            cell.rows = self.rows;
            cell.columns = columns;
            cell.anchors = self.anchors;
            if !cell.is_valid() {
                return Err(InvalidTable);
            }
        }
        Ok(self.cells)
    }
}

#[derive(Default)]
struct Sequence {
    pending: Option<TableCell>,
    covered: Coverage,
    slots: usize,
}

impl Sequence {
    fn accept(&mut self, cell: Option<TableCell>) -> Result<(), StyledTextError> {
        let Some(cell) = cell else {
            return self.complete();
        };
        if !cell.is_valid() {
            return Err(InvalidTable);
        }
        if let Some(prev) = self.pending {
            if prev.rows != cell.rows
                || prev.columns != cell.columns
                || prev.anchors != cell.anchors
                || prev.table != cell.table
                || prev.ordinal + 1 != cell.ordinal
                || (prev.row, prev.column) >= (cell.row, cell.column)
            {
                return Err(InvalidTable);
            }
        } else if cell.index() != 0 || (cell.row, cell.column) != (0, 0) {
            return Err(InvalidTable);
        }
        self.covered.claim(cell)?;
        self.slots += usize::from(cell.row_span) * usize::from(cell.column_span);
        if cell.index() + 1 == cell.count() {
            if self.slots != usize::from(cell.rows) * usize::from(cell.columns) {
                return Err(InvalidTable);
            }
            self.pending = None;
            self.slots = 0;
            self.covered.0.clear();
        } else {
            self.pending = Some(cell);
        }
        Ok(())
    }
    fn complete(&self) -> Result<(), StyledTextError> {
        if self.pending.is_some() {
            Err(InvalidTable)
        } else {
            Ok(())
        }
    }
}

/// Map authored paragraphs to complete anchors. A parent can contain
/// another table, so a flat search by end offset cannot find its children.
/// Each group is stored in row-major order, parents before descendants.
#[derive(Default, Debug)]
pub(crate) struct TableIndex {
    groups: Vec<Vec<StyledParagraph>>,
    owners: Vec<usize>,
}

impl TableIndex {
    pub(crate) fn build(
        text: &str,
        lines: &[StyledParagraph],
        isolated: bool,
    ) -> Result<Self, StyledTextError> {
        let mut index = Self::default();
        if !lines.iter().any(|p| p.style.cell.is_some()) {
            return Ok(index);
        }
        index.owners = vec![usize::MAX; lines.len()];
        let mut cursor = 0;
        while let Some(p) = lines.get(cursor) {
            if p.style.cell.is_none() {
                cursor += 1;
                continue;
            }
            if p.start != 0
                && !text
                    .get(..p.start)
                    .is_some_and(|s| s.ends_with(['\r', '\n']))
            {
                return Err(InvalidTable);
            }
            let end = index.group(text, lines, &mut cursor, 0, isolated)?;
            if end != text.len() && !text.get(end..).is_some_and(|s| s.starts_with(['\r', '\n'])) {
                return Err(InvalidTable);
            }
        }
        Ok(index)
    }

    fn group(
        &mut self,
        text: &str,
        lines: &[StyledParagraph],
        cursor: &mut usize,
        depth: u8,
        isolated: bool,
    ) -> Result<usize, StyledTextError> {
        if depth >= TableCell::MAX_DEPTH {
            return Err(InvalidTable);
        }
        let group = self.groups.len();
        self.groups.push(Vec::new());
        let mut sequence = Sequence::default();
        let mut end = 0;
        loop {
            let mut anchor = lines.get(*cursor).copied().ok_or(InvalidTable)?;
            let meta = anchor
                .style
                .cell
                .filter(|m| m.is_valid() && m.depth == depth)
                .ok_or(InvalidTable)?;
            if !isolated {
                sequence.accept(Some(meta))?;
            }
            if !self.groups[group].is_empty() {
                let gap = text.get(end..anchor.start);
                if !(if depth == 0 {
                    matches!(gap, Some("\n" | "\r" | "\r\n"))
                } else {
                    gap == Some("\u{2029}")
                }) {
                    return Err(InvalidTable);
                }
            }
            loop {
                let p = lines
                    .get(*cursor)
                    .filter(|p| p.style.cell == Some(meta))
                    .ok_or(InvalidTable)?;
                self.owners[*cursor] = group;
                end = p.end;
                *cursor += 1;
                let Some(next) = lines.get(*cursor) else {
                    break;
                };
                if text.get(end..next.start) != Some("\u{2029}") {
                    break;
                }
                match next.style.cell {
                    Some(child) if child.depth == depth + 1 => {
                        end = self.group(text, lines, cursor, depth + 1, false)?;
                        let resume = lines.get(*cursor).ok_or(InvalidTable)?;
                        if text.get(end..resume.start) != Some("\u{2029}") {
                            return Err(InvalidTable);
                        }
                        // The parent resumes with an independently styled
                        // paragraph, even when there is no trailing text.
                    }
                    Some(other) if other == meta => {}
                    _ => break,
                }
            }
            anchor.end = end;
            self.groups[group].push(anchor);
            if isolated || sequence.pending.is_none() {
                break;
            }
        }
        Ok(end)
    }

    fn at(&self, index: usize) -> Option<&[StyledParagraph]> {
        self.groups.get(*self.owners.get(index)?).map(Vec::as_slice)
    }
}

pub(crate) fn validate_paragraphs(
    text: &str,
    lines: &[StyledParagraph],
) -> Result<(), StyledTextError> {
    TableIndex::build(text, lines, false).map(|_| ())
}

pub(super) fn validate_blocks(blocks: &[DocumentBlock]) -> Result<(), StyledTextError> {
    let mut sequence = Sequence::default();
    for block in blocks {
        sequence.accept(match &block.kind {
            DocumentBlockKind::Image { .. } => None,
            DocumentBlockKind::Paragraph(doc) => {
                let cell = doc.paragraph_style_at(0).cell;
                if cell.is_some_and(|m| m.depth != 0)
                    || doc.paragraphs().iter().any(|p| p.style.cell.is_some())
                        && doc.table_cell_at(0).is_none()
                {
                    return Err(InvalidTable);
                }
                cell
            }
        })?;
    }
    sequence.complete()
}

impl StyledText {
    /// Construct an empty grid, with an editable insertion point on
    /// either side. No trailing placeholder glyphs are required.
    pub fn table(rows: i64, columns: i64) -> Result<Self, StyledTextError> {
        let cell = TableCell::single(
            u16::try_from(rows).map_err(|_| StyledTextError::InvalidTable)?,
            u16::try_from(columns).map_err(|_| StyledTextError::InvalidTable)?,
            0,
            0,
        );
        if !cell.is_valid() {
            return Err(StyledTextError::InvalidTable);
        }
        let cells = (0..cell.count())
            .map(|i| {
                let (row, column) = (i as u16 / cell.columns, i as u16 % cell.columns);
                StyledParagraph {
                    start: i + 1,
                    end: i + 1,
                    style: ParagraphStyle {
                        cell: Some(TableCell {
                            row,
                            column,
                            ordinal: i as u16,
                            ..cell
                        }),
                        ..Default::default()
                    },
                }
            })
            .collect();
        Self::from_plain_text("\n".repeat(cell.count() + 1)).with_paragraphs(cells)
    }

    /// The complete innermost anchor, including all subparagraphs.
    pub fn table_cell_at(&self, offset: usize) -> Option<&StyledParagraph> {
        let entries = self.paragraphs();
        let index = entries.partition_point(|p| p.end < offset);
        let p = entries.get(index).filter(|p| p.start <= offset)?;
        let meta = p.style.cell?;
        let group = self.table_index().at(index)?;
        group.get(if group.len() == 1 { 0 } else { meta.index() })
    }

    /// All cells of the innermost table. A standalone block without its
    /// neighboring anchors has no complete outer table.
    pub fn table_at(&self, offset: usize) -> Option<&[StyledParagraph]> {
        let entries = self.paragraphs();
        let index = entries.partition_point(|p| p.end < offset);
        let meta = entries
            .get(index)
            .filter(|p| p.start <= offset)?
            .style
            .cell?;
        self.table_index()
            .at(index)
            .filter(|group| group.len() == meta.count())
    }

    /// One group per complete grid, with parents preceding children.
    #[doc(hidden)]
    pub fn tables(&self) -> impl Iterator<Item = &[StyledParagraph]> + '_ {
        self.table_index()
            .groups
            .iter()
            .filter(|g| {
                g.first()
                    .and_then(|p| p.style.cell)
                    .is_some_and(|c| c.count() == g.len())
            })
            .map(Vec::as_slice)
    }

    pub fn table_range_at(&self, offset: usize) -> Option<Range<usize>> {
        let cells = self.table_at(offset)?;
        Some(cells.first()?.start..cells.last()?.end)
    }

    /// Return the next or previous cell, without moving out of the table.
    pub fn adjacent_cell(&self, offset: usize, backward: bool) -> Option<Range<usize>> {
        let cells = self.table_at(offset)?;
        let index = cells.partition_point(|p| p.end < offset);
        let p = cells.get(if backward {
            index.checked_sub(1)?
        } else {
            index + 1
        })?;
        Some(p.start..p.end)
    }
}
