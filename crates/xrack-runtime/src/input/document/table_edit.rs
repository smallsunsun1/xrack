//! Structural edits are atomic. Recompose only the selected table and
//! shift surviving annotations outside it by the exact UTF-8 delta.
use super::{
    DocumentError, ParagraphBuilder, ParagraphStyle, StyledParagraph, StyledText, StyledTextError,
    TableCell,
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOperation {
    InsertRow,
    RemoveRow,
    InsertColumn,
    RemoveColumn,
    ToggleHeader,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableUpdate {
    pub document: StyledText,
    pub replaced: Range<usize>,
    pub inserted: Range<usize>,
    pub selection: Range<usize>,
}

impl TableOperation {
    fn dimensions(self, cell: TableCell) -> Result<(u16, u16), DocumentError> {
        let (rows, columns) = (cell.rows, cell.columns);
        let dims = match self {
            Self::InsertRow => (rows + 1, columns),
            Self::RemoveRow => (rows - 1, columns),
            Self::InsertColumn => (rows, columns + 1),
            Self::RemoveColumn => (rows, columns - 1),
            Self::ToggleHeader => (rows, columns),
            Self::Remove => (0, 0),
        };
        if dims.1 as usize > TableCell::MAX_COLUMNS
            || dims.0 as usize * dims.1 as usize > TableCell::MAX_CELLS
        {
            return Err(StyledTextError::InvalidTable.into());
        }
        Ok(dims)
    }
    fn source_index(self, cell: TableCell, row: u16, column: u16) -> Option<usize> {
        let locate = |r: u16, c: u16| r as usize * cell.columns as usize + c as usize;
        Some(match self {
            Self::InsertRow if row == cell.row + 1 => return None,
            Self::InsertColumn if column == cell.column + 1 => return None,
            Self::InsertRow if row > cell.row => locate(row - 1, column),
            Self::InsertColumn if column > cell.column => locate(row, column - 1),
            Self::RemoveRow if row >= cell.row => locate(row + 1, column),
            Self::RemoveColumn if column >= cell.column => locate(row, column + 1),
            _ => locate(row, column),
        })
    }
}

impl StyledText {
    /// Insert below or to the right. Removing the last row or column removes
    /// the grid. The returned selection is ready for immediate typing.
    pub fn edit_table(
        &self,
        offset: usize,
        operation: TableOperation,
    ) -> Result<TableUpdate, DocumentError> {
        self.check_editor_range(&(offset..offset))?;
        let cells = self
            .table_at(offset)
            .ok_or(DocumentError::InvalidPosition)?;
        let cell = self
            .paragraph_style_at(offset)
            .cell
            .ok_or(DocumentError::InvalidPosition)?;
        if operation == TableOperation::ToggleHeader {
            // A header is paragraph metadata. Keep adjacent, separately
            // authored links and the underlying text and image storage.
            let mut paragraphs = self.paragraphs().to_vec();
            let current = paragraphs.partition_point(|p| p.end < offset);
            let first = current - cell.column as usize;
            let selection = paragraphs[current].start..paragraphs[current].end;
            let row = &mut paragraphs[first..first + cell.columns as usize];
            let header = !row
                .iter()
                .all(|p| p.style.cell.is_some_and(|meta| meta.header));
            for p in row {
                p.style
                    .cell
                    .as_mut()
                    .ok_or(StyledTextError::InvalidTable)?
                    .header = header;
            }
            return Ok(TableUpdate {
                document: self.with_paragraphs(paragraphs)?,
                replaced: offset..offset,
                inserted: offset..offset,
                selection,
            });
        }
        let (rows, columns) = operation.dimensions(cell)?;
        let mut replaced = cells[0].start..cells[cells.len() - 1].end;
        if rows == 0 || columns == 0 {
            self.expand_empty_table(&mut replaced);
        }
        let target_row = (cell.row + u16::from(operation == TableOperation::InsertRow))
            .min(rows.saturating_sub(1));
        let target_column = (cell.column + u16::from(operation == TableOperation::InsertColumn))
            .min(columns.saturating_sub(1));
        let mut builder = ParagraphBuilder::default();
        builder.append(self, 0..replaced.start);
        let mut selection = replaced.start..replaced.start;
        let mut paragraphs = self
            .paragraphs()
            .iter()
            .take_while(|p| p.start < replaced.start)
            .copied()
            .collect::<Vec<_>>();
        let row_header = |r: u16| {
            let first = r as usize * cell.columns as usize;
            cells[first..first + cell.columns as usize]
                .iter()
                .all(|p| p.style.cell.is_some_and(|meta| meta.header))
        };
        for row in 0..rows {
            for column in 0..columns {
                if row != 0 || column != 0 {
                    builder.text.push('\n');
                }
                let start = builder.text.len();
                let source = operation
                    .source_index(cell, row, column)
                    .and_then(|i| cells.get(i));
                let mut style = source.map_or_else(ParagraphStyle::default, |p| p.style);
                if let Some(p) = source {
                    builder.append(self, p.start..p.end);
                }
                let header = if operation == TableOperation::InsertColumn && source.is_none() {
                    row_header(row)
                } else {
                    style.cell.is_some_and(|meta| meta.header)
                };
                style.cell = Some(TableCell {
                    rows,
                    columns,
                    row,
                    column,
                    header,
                });
                let end = builder.text.len();
                paragraphs.push(StyledParagraph { start, end, style });
                if row == target_row && column == target_column {
                    selection = start..end;
                }
            }
        }
        let inserted = replaced.start..builder.text.len();
        builder.append(self, replaced.end..self.text().len());
        let after = self
            .paragraphs()
            .partition_point(|p| p.start <= cells[cells.len() - 1].start);
        for p in &self.paragraphs()[after..] {
            if p.start >= replaced.end {
                paragraphs.push(StyledParagraph {
                    start: inserted.end + (p.start - replaced.end),
                    end: inserted.end + (p.end - replaced.end),
                    style: p.style,
                });
            }
        }
        let document = builder.finish()?.with_paragraphs(paragraphs)?;
        Ok(TableUpdate {
            document,
            replaced,
            inserted,
            selection,
        })
    }

    fn expand_empty_table(&self, range: &mut Range<usize>) {
        let suffix = &self.text()[range.end..];
        if suffix.starts_with("\r\n") {
            range.end += 2;
        } else if suffix.starts_with(['\r', '\n']) {
            range.end += 1;
        }
        let prefix = &self.text()[..range.start];
        if matches!(prefix, "\r" | "\n" | "\r\n")
            && self.paragraph_style_at(0) == ParagraphStyle::default()
        {
            range.start = 0;
        }
    }
}
