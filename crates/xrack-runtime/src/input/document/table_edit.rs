//! Structural edits operate on the rectangular coverage of each anchor.
//! Only anchors own document text. Spans can grow across inserted tracks
//! or shrink around deleted ones without copying or discarding their text.
use super::{
    DocumentError, ParagraphBuilder, ParagraphStyle, StyledParagraph, StyledText, StyledTextError,
    TableCell, TableWidth,
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOperation {
    InsertRow,
    RemoveRow,
    InsertColumn,
    RemoveColumn,
    ToggleHeader,
    MergeRight,
    MergeDown,
    Split,
    Width(TableWidth),
    ColumnWidth(TableWidth),
    Padding(Option<crate::ParagraphSpace>),
    Spacing(crate::ParagraphSpace),
    Border(Option<crate::ParagraphSpace>),
    BorderColor(Option<crate::Color>),
    CellVerticalAlignment(crate::TextVerticalAlignment),
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableUpdate {
    pub document: StyledText,
    pub replaced: Range<usize>,
    pub inserted: Range<usize>,
    pub selection: Range<usize>,
}

struct Anchor {
    meta: TableCell,
    style: ParagraphStyle,
    sources: Vec<Range<usize>>,
}

impl Anchor {
    fn new(row: u16, column: u16, basis: TableCell, header: bool) -> Self {
        let mut meta = TableCell::single(basis.rows, basis.columns, row, column);
        meta.depth = basis.depth;
        meta.header = header;
        meta.table = basis.table;
        Self {
            meta,
            style: ParagraphStyle::default(),
            sources: Vec::new(),
        }
    }
    fn at(p: &StyledParagraph) -> Result<Self, DocumentError> {
        let meta = p.style.cell.ok_or(StyledTextError::InvalidTable)?;
        let mut sources = Vec::new();
        if p.start < p.end {
            sources.push(p.start..p.end);
        }
        Ok(Self {
            meta,
            style: p.style,
            sources,
        })
    }
}

/// Return false only when the removed track contained the whole anchor.
fn resize_track(start: &mut u16, span: &mut u16, at: u16, insert: bool) -> bool {
    if insert {
        if *start >= at {
            *start += 1;
        } else if *start + *span > at {
            *span += 1;
        }
    } else if *start > at {
        *start -= 1;
    } else if *start + *span > at {
        *span -= 1;
    }
    *span != 0
}

struct GridEdit {
    cells: Vec<Anchor>,
    rows: u16,
    columns: u16,
    target: (u16, u16),
}
impl GridEdit {
    fn transform(
        source: &[StyledParagraph],
        cell: TableCell,
        op: TableOperation,
    ) -> Result<Self, DocumentError> {
        use TableOperation::*;
        let mut grid = Self {
            cells: source.iter().map(Anchor::at).collect::<Result<_, _>>()?,
            rows: cell.rows,
            columns: cell.columns,
            target: (cell.row, cell.column),
        };
        match op {
            InsertRow | RemoveRow | InsertColumn | RemoveColumn => {
                grid.resize(
                    cell,
                    matches!(op, InsertRow | RemoveRow),
                    matches!(op, InsertRow | InsertColumn),
                )?;
            }
            MergeRight | MergeDown => grid.merge(cell, op == MergeRight)?,
            Split => {
                if cell.column_span == 1 && cell.row_span == 1 {
                    return Err(DocumentError::InvalidPosition);
                }
                grid.cells[cell.index()].meta.row_span = 1;
                grid.cells[cell.index()].meta.column_span = 1;
                for row in cell.row..cell.row + cell.row_span {
                    for column in cell.column..cell.column + cell.column_span {
                        if (row, column) != grid.target {
                            let mut entry = Anchor::new(row, column, cell, cell.header);
                            entry.style = grid.cells[cell.index()].style;
                            entry.meta.format = cell.format;
                            entry.meta.format.width = TableWidth::Auto;
                            grid.cells.push(entry);
                        }
                    }
                }
            }
            Remove => {
                grid.cells.clear();
                grid.rows = 0;
                grid.columns = 0;
            }
            _ => return Err(DocumentError::InvalidPosition),
        }
        grid.cells.sort_by_key(|a| (a.meta.row, a.meta.column));
        let count = grid.cells.len() as u16;
        for (i, entry) in grid.cells.iter_mut().enumerate() {
            let meta = &mut entry.meta;
            meta.rows = grid.rows;
            meta.columns = grid.columns;
            meta.ordinal = i as u16;
            meta.anchors = count;
            entry.style.cell = Some(*meta);
        }
        Ok(grid)
    }

    fn resize(&mut self, cell: TableCell, rows: bool, insert: bool) -> Result<(), DocumentError> {
        let index = if rows { cell.row } else { cell.column };
        let span = if rows {
            cell.row_span
        } else {
            cell.column_span
        };
        let at = if insert { index + span } else { index };
        let dimension = if rows {
            &mut self.rows
        } else {
            &mut self.columns
        };
        *dimension = if insert {
            *dimension + 1
        } else {
            *dimension - 1
        };
        if self.columns as usize > TableCell::MAX_COLUMNS
            || usize::from(self.rows) * usize::from(self.columns) > TableCell::MAX_CELLS
        {
            return Err(StyledTextError::InvalidTable.into());
        }
        self.target = if rows {
            (at.min(self.rows.saturating_sub(1)), cell.column)
        } else {
            (cell.row, at.min(self.columns.saturating_sub(1)))
        };
        let tracks = usize::from(if rows { self.columns } else { self.rows });
        let mut taken = vec![false; tracks];
        let mut headers = vec![true; tracks];
        self.cells.retain_mut(|a| {
            let meta = &mut a.meta;
            let (from, span, other, extent) = if rows {
                (
                    &mut meta.row,
                    &mut meta.row_span,
                    meta.column,
                    meta.column_span,
                )
            } else {
                (
                    &mut meta.column,
                    &mut meta.column_span,
                    meta.row,
                    meta.row_span,
                )
            };
            if !resize_track(from, span, at, insert) {
                return false;
            }
            if insert {
                for i in usize::from(other)..usize::from(other + extent) {
                    headers[i] &= meta.header;
                    taken[i] |= *from <= at && at < *from + *span;
                }
            }
            true
        });
        if insert {
            for (i, covered) in taken.into_iter().enumerate() {
                if !covered {
                    let (row, column) = if rows { (at, i as u16) } else { (i as u16, at) };
                    self.cells
                        .push(Anchor::new(row, column, cell, !rows && headers[i]));
                }
            }
        }
        Ok(())
    }

    fn merge(&mut self, cell: TableCell, right: bool) -> Result<(), DocumentError> {
        let next = if right {
            (cell.row, cell.column + cell.column_span)
        } else {
            (cell.row + cell.row_span, cell.column)
        };
        let index = self
            .cells
            .iter()
            .position(|a| {
                let n = a.meta;
                (n.row, n.column) == next
                    && if right {
                        n.row_span == cell.row_span
                    } else {
                        n.column_span == cell.column_span
                    }
            })
            .ok_or(DocumentError::InvalidPosition)?;
        let neighbor = self.cells.remove(index);
        let first = &mut self.cells[cell.index()];
        if right {
            first.meta.column_span += neighbor.meta.column_span;
        } else {
            first.meta.row_span += neighbor.meta.row_span;
        }
        first.sources.extend(neighbor.sources);
        Ok(())
    }
}

impl StyledText {
    /// Embed complete blocks inside the current cell. Only the outer table
    /// uses LF. Rebase all styles, images and links onto the longer UTF-8
    /// separators before a host publishes the resulting edit.
    pub fn insert_cell_fragment(
        &self,
        range: Range<usize>,
        fragment: &StyledText,
    ) -> Result<TableUpdate, DocumentError> {
        self.check_editor_range(&range)?;
        self.check_table_edit(range.clone())?;
        let parent = self.paragraph_style_at(range.start);
        let meta = parent
            .cell
            .filter(|m| m.is_valid())
            .ok_or(DocumentError::InvalidPosition)?;
        let source = fragment.normalized_lines()?;
        let mut builder = ParagraphBuilder::default();
        builder.append(self, 0..range.start);
        let mut styles = Vec::new();
        let mut first_anchor = None;
        for part in super::paragraph_ranges(source.text()) {
            let style = source.paragraph_style_at(part.start);
            if part.start != 0 || style.cell.is_some() {
                builder.text.push('\u{2029}');
            }
            let mut next = if style == ParagraphStyle::default() {
                if part.start == 0 {
                    parent
                } else {
                    parent.continuation()
                }
            } else {
                style
            };
            if let Some(cell) = next.cell.as_mut().filter(|_| style.cell.is_some()) {
                cell.depth = cell
                    .depth
                    .checked_add(meta.depth + 1)
                    .filter(|&d| d < TableCell::MAX_DEPTH)
                    .ok_or(StyledTextError::InvalidTable)?;
                first_anchor.get_or_insert(builder.text.len());
            } else {
                next.cell = Some(meta);
            }
            styles.push((builder.text.len(), next));
            builder.append_through(&source, part);
        }
        if source
            .paragraph_style_at(source.text().len())
            .cell
            .is_some()
        {
            builder.text.push('\u{2029}');
            styles.push((builder.text.len(), parent.continuation()));
        }
        let inserted = range.start..builder.text.len();
        builder.append_through(self, range.end..self.text().len());
        let mut styles = styles.into_iter().peekable();
        let paragraphs = super::paragraph_ranges(&builder.text)
            .filter_map(|p| {
                while styles.peek().is_some_and(|(start, _)| *start < p.start) {
                    styles.next();
                }
                let mut style = if p.start < range.start {
                    self.paragraph_style_at(p.start)
                } else if p.start > inserted.end {
                    self.paragraph_style_at(range.end + (p.start - inserted.end))
                } else {
                    styles
                        .next_if(|&(start, _)| start == p.start)
                        .map_or(parent, |(_, s)| s)
                };
                style.rule &= p.is_empty();
                (style != ParagraphStyle::default()).then_some(StyledParagraph {
                    start: p.start,
                    end: p.end,
                    style,
                })
            })
            .collect();
        let output = builder.finish()?;
        let document = if self.text().contains(['\n', '\r']) {
            output.with_paragraphs(paragraphs)?
        } else {
            output.with_block_paragraphs(paragraphs)?
        };
        let caret = first_anchor
            .filter(|_| {
                source
                    .text()
                    .chars()
                    .all(|c| matches!(c, '\n' | '\u{2029}'))
            })
            .unwrap_or_else(|| super::grapheme_ceiling(document.text(), inserted.end));
        Ok(TableUpdate {
            document,
            replaced: range,
            inserted,
            selection: caret..caret,
        })
    }

    /// The caret always targets an anchor. Merging concatenates both runs
    /// of content with an in-cell break. Splitting leaves that content in
    /// the first cell. A single undo can recover the exact prior structure.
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
        use TableOperation::*;
        if !matches!(
            operation,
            InsertRow
                | RemoveRow
                | InsertColumn
                | RemoveColumn
                | Remove
                | MergeRight
                | MergeDown
                | Split
        ) {
            let mut paragraphs = self.paragraphs().to_vec();
            let first = paragraphs.partition_point(|p| p.start < cells[0].start);
            let limit = paragraphs.partition_point(|p| p.end <= cells[cells.len() - 1].end);
            let active = cells[cell.index()];
            let selection = active.start..active.end;
            let header = !cells
                .iter()
                .filter_map(|p| p.style.cell)
                .filter(|m| m.row == cell.row)
                .all(|m| m.header);
            for p in &mut paragraphs[first..limit] {
                let meta = p.style.cell.as_mut().ok_or(StyledTextError::InvalidTable)?;
                if meta.depth != cell.depth {
                    continue;
                }
                match operation {
                    ToggleHeader if meta.row == cell.row => meta.header = header,
                    Width(v) => meta.table.width = v,
                    ColumnWidth(v) if meta.column == cell.column && meta.column_span == 1 => {
                        meta.format.width = v
                    }
                    Padding(v) => meta.table.padding = v,
                    Spacing(v) => {
                        meta.table.spacing = v;
                        meta.table.collapsed = false;
                    }
                    Border(v) => meta.table.border.width = v,
                    BorderColor(v) => meta.table.border.color = v,
                    CellVerticalAlignment(value) if meta.ordinal == cell.ordinal => {
                        meta.format.vertical = value
                    }
                    _ => {}
                }
            }
            return Ok(TableUpdate {
                document: self.with_paragraphs(paragraphs)?,
                replaced: offset..offset,
                inserted: offset..offset,
                selection,
            });
        }
        let grid = GridEdit::transform(cells, cell, operation)?;
        let mut replaced = cells[0].start..cells[cells.len() - 1].end;
        if grid.cells.is_empty() {
            if cell.depth == 0 {
                self.expand_empty_table(&mut replaced);
            } else if self.text()[replaced.end..].starts_with('\u{2029}') {
                replaced.end += '\u{2029}'.len_utf8();
            }
        }
        let mut builder = ParagraphBuilder::default();
        builder.append(self, 0..replaced.start);
        let mut selection = replaced.start..replaced.start;
        let mut paragraphs = self
            .paragraphs()
            .iter()
            .take_while(|p| p.start < replaced.start)
            .copied()
            .collect::<Vec<_>>();
        for entry in grid.cells {
            if entry.meta.index() != 0 {
                builder
                    .text
                    .push(if cell.depth == 0 { '\n' } else { '\u{2029}' });
            }
            let start = builder.text.len();
            if entry.sources.is_empty() {
                paragraphs.push(StyledParagraph {
                    start,
                    end: start,
                    style: entry.style,
                });
            }
            for (i, source) in entry.sources.into_iter().enumerate() {
                let first = self
                    .paragraphs()
                    .partition_point(|p| p.start < source.start);
                let first_part = self
                    .paragraphs()
                    .get(first)
                    .ok_or(StyledTextError::InvalidTable)?;
                let mut style = first_part.style;
                style.cell = Some(entry.meta);
                let join = i > 0 && paragraphs.last().is_some_and(|p| p.style == style);
                if i > 0 {
                    builder
                        .text
                        .push(if join { '\u{2028}' } else { '\u{2029}' });
                }
                let base = builder.text.len();
                builder.append_through(self, source.clone());
                for p in self.paragraphs()[first..]
                    .iter()
                    .take_while(|p| p.end <= source.end)
                {
                    let mut style = p.style;
                    if style.cell.is_some_and(|m| m.depth == entry.meta.depth) {
                        style.cell = Some(entry.meta);
                    }
                    let end = base + (p.end - source.start);
                    if join
                        && p.start == source.start
                        && let Some(previous) = paragraphs.last_mut()
                    {
                        previous.end = end;
                    } else {
                        paragraphs.push(StyledParagraph {
                            start: base + (p.start - source.start),
                            end,
                            style,
                        });
                    }
                }
            }
            let end = builder.text.len();
            if entry.meta.covers(grid.target.0, grid.target.1) {
                selection = start..end;
            }
        }
        let inserted = replaced.start..builder.text.len();
        builder.append_through(self, replaced.end..self.text().len());
        let after = self
            .paragraphs()
            .partition_point(|p| p.end <= cells[cells.len() - 1].end);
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
        // A block immediately after the closing insertion point can
        // leave a second separator. Remove the empty carrier with the grid.
        if self.text()[range.end..].starts_with('\n')
            && self.paragraph_style_at(range.end) == ParagraphStyle::default()
        {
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
