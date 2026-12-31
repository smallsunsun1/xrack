use crate::{ImageAsset, StyledLink, StyledRun, StyledText, StyledTextError, TextStyle};
use std::{collections::VecDeque, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

mod css;
mod editor;
mod export;
mod font_css;
mod font_options;
mod images;
pub use font_options::{FontVariations, InlineFontWeight, OpenTypeFeatures};
#[cfg(test)]
mod import_tests;
pub use images::{INLINE_OBJECT, InlineImage, StyledImage};
mod inline;
mod links;
mod lists;
pub(super) use lists::list_numbers;
pub use lists::{ListItem, ListKind, ListMarker, ListStyle};
mod markdown_export;
mod markup;
pub use markup::{
    DocumentImageRequest, DocumentImages, DocumentImport, DocumentMarkup, DocumentResources,
};
mod model;
mod paragraphs;
mod preview_blocks;
pub(super) use paragraphs::paragraph_ranges;
mod sections;
mod selectors;
mod table_edit;
pub use table_edit::{TableOperation, TableUpdate};
mod tables;
pub use tables::{
    TableBorder, TableBorderStyle, TableCell, TableCellFormat, TableFormat, TableWidth,
};
pub(super) use tables::{TableBuilder, TableIndex};
mod typography;
pub use editor::{DocumentMark, SelectionAttribute};
pub use inline::RichTextFormat;
pub use model::{DocumentChange, DocumentModel, TextDocument};
pub use paragraphs::{
    FloatSide, HeadingLevel, LineScale, PageBreaks, ParagraphFormat, ParagraphLineHeight,
    ParagraphSpace, ParagraphStyle, StyledParagraph, TextDistance,
};
pub use sections::DocumentSection;
pub use typography::{FontFamilyName, InlineFontSize, TextBaseline, TextTransform};

const HISTORY_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentBlockId(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentBlockKind {
    Paragraph(StyledText),
    Image { source: ImageAsset, alt: String },
}

#[derive(Clone, Debug)]
pub struct DocumentBlock {
    pub id: DocumentBlockId,
    pub kind: DocumentBlockKind,
}

/// A caret in a paragraph. The byte offset must be on a grapheme boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentPosition {
    pub block: DocumentBlockId,
    pub byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentSelection {
    pub anchor: DocumentPosition,
    pub focus: DocumentPosition,
}

impl DocumentSelection {
    pub fn caret(position: DocumentPosition) -> Self {
        Self {
            anchor: position,
            focus: position,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("unknown document block")]
    UnknownBlock,
    #[error("position must refer to a grapheme boundary in a paragraph")]
    InvalidPosition,
    #[error("expected an image block")]
    ExpectedImage,
    #[error("a document paragraph cannot contain line breaks")]
    MultilineParagraph,
    #[error("document block IDs exhausted")]
    IdOverflow,
    #[error("unsupported or invalid document markup: {0}")]
    Markup(&'static str),
    #[error("could not load document image: {0}")]
    Image(String),
    #[error(transparent)]
    StyledText(#[from] StyledTextError),
}

#[derive(Clone)]
struct Revision {
    blocks: Vec<DocumentBlock>,
    selection: DocumentSelection,
}

/// Editable paragraphs and images, with stable block IDs and bounded undo history.
/// The host chooses how to present blocks and deliver editing commands.
pub struct RichDocument {
    changes: model::Changes,
    state: Revision,
    undo: VecDeque<Revision>,
    redo: Vec<Revision>,
    next_id: u64,
}

impl Default for RichDocument {
    fn default() -> Self {
        Self::from_text("")
    }
}

impl RichDocument {
    pub fn from_text(text: &str) -> Self {
        let blocks: Vec<_> = normalize_lines(text)
            .split('\n')
            .enumerate()
            .map(|(index, text)| DocumentBlock {
                id: DocumentBlockId(index as u64),
                kind: DocumentBlockKind::Paragraph(StyledText::from_plain_text(text)),
            })
            .collect();
        let next_id = blocks.len() as u64;
        Self {
            changes: Default::default(),
            state: Revision {
                blocks,
                selection: DocumentSelection::caret(DocumentPosition {
                    block: DocumentBlockId(0),
                    byte: 0,
                }),
            },
            undo: VecDeque::new(),
            redo: Vec::new(),
            next_id,
        }
    }

    pub fn blocks(&self) -> &[DocumentBlock] {
        &self.state.blocks
    }

    pub fn selection(&self) -> DocumentSelection {
        self.state.selection
    }

    pub fn select(&mut self, selection: DocumentSelection) -> Result<(), DocumentError> {
        self.locate(selection.anchor)?;
        self.locate(selection.focus)?;
        self.state.selection = selection;
        Ok(())
    }

    /// Set one paragraph from existing styles and links.
    pub fn set_paragraph(
        &mut self,
        id: DocumentBlockId,
        text: StyledText,
    ) -> Result<(), DocumentError> {
        if text.text().contains(['\r', '\n']) {
            return Err(DocumentError::MultilineParagraph);
        }
        let index = self.index(id)?;
        paragraph(&self.blocks()[index])?;
        let mut blocks = self.blocks().to_vec();
        blocks[index].kind = DocumentBlockKind::Paragraph(text);
        self.commit(
            blocks,
            DocumentSelection::caret(DocumentPosition { block: id, byte: 0 }),
        )?;
        Ok(())
    }

    /// Replace the selected text and any intervening blocks, then collapse the selection.
    /// Newlines create paragraphs. Surviving text retains its style and link ranges.
    pub fn replace_selection(&mut self, text: &str) -> Result<(), DocumentError> {
        self.replace(self.selection(), text)
    }

    pub fn replace(
        &mut self,
        selection: DocumentSelection,
        text: &str,
    ) -> Result<(), DocumentError> {
        self.replace_content(selection, &normalize_lines(text), None)
    }

    /// Replace a selection, preserving the supplied marks and links. A
    /// single undo restores the previous blocks and directed selection.
    pub fn replace_selection_with_styled_text(
        &mut self,
        fragment: &StyledText,
    ) -> Result<(), DocumentError> {
        let fragment = fragment.normalized_lines()?;
        self.replace_content(self.selection(), fragment.text(), Some(&fragment))
    }

    fn replace_content(
        &mut self,
        selection: DocumentSelection,
        text: &str,
        fragment: Option<&StyledText>,
    ) -> Result<(), DocumentError> {
        let ((first, start), (last, end)) = self.ordered(selection)?;
        if first == last && start == end && text.is_empty() {
            return self.select(selection);
        }
        let first_block = &self.blocks()[first];
        let first_text = paragraph(first_block)?;
        let last_text = paragraph(&self.blocks()[last])?;
        // Replacing a selection with its exact plain string must not turn
        // differently styled content into one run or renumber a list. A
        // formatted fragment with the same bytes can still change metadata.
        if fragment.is_none()
            && !text.is_empty()
            && (first != last || start != end)
            && text.split('\n').map(Some).eq((first..=last).map(|i| {
                let value = paragraph(&self.blocks()[i]).ok()?.text();
                let left = if i == first { start } else { 0 };
                let right = if i == last { end } else { value.len() };
                value.get(left..right)
            }))
        {
            return self.select(DocumentSelection::caret(DocumentPosition {
                block: self.blocks()[last].id,
                byte: end,
            }));
        }
        if first == last
            && first_text.table_cell_at(start).is_some()
            && let Some(fragment) = fragment
        {
            let update = first_text.insert_cell_fragment(start..end, fragment)?;
            let caret = DocumentPosition {
                block: first_block.id,
                byte: update.selection.end,
            };
            let mut blocks = self.blocks().to_vec();
            blocks[first].kind = DocumentBlockKind::Paragraph(update.document);
            return self.commit(blocks, DocumentSelection::caret(caret));
        }
        if (first_text.paragraph_style_at(0).cell.is_some()
            || last_text.paragraph_style_at(0).cell.is_some())
            && (first != last || text.contains('\n'))
        {
            return Err(StyledTextError::InvalidTable.into());
        }
        if first == last && first_text.paragraph_style_at(0).cell.is_some() {
            first_text.check_table_edit(start..end)?;
        }
        let (style, link) = typing_attributes(first_text, start, (first == last).then_some(end));
        let mut builder = ParagraphBuilder::default();
        builder.append(first_text, 0..start);
        let mut replacement = Vec::new();
        let mut next_id = self.next_id;
        let line_count = text.split('\n').count();
        // Inserting complete paragraphs before an untouched block must not
        // transfer its identity (or its cached geometry) to the new first line.
        let prepend = first == last && start == 0 && end == 0 && text.ends_with('\n');
        let mut id = if prepend {
            take_id(&mut next_id)?
        } else if first != last && start == 0 && end == 0 && text.is_empty() {
            self.blocks()[last].id
        } else {
            first_block.id
        };
        let mut offset = 0;
        let before = first_text.paragraph_style_at(0);
        let formatted = fragment.filter(|value| !value.paragraphs().is_empty());
        for (index, line) in text.split('\n').enumerate() {
            if index != 0 {
                replacement.push(builder.build_block(id)?);
                builder = ParagraphBuilder::default();
                id = if index + 1 == line_count && (first != last || prepend) {
                    self.blocks()[last].id
                } else {
                    take_id(&mut next_id)?
                };
            }
            builder.paragraph = Some(if index == 0 && start != 0 {
                before
            } else if end == 0 && index + 1 == line_count && line.is_empty() {
                let after = last_text.paragraph_style_at(0);
                if prepend && formatted.is_none() {
                    after.after_prepend()
                } else if first < last && text.is_empty() {
                    let middle = self.blocks()[first + 1..last].iter().map(|block| {
                        paragraph(block)
                            .map(|text| text.paragraph_style_at(0))
                            .unwrap_or_default()
                    });
                    after.after_deleting_items(before, middle)
                } else {
                    after
                }
            } else if before.cell.is_some() && index == 0 && line_count == 1 {
                before
            } else if let Some(fragment) = formatted {
                fragment.paragraph_style_at(offset)
            } else if index == 0 && prepend {
                before.prepended()
            } else if index == 0 {
                before
            } else {
                before.continuation()
            });
            if let Some(fragment) = fragment {
                builder.append_through(fragment, offset..offset + line.len());
                offset += line.len() + 1;
            } else {
                builder.insert(line, style.clone(), link);
            }
        }
        let inserted_end = builder.text.len();
        builder.append_through(last_text, end..last_text.text().len());
        let caret = DocumentPosition {
            block: id,
            byte: grapheme_ceiling(&builder.text, inserted_end),
        };
        replacement.push(builder.build_block(id)?);
        let mut blocks = self.blocks().to_vec();
        blocks.splice(first..=last, replacement);
        self.next_id = next_id;
        self.commit(blocks, DocumentSelection::caret(caret))?;
        Ok(())
    }

    /// Apply a style to the ordered text selection, leaving images and links intact.
    pub fn apply_style(&mut self, style: TextStyle) -> Result<(), DocumentError> {
        self.format_selection(|_| style.clone())
    }

    pub fn insert_image_after(
        &mut self,
        after: DocumentBlockId,
        source: ImageAsset,
        alt: impl Into<String>,
    ) -> Result<DocumentBlockId, DocumentError> {
        let index = self.index(after)?;
        let id = take_id(&mut self.next_id)?;
        let mut blocks = self.blocks().to_vec();
        blocks.insert(
            index + 1,
            DocumentBlock {
                id,
                kind: DocumentBlockKind::Image {
                    source,
                    alt: alt.into(),
                },
            },
        );
        self.commit(blocks, self.selection())?;
        Ok(id)
    }

    pub fn remove_image(&mut self, id: DocumentBlockId) -> Result<(), DocumentError> {
        let index = self.index(id)?;
        if !matches!(self.blocks()[index].kind, DocumentBlockKind::Image { .. }) {
            return Err(DocumentError::ExpectedImage);
        }
        let mut blocks = self.blocks().to_vec();
        blocks.remove(index);
        self.commit(blocks, self.selection())?;
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(revision) = self.undo.pop_back() else {
            return false;
        };
        self.changes.blocks(&self.state.blocks, &revision.blocks);
        self.redo.push(std::mem::replace(&mut self.state, revision));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(revision) = self.redo.pop() else {
            return false;
        };
        self.changes.blocks(&self.state.blocks, &revision.blocks);
        self.undo
            .push_back(std::mem::replace(&mut self.state, revision));
        true
    }

    fn index(&self, id: DocumentBlockId) -> Result<usize, DocumentError> {
        self.blocks()
            .iter()
            .position(|block| block.id == id)
            .ok_or(DocumentError::UnknownBlock)
    }

    fn locate(&self, position: DocumentPosition) -> Result<(usize, usize), DocumentError> {
        let index = self.index(position.block)?;
        let text = paragraph(&self.blocks()[index])?.text();
        if position.byte > text.len() || grapheme_ceiling(text, position.byte) != position.byte {
            return Err(DocumentError::InvalidPosition);
        }
        Ok((index, position.byte))
    }

    fn ordered(
        &self,
        selection: DocumentSelection,
    ) -> Result<((usize, usize), (usize, usize)), DocumentError> {
        let anchor = self.locate(selection.anchor)?;
        let focus = self.locate(selection.focus)?;
        Ok((anchor.min(focus), anchor.max(focus)))
    }

    fn commit(
        &mut self,
        blocks: Vec<DocumentBlock>,
        selection: DocumentSelection,
    ) -> Result<(), DocumentError> {
        tables::validate_blocks(&blocks)?;
        self.changes.blocks(&self.state.blocks, &blocks);
        let old = std::mem::replace(&mut self.state, Revision { blocks, selection });
        self.undo.push_back(old);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
        Ok(())
    }
}

fn normalize_lines(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

fn take_id(next: &mut u64) -> Result<DocumentBlockId, DocumentError> {
    let id = DocumentBlockId(*next);
    *next = next.checked_add(1).ok_or(DocumentError::IdOverflow)?;
    Ok(id)
}

fn paragraph(block: &DocumentBlock) -> Result<&StyledText, DocumentError> {
    match &block.kind {
        DocumentBlockKind::Paragraph(text) => Ok(text),
        DocumentBlockKind::Image { .. } => Err(DocumentError::InvalidPosition),
    }
}

fn grapheme_ceiling(text: &str, byte: usize) -> usize {
    if super::styled_text::local_boundary(text, byte) {
        return byte;
    }
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .find(|start| *start >= byte)
        .unwrap_or(text.len())
}

// Use the same insertion affinity for the transient IME view and the final
// document edit. At a paragraph start or for a replacement take the style
// of the first affected grapheme. A caret within a line prefers the left.
// An insertion on a link's boundary must not silently extend the link.
fn typing_attributes(
    text: &StyledText,
    at: usize,
    end: Option<usize>,
) -> (Option<TextStyle>, Option<&StyledLink>) {
    let replaced = end.filter(|end| *end > at);
    let paragraph_start = at == 0 || text.text()[..at].ends_with(['\r', '\n', '\u{2029}']);
    let right = paragraph_start || replaced.is_some();
    let runs = text.runs();
    let index = runs.partition_point(|run| if right { run.end <= at } else { run.end < at });
    let style = runs
        .get(index)
        .filter(|run| {
            if right {
                run.start <= at
            } else {
                run.start < at
            }
        })
        .map(|run| run.style.clone());
    let links = text.links();
    let link = links
        .get(links.partition_point(|link| link.end <= at))
        .filter(|link| match replaced {
            Some(end) => link.start <= at && end <= link.end,
            None => link.start < at && at < link.end,
        });
    (style, link)
}

impl StyledText {
    /// Visit only committed characters. Paragraph separators by themselves
    /// have no marks. A caret inherits the same formatting as IME insertion.
    pub(crate) fn visit_selected_styles(
        &self,
        range: Range<usize>,
        mut visit: impl FnMut(TextStyle),
    ) {
        if self.text().get(range.clone()).is_none() {
            return;
        }
        if range.is_empty() {
            visit(
                typing_attributes(self, range.start, None)
                    .0
                    .unwrap_or_default(),
            );
            return;
        }
        for (span, style, _) in self.spans(range) {
            if self.text()[span].contains(|c| !matches!(c, '\r' | '\n')) {
                visit(style);
            }
        }
    }

    /// Extract a committed range without merging adjacent, distinct links.
    /// The caller has clamped both offsets to grapheme boundaries.
    pub(crate) fn clipped(&self, range: Range<usize>) -> Self {
        if range == (0..self.text().len()) {
            return self.clone();
        }
        if self.text().get(range.clone()).is_none() {
            return Self::default();
        }
        let mut part = ParagraphBuilder::default();
        if range.end == self.text().len()
            || self.text()[range.end..].starts_with(['\r', '\n', '\u{2029}'])
        {
            part.append_through(self, range.clone());
        } else {
            part.append(self, range.clone());
        }
        let clipped = Self::from_parts(part.text, part.runs, part.links)
            .and_then(|doc| doc.with_inline_images(part.images))
            .and_then(|doc| doc.with_anchors(part.anchors))
            .unwrap_or_default();
        self.slice_paragraphs(range, clipped)
    }

    /// Display a transient IME replacement without writing to the document.
    /// Both endpoints are UTF-8 byte offsets at extended grapheme boundaries.
    /// Surviving ranges are rebased, including links and combining sequences.
    pub fn with_preedit(
        &self,
        replaced: Range<usize>,
        marked: &str,
    ) -> Result<Self, DocumentError> {
        self.with_typed_text(replaced, marked, None)
    }

    #[doc(hidden)]
    pub fn with_typed_text(
        &self,
        replaced: Range<usize>,
        marked: &str,
        typing_style: Option<TextStyle>,
    ) -> Result<Self, DocumentError> {
        let text = self.text();
        if replaced.start > replaced.end
            || replaced.end > text.len()
            || grapheme_ceiling(text, replaced.start) != replaced.start
            || grapheme_ceiling(text, replaced.end) != replaced.end
        {
            return Err(DocumentError::InvalidPosition);
        }
        if typing_style.is_none() && text[replaced.clone()] == *marked {
            return Ok(self.clone());
        }
        let same_paragraph = !text[replaced.clone()].contains(['\r', '\n']);
        let (style, link) =
            typing_attributes(self, replaced.start, same_paragraph.then_some(replaced.end));
        let style = typing_style
            .or(style)
            .filter(|s| *s != TextStyle::default());
        if style.is_none()
            && link.is_none()
            && let Some(next) = self.splice_plain_gap(&replaced, marked)
        {
            return Ok(next);
        }
        let mut builder = ParagraphBuilder {
            text: String::with_capacity(text.len() - replaced.len() + marked.len()),
            runs: Vec::with_capacity(self.runs().len() + 2),
            links: Vec::with_capacity(self.links().len() + 2),
            ..Default::default()
        };
        builder.append(self, 0..replaced.start);
        builder.insert(marked, style, link);
        builder.append_through(self, replaced.end..text.len());
        builder.finish_typing(self, replaced, marked)
    }
}

#[derive(Default)]
struct ParagraphBuilder {
    text: String,
    images: Vec<StyledImage>,
    anchors: Vec<crate::StyledAnchor>,
    runs: Vec<StyledRun>,
    links: Vec<StyledLink>,
    paragraph: Option<ParagraphStyle>,
    subparagraphs: Vec<(usize, ParagraphStyle)>,
}

impl ParagraphBuilder {
    /// Use for complete fragments and the surviving suffix of a splice.
    /// A target at the insertion point follows its original text, including
    /// the zero-width target at the end of an empty paragraph.
    fn append_through(&mut self, source: &StyledText, range: Range<usize>) {
        let end = range.end;
        self.append(source, range);
        let anchors = source.anchors();
        if !anchors.is_empty() {
            let at = anchors.partition_point(|a| a.start < end);
            let start = self.text.len();
            self.anchors.extend(
                anchors[at..]
                    .iter()
                    .take_while(|a| a.start == end)
                    .map(|a| crate::StyledAnchor {
                        start,
                        name: a.name.clone(),
                    }),
            );
        }
    }

    fn append(&mut self, source: &StyledText, range: Range<usize>) {
        let base = self.text.len();
        if base == 0 && self.paragraph.is_none() {
            self.paragraph = Some(source.paragraph_style_at(range.start));
        }
        let content = &source.text()[range.clone()];
        if !source.paragraphs().is_empty() {
            self.subparagraphs
                .extend(content.match_indices('\u{2029}').map(|(at, sep)| {
                    let start = at + sep.len();
                    (base + start, source.paragraph_style_at(range.start + start))
                }));
        }
        self.text.push_str(content);
        if !source.anchors().is_empty() && !range.is_empty() {
            let first = source.anchors().partition_point(|a| a.start < range.start);
            self.anchors.extend(
                source.anchors()[first..]
                    .iter()
                    .take_while(|a| a.start < range.end)
                    .map(|a| crate::StyledAnchor {
                        start: base + (a.start - range.start),
                        name: a.name.clone(),
                    }),
            );
        }
        self.images.extend(
            source
                .images_in(range.clone())
                .iter()
                .map(|entry| StyledImage {
                    start: base + (entry.start - range.start),
                    image: entry.image.clone(),
                }),
        );
        let map_range = |start: usize, end: usize| {
            let start = start.max(range.start);
            let end = end.min(range.end);
            (start < end).then(|| (base + start - range.start, base + end - range.start))
        };
        let runs = source.runs();
        let first = runs.partition_point(|entry| entry.end <= range.start);
        self.runs.extend(
            runs[first..]
                .iter()
                .take_while(|entry| entry.start < range.end)
                .filter_map(|run| {
                    let (start, end) = map_range(run.start, run.end)?;
                    Some(StyledRun {
                        start,
                        end,
                        style: run.style.clone(),
                    })
                }),
        );
        let links = source.links();
        let first = links.partition_point(|entry| entry.end <= range.start);
        self.links.extend(
            links[first..]
                .iter()
                .take_while(|entry| entry.start < range.end)
                .filter_map(|link| {
                    let (start, end) = map_range(link.start, link.end)?;
                    Some(StyledLink {
                        start,
                        end,
                        href: link.href.clone(),
                    })
                }),
        );
    }

    fn insert(&mut self, text: &str, style: Option<TextStyle>, link: Option<&StyledLink>) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        if let Some(style) = style {
            self.runs.push(StyledRun { start, end, style });
        }
        if let Some(link) = link {
            self.links.push(StyledLink {
                start,
                end,
                href: link.href.clone(),
            });
        }
    }

    fn build_block(mut self, id: DocumentBlockId) -> Result<DocumentBlock, DocumentError> {
        let mut style = self.paragraph.unwrap_or_default();
        let parts = std::mem::take(&mut self.subparagraphs);
        let mut parts = parts.into_iter().peekable();
        let metadata = paragraph_ranges(&self.text)
            .map(|range| {
                if range.start != 0 {
                    style = parts
                        .next_if(|(start, _)| *start == range.start)
                        .map_or_else(|| style.continuation(), |(_, style)| style);
                }
                style.rule &= range.is_empty();
                if !style.rule {
                    style.rule_width = Default::default();
                }
                StyledParagraph {
                    start: range.start,
                    end: range.end,
                    style,
                }
            })
            .filter(|p| p.style != ParagraphStyle::default())
            .collect();
        Ok(DocumentBlock {
            id,
            kind: DocumentBlockKind::Paragraph(self.finish()?.with_block_paragraphs(metadata)?),
        })
    }

    fn finish_typing(
        self,
        source: &StyledText,
        range: Range<usize>,
        inserted: &str,
    ) -> Result<StyledText, DocumentError> {
        let new_end = range.start + inserted.len();
        let mut local = true;
        let mut next = self.finish_observing(|byte| {
            local &= byte.is_some_and(|n| (range.start..=new_end).contains(&n));
        })?;
        if next.rebase_inline_metadata(source, &range, inserted, local) {
            return Ok(next);
        }
        source.preserve_paragraphs(range, inserted, None, next)
    }

    fn finish(self) -> Result<StyledText, DocumentError> {
        self.finish_observing(|_| {})
    }

    fn finish_observing(
        mut self,
        mut changed: impl FnMut(Option<usize>),
    ) -> Result<StyledText, DocumentError> {
        // An inserted combining mark can join the grapheme on either side.
        // The merged grapheme retains the formatting of its first character.
        // Segment once only when a splice formed a cluster across a style
        // boundary, or when an endpoint needs nonlocal context.
        let boundary = |byte| super::styled_text::local_boundary(&self.text, byte);
        if !self
            .runs
            .iter()
            .all(|r| boundary(r.start) && boundary(r.end))
            || !self.anchors.iter().all(|a| boundary(a.start))
            || !self
                .links
                .iter()
                .all(|l| boundary(l.start) && boundary(l.end))
        {
            changed(None);
            let boundaries: Vec<_> = self
                .text
                .grapheme_indices(true)
                .map(|(index, _)| index)
                .collect();
            let ceiling = |offset| {
                boundaries
                    .get(boundaries.partition_point(|index| *index < offset))
                    .copied()
                    .unwrap_or(self.text.len())
            };
            self.runs.retain_mut(|run| {
                run.start = ceiling(run.start);
                run.end = ceiling(run.end);
                run.start < run.end
            });
            for anchor in &mut self.anchors {
                anchor.start = ceiling(anchor.start);
            }
            self.links.retain_mut(|link| {
                link.start = ceiling(link.start);
                link.end = ceiling(link.end);
                link.start < link.end
            });
        }
        self.runs.dedup_by(|next, previous| {
            if next.start != previous.end || next.style != previous.style {
                return false;
            }
            changed(Some(next.start));
            previous.end = next.end;
            true
        });
        self.links.dedup_by(|next, previous| {
            if next.start != previous.end || next.href != previous.href {
                return false;
            }
            changed(Some(next.start));
            previous.end = next.end;
            true
        });
        Ok(StyledText::from_parts(self.text, self.runs, self.links)?
            .with_inline_images(self.images)?
            .with_anchors(self.anchors)?)
    }
}

#[cfg(test)]
mod editor_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn position(block: DocumentBlockId, byte: usize) -> DocumentPosition {
        DocumentPosition { block, byte }
    }

    #[test]
    fn replacement_preserves_surviving_links_styles_and_block_ids() {
        let mut doc = RichDocument::from_text("first\nlast");
        let first = doc.blocks()[0].id;
        let last = doc.blocks()[1].id;
        doc.set_paragraph(
            first,
            StyledText::from_markdown("[**first**](#link)").unwrap(),
        )
        .unwrap();
        doc.set_paragraph(last, StyledText::from_markdown("*last*").unwrap())
            .unwrap();
        let reverse = DocumentSelection {
            anchor: position(last, 1),
            focus: position(first, 2),
        };
        doc.select(reverse).unwrap();
        doc.replace_selection("X\r\nY").unwrap();
        assert_eq!(doc.blocks()[0].id, first);
        assert_eq!(doc.blocks()[1].id, last);
        let a = paragraph(&doc.blocks()[0]).unwrap();
        let b = paragraph(&doc.blocks()[1]).unwrap();
        assert_eq!(a.text(), "fiX");
        assert_eq!(a.links()[0].href, "#link");
        assert_eq!((a.links()[0].start, a.links()[0].end), (0, 3));
        assert!(a.runs()[0].style.bold);
        assert_eq!(b.text(), "Yast");
        assert!(b.runs().last().unwrap().style.italic);
        assert_eq!(doc.selection(), DocumentSelection::caret(position(last, 1)));
        assert!(doc.undo());
        assert_eq!(doc.selection(), reverse);
        assert_eq!(paragraph(&doc.blocks()[1]).unwrap().text(), "last");
        assert!(doc.redo());
        assert_eq!(paragraph(&doc.blocks()[1]).unwrap().text(), "Yast");
        assert!(doc.undo());
        doc.replace_selection("").unwrap();
        assert!(!doc.redo());
        assert_eq!(paragraph(&doc.blocks()[0]).unwrap().text(), "fiast");
    }

    #[test]
    fn editing_and_formatting_respect_graphemes() {
        let mut doc = RichDocument::from_text("e👩‍💻");
        let id = doc.blocks()[0].id;
        doc.select(DocumentSelection {
            anchor: position(id, 0),
            focus: position(id, 1),
        })
        .unwrap();
        doc.apply_style(TextStyle {
            bold: true,
            ..TextStyle::default()
        })
        .unwrap();
        let before_emoji = DocumentSelection::caret(position(id, 1));
        doc.replace(before_emoji, "\u{301}").unwrap();
        let text = paragraph(&doc.blocks()[0]).unwrap();
        assert_eq!(text.text(), "e\u{301}👩‍💻");
        assert_eq!(text.runs()[0].end, 3);
        assert_eq!(doc.selection().focus, position(id, 3));
        for offset in [1, 2, 4, 7] {
            assert!(matches!(
                doc.replace(DocumentSelection::caret(position(id, offset)), "x"),
                Err(DocumentError::InvalidPosition)
            ));
        }
        assert_eq!(paragraph(&doc.blocks()[0]).unwrap().text(), "e\u{301}👩‍💻");
    }

    #[test]
    fn image_blocks_participate_in_edits_and_history() {
        let mut doc = RichDocument::from_text("one\ntwo");
        let first = doc.blocks()[0].id;
        let last = doc.blocks()[1].id;
        let pixel = ImageAsset::Loaded(
            crate::LoadedImage::from_rgba8([1, 1], vec![255, 0, 0, 255]).unwrap(),
        );
        let image = doc.insert_image_after(first, pixel, "red pixel").unwrap();
        assert_eq!(doc.blocks()[1].id, image);
        assert!(
            matches!(&doc.blocks()[1].kind, DocumentBlockKind::Image { alt, .. } if alt == "red pixel")
        );
        assert!(doc.sync_text("one\ntwo").is_err());
        assert!(doc.replace_all("one", "two").is_err());
        assert_eq!(doc.blocks()[1].id, image);
        let selection = DocumentSelection {
            anchor: position(first, 3),
            focus: position(last, 0),
        };
        doc.replace(selection, " ").unwrap();
        assert_eq!(doc.blocks().len(), 1);
        assert_eq!(paragraph(&doc.blocks()[0]).unwrap().text(), "one two");
        assert!(doc.undo());
        assert_eq!(doc.blocks()[1].id, image);
        doc.remove_image(image).unwrap();
        assert_eq!(doc.blocks()[1].id, last);
        assert!(doc.undo());
        assert_eq!(doc.blocks()[1].id, image);
    }
}
