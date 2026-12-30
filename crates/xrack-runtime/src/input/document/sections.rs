//! A section is one contiguous text editing surface or one non-text block.
//! No sentinel character is inserted into editable text or copied to the clipboard.
use super::*;

/// A view of a document in reading order. Adjacent paragraphs share one
/// LF-normalized surface, so ordinary text selection can span paragraphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentSection {
    Text {
        first: DocumentBlockId,
        content: StyledText,
    },
    Image {
        id: DocumentBlockId,
        source: ImageAsset,
        alt: String,
    },
}

impl RichDocument {
    /// Load validated blocks with fresh IDs and empty history. Even an
    /// image-only document needs a paragraph that can accept keyboard input.
    pub fn from_blocks(
        blocks: impl IntoIterator<Item = DocumentBlockKind>,
    ) -> Result<Self, DocumentError> {
        let mut next = 0;
        let mut loaded = Vec::new();
        let mut first = None;
        for kind in blocks {
            let id = take_id(&mut next)?;
            if let DocumentBlockKind::Paragraph(text) = &kind {
                if text.text().contains(['\r', '\n']) {
                    return Err(DocumentError::MultilineParagraph);
                }
                first.get_or_insert(id);
            }
            loaded.push(DocumentBlock { id, kind });
        }
        let block = if let Some(id) = first {
            id
        } else {
            let id = take_id(&mut next)?;
            loaded.push(DocumentBlock {
                id,
                kind: DocumentBlockKind::Paragraph(StyledText::default()),
            });
            id
        };
        tables::validate_blocks(&loaded)?;
        Ok(Self::untracked(
            loaded,
            DocumentSelection::caret(DocumentPosition { block, byte: 0 }),
            next,
        ))
    }

    fn untracked(blocks: Vec<DocumentBlock>, selection: DocumentSelection, next_id: u64) -> Self {
        Self {
            state: Revision { blocks, selection },
            changes: Default::default(),
            undo: VecDeque::new(),
            redo: Vec::new(),
            next_id,
        }
    }

