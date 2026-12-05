use crate::{ImageAsset, StyledLink, StyledRun, StyledText, StyledTextError, TextStyle};
use std::{collections::VecDeque, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

const HISTORY_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentBlockId(u64);

#[derive(Clone, Debug)]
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
        );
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
        let ((first, start), (last, end)) = self.ordered(selection)?;
        if first == last && start == end && text.is_empty() {
            return self.select(selection);
        }
        let first_block = &self.blocks()[first];
        let first_text = paragraph(first_block)?;
        let last_text = paragraph(&self.blocks()[last])?;
        let style = first_text.runs().iter().find_map(|run| {
            (run.start < start && start <= run.end || start == 0 && run.start == 0)
                .then_some(run.style)
        });
        let link = first_text
            .links()
            .iter()
            .find(|link| link.start < start && start < link.end);
        let mut builder = ParagraphBuilder::default();
        builder.append(first_text, 0..start);
        let mut replacement = Vec::new();
        let mut next_id = self.next_id;
        let text = normalize_lines(text);
        let line_count = text.split('\n').count();
        let mut id = first_block.id;
        for (index, line) in text.split('\n').enumerate() {
            if index != 0 {
                replacement.push(builder.build_block(id)?);
                builder = ParagraphBuilder::default();
                id = if index + 1 == line_count && first != last {
                    self.blocks()[last].id
                } else {
                    take_id(&mut next_id)?
                };
            }
            builder.insert(line, style, link);
        }
        let inserted_end = builder.text.len();
        builder.append(last_text, end..last_text.text().len());
        let caret = DocumentPosition {
            block: id,
            byte: grapheme_ceiling(&builder.text, inserted_end),
        };
        replacement.push(builder.build_block(id)?);
        let mut blocks = self.blocks().to_vec();
        blocks.splice(first..=last, replacement);
        self.next_id = next_id;
        self.commit(blocks, DocumentSelection::caret(caret));
        Ok(())
    }

    /// Apply a style to the ordered text selection, leaving images and links intact.
    pub fn apply_style(&mut self, style: TextStyle) -> Result<(), DocumentError> {
        let selection = self.selection();
        let ((first, start), (last, end)) = self.ordered(selection)?;
        let mut blocks = self.blocks().to_vec();
        let mut changed = false;
        for (index, block) in blocks.iter_mut().enumerate().take(last + 1).skip(first) {
            let DocumentBlockKind::Paragraph(text) = &block.kind else {
                continue;
            };
            let start = if index == first { start } else { 0 };
            let end = if index == last {
                end
            } else {
                text.text().len()
            };
            if start == end {
                continue;
            }
            let mut runs: Vec<_> = text
                .runs()
                .iter()
                .filter_map(|run| {
                    (run.start < start).then_some(StyledRun {
                        end: run.end.min(start),
                        ..*run
                    })
                })
                .collect();
            if style != TextStyle::default() {
                runs.push(StyledRun { start, end, style });
            }
            runs.extend(text.runs().iter().filter_map(|run| {
                (run.end > end).then_some(StyledRun {
                    start: run.start.max(end),
                    ..*run
                })
            }));
            if runs != text.runs() {
                block.kind = DocumentBlockKind::Paragraph(StyledText::from_parts(
                    text.text(),
                    runs,
                    text.links().to_vec(),
                )?);
                changed = true;
            }
        }
        if changed {
            self.commit(blocks, selection);
        }
        Ok(())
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
        self.commit(blocks, self.selection());
        Ok(id)
    }

    pub fn remove_image(&mut self, id: DocumentBlockId) -> Result<(), DocumentError> {
        let index = self.index(id)?;
        if !matches!(self.blocks()[index].kind, DocumentBlockKind::Image { .. }) {
            return Err(DocumentError::ExpectedImage);
        }
        let mut blocks = self.blocks().to_vec();
        blocks.remove(index);
        self.commit(blocks, self.selection());
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(revision) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.state, revision));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(revision) = self.redo.pop() else {
            return false;
        };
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

    fn commit(&mut self, blocks: Vec<DocumentBlock>, selection: DocumentSelection) {
        let old = std::mem::replace(&mut self.state, Revision { blocks, selection });
        self.undo.push_back(old);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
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
    if byte == 0 || byte == text.len() {
        return byte;
    }
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .find(|start| *start >= byte)
        .unwrap_or(text.len())
}

#[derive(Default)]
struct ParagraphBuilder {
    text: String,
    runs: Vec<StyledRun>,
    links: Vec<StyledLink>,
}

impl ParagraphBuilder {
    fn append(&mut self, source: &StyledText, range: Range<usize>) {
        let base = self.text.len();
        self.text.push_str(&source.text()[range.clone()]);
        let map_range = |start: usize, end: usize| {
            let start = start.max(range.start);
            let end = end.min(range.end);
            (start < end).then(|| (base + start - range.start, base + end - range.start))
        };
        self.runs.extend(source.runs().iter().filter_map(|run| {
            let (start, end) = map_range(run.start, run.end)?;
            Some(StyledRun {
                start,
                end,
                style: run.style,
            })
        }));
        self.links.extend(source.links().iter().filter_map(|link| {
            let (start, end) = map_range(link.start, link.end)?;
            Some(StyledLink {
                start,
                end,
                href: link.href.clone(),
            })
        }));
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
        // An inserted combining mark can join the grapheme on either side.
        // The merged grapheme retains the formatting of its first character.
        let mut runs: Vec<StyledRun> = Vec::new();
        let mut links: Vec<StyledLink> = Vec::new();
        if !self.runs.is_empty() || !self.links.is_empty() {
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
            for mut run in self.runs.drain(..) {
                run.start = ceiling(run.start);
                run.end = ceiling(run.end);
                if run.start == run.end {
                    continue;
                }
                if let Some(previous) = runs
                    .last_mut()
                    .filter(|previous| previous.end == run.start && previous.style == run.style)
                {
                    previous.end = run.end;
                } else {
                    runs.push(run);
                }
            }
            for mut link in self.links.drain(..) {
                link.start = ceiling(link.start);
                link.end = ceiling(link.end);
                if link.start == link.end {
                    continue;
                }
                if let Some(previous) = links
                    .last_mut()
                    .filter(|previous| previous.end == link.start && previous.href == link.href)
                {
                    previous.end = link.end;
                } else {
                    links.push(link);
                }
            }
        }
        Ok(DocumentBlock {
            id,
            kind: DocumentBlockKind::Paragraph(StyledText::from_parts(self.text, runs, links)?),
        })
    }
}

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
