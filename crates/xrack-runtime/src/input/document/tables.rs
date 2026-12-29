//! A table is a rectangular sequence of cell paragraphs in row-major order.
//! Cell separators are ordinary line breaks. Geometry, header roles and
//! navigation use these annotations and never consume extra caret offsets.
use super::{
    DocumentBlock, DocumentBlockKind, ParagraphStyle, StyledParagraph, StyledText, StyledTextError,
};
use StyledTextError::InvalidTable;
use std::ops::Range;

/// Zero-based coordinates. Each cell owns one editable paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCell {
    pub rows: u16,
    pub columns: u16,
    pub row: u16,
    pub column: u16,
    pub header: bool,
}

impl TableCell {
    pub const MAX_CELLS: usize = 4096;
    pub const MAX_COLUMNS: usize = 64;

    pub fn index(self) -> usize {
        self.row as usize * self.columns as usize + self.column as usize
    }
    pub fn count(self) -> usize {
        self.rows as usize * self.columns as usize
    }
    pub fn is_valid(self) -> bool {
        self.row < self.rows
            && self.column < self.columns
            && self.columns as usize <= Self::MAX_COLUMNS
            && self.count() <= Self::MAX_CELLS
    }
}

/// Stage cells until the final row fixes the rectangular dimensions.
/// HTML and Markdown use the same limits and row/column validation.
#[derive(Default)]
pub(crate) struct TableBuilder {
    alignments: Vec<pulldown_cmark::Alignment>,
    width: Option<usize>,
    cells: Vec<StyledParagraph>,
    row_start: Option<usize>,
    header: bool,
    current: Option<(usize, ParagraphStyle, bool)>,
    paragraph_started: bool,
}

impl TableBuilder {
    pub fn new(alignments: Vec<pulldown_cmark::Alignment>) -> Result<Self, StyledTextError> {
        if alignments.len() > TableCell::MAX_COLUMNS {
            return Err(InvalidTable);
        }
        Ok(Self {
            width: (!alignments.is_empty()).then_some(alignments.len()),
            alignments,
            ..Default::default()
        })
    }
    pub fn in_cell(&self) -> bool {
        self.current.is_some()
    }
    pub fn begin_row(&mut self, header: bool) -> Result<(), StyledTextError> {
        if self.row_start.is_some() {
            return Err(InvalidTable);
        }
        self.row_start = Some(self.cells.len());
        self.header = header;
        Ok(())
    }
    pub fn begin_cell(
        &mut self,
        text: &mut String,
        mut style: ParagraphStyle,
        header: bool,
    ) -> Result<(), StyledTextError> {
        let column = self.cells.len() - self.row_start.ok_or(InvalidTable)?;
        if self.in_cell()
            || self.cells.len() >= TableCell::MAX_CELLS
            || column >= TableCell::MAX_COLUMNS
        {
            return Err(InvalidTable);
        }
        use crate::TextHorizontalAlignment as H;
        use pulldown_cmark::Alignment as A;
        if let Some(align) = self.alignments.get(column) {
            style.alignment = match align {
                A::Left => Some(H::Left),
                A::Center => Some(H::Center),
                A::Right => Some(H::Right),
                A::None => None,
            };
        }
        text.push('\n');
        self.current = Some((text.len(), style, header || self.header));
        self.paragraph_started = false;
        Ok(())
    }
    pub fn paragraph(
        &mut self,
        style: ParagraphStyle,
        position: usize,
    ) -> Result<(), StyledTextError> {
        let (start, current, _) = self.current.as_mut().ok_or(InvalidTable)?;
        if self.paragraph_started || position != *start {
            return Err(InvalidTable);
        }
        *current = style;
        self.paragraph_started = true;
        Ok(())
    }
    pub fn end_cell(&mut self, text: &str) -> Result<(), StyledTextError> {
        let (start, mut style, header) = self.current.take().ok_or(InvalidTable)?;
        if text[start..].contains(['\r', '\n']) || style.heading.is_some() || style.list.is_some() {
            return Err(InvalidTable);
        }
        style.cell = Some(TableCell {
            row: 0,
            column: 0,
            rows: 0,
            columns: 0,
            header,
        });
        self.cells.push(StyledParagraph {
            start,
            end: text.len(),
            style,
        });
        Ok(())
    }
    pub fn end_row(&mut self) -> Result<(), StyledTextError> {
        let length = self.cells.len() - self.row_start.take().ok_or(InvalidTable)?;
        if length == 0 || self.in_cell() || *self.width.get_or_insert(length) != length {
            return Err(InvalidTable);
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<Vec<StyledParagraph>, StyledTextError> {
        let width = self.width.ok_or(InvalidTable)?;
        if self.row_start.is_some() || self.in_cell() || self.cells.is_empty() {
            return Err(InvalidTable);
        }
        let rows = self.cells.len() / width;
        for (i, paragraph) in self.cells.iter_mut().enumerate() {
            let cell = paragraph.style.cell.as_mut().ok_or(InvalidTable)?;
            cell.row = (i / width) as u16;
            cell.column = (i % width) as u16;
            cell.rows = rows as u16;
            cell.columns = width as u16;
        }
        Ok(self.cells)
    }
}

#[derive(Default)]
struct Sequence {
    pending: Option<(u16, u16, usize)>,
}
impl Sequence {
    fn accept(&mut self, cell: Option<TableCell>) -> Result<(), StyledTextError> {
        let Some(cell) = cell else {
            return self.complete();
        };
        let expected = self.pending.unwrap_or((cell.rows, cell.columns, 0));
        if !cell.is_valid() || expected != (cell.rows, cell.columns, cell.index()) {
            return Err(StyledTextError::InvalidTable);
        }
        let next = cell.index() + 1;
        self.pending = (next < cell.count()).then_some((cell.rows, cell.columns, next));
        Ok(())
    }
    fn complete(&self) -> Result<(), StyledTextError> {
        if self.pending.is_some() {
            Err(StyledTextError::InvalidTable)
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
        let cell = TableCell {
            rows: u16::try_from(rows).map_err(|_| StyledTextError::InvalidTable)?,
            columns: u16::try_from(columns).map_err(|_| StyledTextError::InvalidTable)?,
            row: 0,
            column: 0,
            header: false,
        };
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