    fn section_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let blocks = self.blocks();
        let mut at = 0;
        std::iter::from_fn(move || {
            let start = at;
            let first = blocks.get(at)?;
            at += 1;
            if matches!(first.kind, DocumentBlockKind::Paragraph(_)) {
                while blocks
                    .get(at)
                    .is_some_and(|b| matches!(b.kind, DocumentBlockKind::Paragraph(_)))
                {
                    at += 1;
                }
            }
            Some(start..at)
        })
    }

    fn text_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.section_ranges()
            .filter(|r| matches!(self.blocks()[r.start].kind, DocumentBlockKind::Paragraph(_)))
    }

    // A private view uses the original IDs and has no earlier undo entries.
    // Commit only the completed edit back to the owning document.
    fn part(&self, range: Range<usize>) -> Self {
        let blocks = self.blocks()[range].to_vec();
        let start = DocumentPosition {
            block: blocks[0].id,
            byte: 0,
        };
        Self::untracked(blocks, DocumentSelection::caret(start), self.next_id)
    }

    fn text_range(&self, id: DocumentBlockId) -> Result<Range<usize>, DocumentError> {
        let index = self.index(id)?;
        self.text_ranges()
            .find(|r| r.contains(&index))
            .ok_or(DocumentError::InvalidPosition)
    }

    /// Project all text and images. Cloning image assets shares their data.
    pub fn sections(&self) -> Result<Vec<DocumentSection>, DocumentError> {
        self.section_ranges()
            .map(|range| {
                let first = &self.blocks()[range.start];
                Ok(match &first.kind {
                    DocumentBlockKind::Image { source, alt } => DocumentSection::Image {
                        id: first.id,
                        source: source.clone(),
                        alt: alt.clone(),
                    },
                    DocumentBlockKind::Paragraph(_) => DocumentSection::Text {
                        first: first.id,
                        content: Self::styled_blocks(&self.blocks()[range])?,
                    },
                })
            })
            .collect()
    }

    /// Return the first paragraph ID and the original anchor and caret byte
    /// offsets within its section. A selection through an image has no such view.
    pub fn section_selection(&self) -> Result<(DocumentBlockId, usize, usize), DocumentError> {
        let range = self.text_range(self.selection().focus.block)?;
        let first = self.blocks()[range.start].id;
        Ok((
            first,
            self.offset_in(range.clone(), self.selection().anchor)?,
            self.offset_in(range, self.selection().focus)?,
        ))
    }

    /// Resolve two offsets within the section that starts at this exact ID.
    pub fn select_section(
        &mut self,
        first: DocumentBlockId,
        anchor: usize,
        focus: usize,
    ) -> Result<(), DocumentError> {
        let range = self.text_range(first)?;
        if self.blocks()[range.start].id != first {
            return Err(DocumentError::InvalidPosition);
        }
        let blocks = &self.blocks()[range];
        self.select(DocumentSelection {
            anchor: Self::position_in(blocks, anchor)?,
            focus: Self::position_in(blocks, focus)?,
        })
    }

    /// Apply a TextArea edit to the active section, leaving all other blocks
    /// intact. A stale section ID cannot redirect input to a different section.
    pub fn sync_section(
        &mut self,
        first: DocumentBlockId,
        draft: &str,
    ) -> Result<bool, DocumentError> {
        let range = self.text_range(self.selection().focus.block)?;
        if self.blocks()[range.start].id != first {
            return Err(DocumentError::InvalidPosition);
        }
        if range.len() == self.blocks().len() {
            return self.sync_text(draft);
        }
        let mut view = self.part(range.clone());
        view.select(self.selection())?;
        if !view.sync_text(draft)? {
            return Ok(false);
        }
        let mut blocks = self.blocks().to_vec();
        blocks.splice(range, view.state.blocks);
        self.next_id = view.next_id;
        self.commit(blocks, view.state.selection)?;
        Ok(true)
    }

    /// Accept the editor's committed rich value, including a paste that
    /// changes only marks. Unaffected blocks retain their IDs and storage.
    /// The entire change occupies a single document undo entry.
    pub fn sync_styled_section(
        &mut self,
        first: DocumentBlockId,
        draft: &StyledText,
    ) -> Result<bool, DocumentError> {
        let (active, anchor, focus) = self.section_selection()?;
        if first != active {
            return Err(DocumentError::InvalidPosition);
        }
        let range = self.text_range(first)?;
        let old = &self.blocks()[range.clone()];
        let draft = draft.normalized_lines()?;
        let plain = Self::plain_blocks(old)?;
        let (removed, inserted) = StyledText::draft_change(
            &plain,
            draft.text(),
            Some(anchor.min(focus)..anchor.max(focus)),
        );
        let same_text = plain == draft.text();
        let mut next = Self::from_styled_text(draft)?.state.blocks;
        if next.len() == old.len() && next.iter().zip(old).all(|(a, b)| a.kind == b.kind) {
            return Ok(false);
        }
        let mut id = self.next_id;
        let prefix = plain[..removed.start]
            .bytes()
            .filter(|b| *b == b'\n')
            .count()
            .min(old.len())
            .min(next.len());
        let mut suffix = 0;
        // Match from the tail only up to the changed paragraph. Repeated
        // identical paragraphs must retain the IDs selected before the edit.
        if !same_text {
            while suffix < old.len().min(next.len()) - prefix
                && old[old.len() - 1 - suffix].kind == next[next.len() - 1 - suffix].kind
            {
                suffix += 1;
            }
        }
        let count = next.len();
        for (i, block) in next.iter_mut().enumerate() {
            let source = if i >= count - suffix {
                Some(&old[old.len() - (count - i)])
            } else {
                old.get(i).filter(|_| i < old.len() - suffix)
            };
            if let Some(existing) = source {
                if block.kind == existing.kind {
                    *block = existing.clone();
                } else {
                    block.id = existing.id;
                }
            } else {
                block.id = take_id(&mut id)?;
            }
        }
        let selection = if same_text {
            self.selection()
        } else {
            DocumentSelection::caret(Self::position_in(&next, inserted.end)?)
        };
        let mut blocks = self.blocks().to_vec();
        blocks.splice(range, next);
        self.commit(blocks, selection)?;
        self.next_id = id;
        Ok(true)
    }

    /// Insert a picture at the selection as one undoable operation. Both
    /// sides have a valid paragraph and the caret follows the picture.
    pub fn insert_image_at_selection(
        &mut self,
        source: ImageAsset,
        alt: impl Into<String>,
    ) -> Result<DocumentBlockId, DocumentError> {
        let mut candidate = Self::untracked(self.blocks().to_vec(), self.selection(), self.next_id);
        candidate.replace_selection("\n")?;
        let at = candidate.index(candidate.selection().focus.block)?;
        let id = take_id(&mut candidate.next_id)?;
        candidate.state.blocks.insert(
            at,
            DocumentBlock {
                id,
                kind: DocumentBlockKind::Image {
                    source,
                    alt: alt.into(),
                },
            },
        );
        self.next_id = candidate.next_id;
        self.commit(candidate.state.blocks, candidate.state.selection)?;
        Ok(id)
    }

    /// Update an image description without changing the image or its identity.
    pub fn set_image_alt(
        &mut self,
        id: DocumentBlockId,
        alt: impl Into<String>,
    ) -> Result<bool, DocumentError> {
        let index = self.index(id)?;
        let mut blocks = self.blocks().to_vec();
        let DocumentBlockKind::Image { alt: old, .. } = &mut blocks[index].kind else {
            return Err(DocumentError::ExpectedImage);
        };
        let alt = alt.into();
        if *old == alt {
            return Ok(false);
        }
        *old = alt;
        self.commit(blocks, self.selection())?;
        Ok(true)
    }

    /// Search paragraphs in reading order. Images are boundaries and their
    /// descriptions are never treated as editable paragraph content.
    pub fn find_in_sections(&mut self, needle: &str, wrap: bool) -> Result<bool, DocumentError> {
        if needle.is_empty() {
            return Ok(false);
        }
        let ranges: Vec<_> = self.text_ranges().collect();
        let (_, (block, byte)) = self.ordered(self.selection())?;
        let current = ranges
            .iter()
            .position(|r| r.contains(&block))
            .ok_or(DocumentError::InvalidPosition)?;
        for (pass, index) in (current..ranges.len())
            .chain(0..if wrap { current + 1 } else { 0 })
            .enumerate()
        {
            let range = ranges[index].clone();
            let start = if pass == 0 {
                self.offset_in(
                    range.clone(),
                    DocumentPosition {
                        block: self.blocks()[block].id,
                        byte,
                    },
                )?
            } else {
                0
            };
            if let Some(found) = Self::find_in_blocks(&self.blocks()[range], start, needle, false)?
            {
                self.select(found)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Replace matches across text sections in one transaction. No match can
    /// consume an image, even when it spans paragraph separators.
    pub fn replace_all_in_sections(
        &mut self,
        needle: &str,
        replacement: &str,
    ) -> Result<usize, DocumentError> {
        if self
            .blocks()
            .iter()
            .all(|b| matches!(b.kind, DocumentBlockKind::Paragraph(_)))
        {
            return self.replace_all(needle, replacement);
        }
        let mut blocks = Vec::with_capacity(self.blocks().len());
        let mut next = self.next_id;
        let mut selection = self.selection();
        let mut total = 0;
        for range in self.section_ranges() {
            if matches!(
                self.blocks()[range.start].kind,
                DocumentBlockKind::Image { .. }
            ) {
                blocks.push(self.blocks()[range.start].clone());
                continue;
            }
            let mut view = self.part(range);
            view.next_id = next;
            let count = view.replace_all(needle, replacement)?;
            if count != 0 {
                total += count;
                next = view.next_id;
                selection = view.selection();
            }
            blocks.extend(view.state.blocks);
        }
        if total != 0 {
            self.next_id = next;
            self.commit(blocks, selection)?;
        }
        Ok(total)
    }
}
