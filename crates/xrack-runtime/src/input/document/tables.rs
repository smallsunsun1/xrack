//! A table holds a sequence of editable anchors in row-major order. Covered
//! slots never introduce a dummy character, selection stop or extra tab stop.
//! LF separates cells. U+2028 and U+2029 separate lines inside one cell.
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

/// Optional pixel padding and border override the normal font-relative
/// padding and 1px border. Explicit zero disables the corresponding inset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableFormat {
    pub width: TableWidth,
    pub spacing: ParagraphSpace,
    pub padding: Option<ParagraphSpace>,
    pub border: Option<ParagraphSpace>,
    pub border_color: Option<Color>,
}

/// Cell padding is in top, right, bottom, left order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableCellFormat {
    pub width: TableWidth,
    pub padding: Option<[ParagraphSpace; 4]>,
    pub border: Option<ParagraphSpace>,
    pub border_color: Option<Color>,
}

/// Zero-based coordinates of the top-left slot, with the anchor ordinal
/// kept separately to support constant-time lookup of the enclosing grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCell {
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
    pub const MAX_CELLS: usize = 4096;
    pub const MAX_COLUMNS: usize = 64;

    pub fn single(rows: u16, columns: u16, row: u16, column: u16) -> Self {
        Self {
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

    pub fn index(self) -> usize {
        usize::from(self.ordinal)
    }
    pub fn count(self) -> usize {
        usize::from(self.anchors)
    }

    pub fn is_valid(self) -> bool {
        let slots = usize::from(self.rows) * usize::from(self.columns);
        self.columns as usize <= Self::MAX_COLUMNS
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
    rows: u16,
    in_row: bool,
    header: bool,
    current: Option<(usize, ParagraphStyle, TableCell)>,
    paragraph_started: bool,
    occupied: Coverage,
    pub format: TableFormat,
}

impl TableBuilder {
    pub fn new(alignments: Vec<pulldown_cmark::Alignment>) -> Result<Self, StyledTextError> {
        if alignments.len() > TableCell::MAX_COLUMNS {
            return Err(InvalidTable);
        }
        Ok(Self {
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
        if !self.in_row || self.in_cell() || self.cells.len() >= TableCell::MAX_CELLS {
            return Err(InvalidTable);
        }
        let column = self.occupied.used(self.rows).trailing_ones() as u16;
        let mut cell = TableCell::single(0, 0, self.rows, column);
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
                A::Left => Some(H::Left),
                A::Center => Some(H::Center),
                A::Right => Some(H::Right),
                A::None => None,
            };
        }
        text.push('\n');
        self.current = Some((text.len(), style, cell));
        self.paragraph_started = false;
        Ok(())
    }

    pub fn paragraph(
        &mut self,
        style: ParagraphStyle,
        text: &mut String,
    ) -> Result<(), StyledTextError> {
        let (start, current, _) = self.current.as_mut().ok_or(InvalidTable)?;
        if self.paragraph_started || text.len() != *start {
            text.push('\u{2029}');
        } else {
            *current = style;
        }
        self.paragraph_started = true;
        Ok(())
    }

    pub fn end_cell(&mut self, text: &str) -> Result<(), StyledTextError> {
        let (start, mut style, cell) = self.current.take().ok_or(InvalidTable)?;
        if text[start..].contains(['\r', '\n']) || style.heading.is_some() || style.list.is_some() {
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
        let count = self.cells.len() as u16;
        for (i, p) in self.cells.iter_mut().enumerate() {
            let cell = p.style.cell.as_mut().ok_or(InvalidTable)?;
            cell.rows = self.rows;
            cell.columns = columns;
            cell.anchors = count;
            cell.ordinal = i as u16;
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

pub(crate) fn validate_paragraphs(
    text: &str,
    lines: &[StyledParagraph],
) -> Result<(), StyledTextError> {
    let mut sequence = Sequence::default();
    let mut last = 0;
    for p in lines {
        if sequence.pending.is_some()
            && !matches!(text.get(last..p.start), Some("\n" | "\r" | "\r\n"))
        {
            return Err(StyledTextError::InvalidTable);
        }
        sequence.accept(p.style.cell)?;
        last = p.end;
    }
    sequence.complete()
}

pub(super) fn validate_blocks(blocks: &[DocumentBlock]) -> Result<(), StyledTextError> {
    let mut sequence = Sequence::default();
    for block in blocks {
        sequence.accept(match &block.kind {
            DocumentBlockKind::Image { .. } => None,
            DocumentBlockKind::Paragraph(doc) => doc.paragraph_style_at(0).cell,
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

    pub fn table_cell_at(&self, offset: usize) -> Option<&StyledParagraph> {
        let entries = self.paragraphs();
        let p = entries.get(entries.partition_point(|p| p.end < offset))?;
        (p.start <= offset && p.style.cell.is_some()).then_some(p)
    }

    /// All cells of the current table. An isolated block without the
    /// surrounding table has no neighbors and yields None.
    pub fn table_at(&self, offset: usize) -> Option<&[StyledParagraph]> {
        let entries = self.paragraphs();
        let index = entries.partition_point(|p| p.end < offset);
        let p = entries.get(index).filter(|p| p.start <= offset)?;
        let cell = p.style.cell.filter(|cell| cell.is_valid())?;
        let start = index.checked_sub(cell.index())?;
        let table = entries.get(start..start.checked_add(cell.count())?)?;
        Some(table)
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
