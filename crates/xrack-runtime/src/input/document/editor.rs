//! TextArea offsets are UTF-8 bytes with a single LF between paragraphs.
//! Block edits use stable block IDs. Never serialize an image as editable text.
use super::*;

/// One formatting attribute. Toggling a mark preserves other marks and links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentMark {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Overline,
    Monospace,
}

/// A selection can cover plain text, formatted runs and multiple paragraphs.
/// Empty ranges and paragraph separators alone have no formatting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionAttribute<T> {
    #[default]
    Empty,
    Uniform(T),
    Mixed,
}

impl<T: PartialEq> SelectionAttribute<T> {
    pub(crate) fn include(&mut self, value: T) {
        match self {
            Self::Empty => *self = Self::Uniform(value),
            Self::Uniform(previous) if *previous == value => {}
            _ => *self = Self::Mixed,
        };
    }
}

impl DocumentMark {
    pub(super) fn flag(self, style: &mut TextStyle) -> &mut bool {
        match self {
            Self::Bold => &mut style.bold,
            Self::Italic => &mut style.italic,
            Self::Underline => &mut style.underline,
            Self::Strikethrough => &mut style.strikethrough,
            Self::Overline => &mut style.overline,
            Self::Monospace => &mut style.monospace,
        }
    }
}

impl RichDocument {
    /// Load rich text (including Markdown output) without manufacturing undo entries.
    /// Styles and links that span a newline are split at paragraph boundaries.
    pub fn from_styled_text(source: StyledText) -> Result<Self, DocumentError> {
        if source.paragraphs().iter().any(|p| p.style.cell.is_some()) {
            super::tables::validate_paragraphs(source.text(), source.paragraphs())?;
        }
        let mut blocks = Vec::new();
        let mut next_id = 0;
        let mut start = 0;
        let text = source.text();
        for (end, separator) in text
            .match_indices(['\r', '\n'])
            .chain(std::iter::once((text.len(), "")))
        {
            if end < start {
                continue;
            }
            let mut fragment = ParagraphBuilder::default();
            fragment.append_through(&source, start..end);
            blocks.push(fragment.build_block(take_id(&mut next_id)?)?);
            start = end + separator.len();
            if separator == "\r" && text[start..].starts_with('\n') {
                start += 1;
            }
        }
        let selection = DocumentSelection::caret(DocumentPosition {
            block: blocks[0].id,
            byte: 0,
        });
        Ok(Self {
            changes: Default::default(),
            state: Revision { blocks, selection },
            next_id,
            undo: VecDeque::new(),
            redo: Vec::new(),
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Text-only projection. An image is a block, not a hidden character.
    /// A caller editing a document with images must use block positions.
    pub fn plain_text(&self) -> Result<String, DocumentError> {
        Self::plain_blocks(self.blocks())
    }

    pub(super) fn plain_blocks(blocks: &[DocumentBlock]) -> Result<String, DocumentError> {
        let mut text = String::new();
        for (i, block) in blocks.iter().enumerate() {
            if i != 0 {
                text.push('\n');
            }
            text.push_str(paragraph(block)?.text());
        }
        Ok(text)
    }

    /// One selectable styled surface, with all runs and link offsets rebased.
    pub fn styled_text(&self) -> Result<StyledText, DocumentError> {
        Self::styled_blocks(self.blocks())
    }

    pub(super) fn styled_blocks(blocks: &[DocumentBlock]) -> Result<StyledText, DocumentError> {
        if let [block] = blocks {
            return paragraph(block).cloned();
        }
        let mut out = ParagraphBuilder::default();
        let mut paragraphs = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            if i != 0 {
                out.text.push('\n');
            }
            let text = paragraph(block)?;
            let start = out.text.len();
            out.append_through(text, 0..text.text().len());
            paragraphs.extend(text.paragraphs().iter().map(|p| StyledParagraph {
                start: start + p.start,
                end: start + p.end,
                style: p.style,
            }));
        }
        Ok(StyledText::from_parts(out.text, out.runs, out.links)?
            .with_paragraphs(paragraphs)?
            .with_inline_images(out.images)?
            .with_anchors(out.anchors)?)
    }

    /// Convert an LF-normalized editor byte offset to a grapheme-safe position.
    pub fn position_at(&self, byte: usize) -> Result<DocumentPosition, DocumentError> {
        Self::position_in(self.blocks(), byte)
    }

    pub(super) fn position_in(
        blocks: &[DocumentBlock],
        mut byte: usize,
    ) -> Result<DocumentPosition, DocumentError> {
        for block in blocks {
            let text = paragraph(block)?.text();
            if byte <= text.len() {
                if grapheme_ceiling(text, byte) != byte {
                    return Err(DocumentError::InvalidPosition);
                }
                return Ok(DocumentPosition {
                    block: block.id,
                    byte,
                });
            }
            byte -= text.len() + 1;
        }
        Err(DocumentError::InvalidPosition)
    }

    pub fn offset_of(&self, position: DocumentPosition) -> Result<usize, DocumentError> {
        self.offset_in(0..self.blocks().len(), position)
    }

    pub(super) fn offset_in(
        &self,
        range: Range<usize>,
        position: DocumentPosition,
    ) -> Result<usize, DocumentError> {
        let (index, byte) = self.locate(position)?;
        if !range.contains(&index) {
            return Err(DocumentError::InvalidPosition);
        }
        self.blocks()[range.start..index]
            .iter()
            .try_fold(byte, |offset, block| {
                Ok(offset + paragraph(block)?.text().len() + 1)
            })
    }

    /// Keep anchor and focus in their original order, including reversed selections.
    pub fn selection_offsets(&self) -> Result<(usize, usize), DocumentError> {
        let current = self.selection();
        Ok((
            self.offset_of(current.anchor)?,
            self.offset_of(current.focus)?,
        ))
    }

    pub fn select_offsets(&mut self, anchor: usize, focus: usize) -> Result<(), DocumentError> {
        let selection = DocumentSelection {
            anchor: self.position_at(anchor)?,
            focus: self.position_at(focus)?,
        };
        self.select(selection)
    }

    /// Apply a full text edit from a multiline host. Prefer the current selection
    /// when it explains the change, even for repeated characters. Otherwise
    /// retain the longest common prefix and suffix of whole graphemes.
    pub fn sync_text(&mut self, draft: &str) -> Result<bool, DocumentError> {
        let before = self.plain_text()?;
        let after = normalize_lines(draft);
        if before == after {
            return Ok(false);
        }
        let (a, b) = self.selection_offsets()?;
        let (removed, inserted) =
            StyledText::draft_change(&before, &after, Some(a.min(b)..a.max(b)));
        let selection = DocumentSelection {
            anchor: self.position_at(removed.start)?,
            focus: self.position_at(removed.end)?,
        };
        self.replace(selection, &after[inserted])?;
        Ok(true)
    }

    /// Replace all whole-grapheme occurrences. Search the original text once,
    /// never the inserted text. One undo restores the content and selection.
    pub fn replace_all(&mut self, needle: &str, replacement: &str) -> Result<usize, DocumentError> {
        if needle.is_empty() {
            return Ok(0);
        }
        let needle = normalize_lines(needle);
        let replacement = normalize_lines(replacement);
        if needle == replacement {
            return Ok(0);
        }
        let original = self.plain_text()?;
        let boundaries: Vec<_> = original
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(original.len()))
            .collect();
        let mut matches = Vec::new();
        let mut next = 0;
        for &start in &boundaries {
            if start >= next && original[start..].starts_with(needle.as_ref()) {
                let end = start + needle.len();
                if boundaries.binary_search(&end).is_ok() {
                    matches.push(start..end);
                    next = end;
                }
            }
        }
        if matches.is_empty() {
            return Ok(0);
        }

        let mut next_id = self.next_id;
        let mut blocks = Vec::with_capacity(self.blocks().len());
        let mut base = 0;
        let mut pending = ParagraphBuilder::default();
        let mut id = self.blocks()[0].id;
        let mut changes = matches.iter().peekable();
        let mut skip = 0;
        let mut caret = None;
        for (i, block) in self.blocks().iter().enumerate() {
            let old = paragraph(block)?;
            let end = base + old.text().len();
            if skip > end {
                base = end + 1;
                continue;
            }
            let mut at = skip.max(base);
            if at == base && changes.peek().is_none_or(|m| m.start > end) && id == block.id {
                blocks.push(block.clone());
            } else {
                while let Some(change) = changes.next_if(|m| m.start <= end) {
                    let from = change.start - base;
                    pending.append(old, at - base..from);
                    let runs = old.runs();
                    let style = runs
                        .get(runs.partition_point(|r| r.end <= from))
                        .filter(|r| r.start <= from)
                        .map(|r| r.style.clone());
                    let links = old.links();
                    let link = links
                        .get(links.partition_point(|r| r.end <= from))
                        .filter(|r| r.start <= from && change.end <= base + r.end);
                    for (line, text) in replacement.split('\n').enumerate() {
                        if line > 0 {
                            let continuation = pending.paragraph.unwrap_or_default().continuation();
                            blocks.push(std::mem::take(&mut pending).build_block(id)?);
                            pending.paragraph = Some(continuation);
                            id = take_id(&mut next_id)?;
                        }
                        pending.insert(text, style.clone(), link);
                    }
                    caret = Some((blocks.len(), pending.text.len()));
                    at = change.end;
                    skip = at;
                }
                if at <= end {
                    pending.append_through(old, at - base..end - base);
                    blocks.push(std::mem::take(&mut pending).build_block(id)?);
                }
            }
            if skip <= end
                && let Some(next) = self.blocks().get(i + 1)
            {
                id = next.id;
            }
            base = end + 1;
        }
        let Some((index, byte)) = caret else {
            return Err(DocumentError::InvalidPosition);
        };
        let block = &blocks[index];
        let position = DocumentPosition {
            block: block.id,
            byte: grapheme_ceiling(paragraph(block)?.text(), byte),
        };
        self.next_id = next_id;
        self.commit(blocks, DocumentSelection::caret(position))?;
        Ok(matches.len())
    }

    /// Literal, case-sensitive search. Start after the current selection and
    /// optionally wrap. Never select part of a combining sequence or emoji.
    pub fn find_next(&mut self, needle: &str, wrap: bool) -> Result<bool, DocumentError> {
        if needle.is_empty() {
            return Ok(false);
        }
        let (a, b) = self.selection_offsets()?;
        let Some(found) = Self::find_in_blocks(self.blocks(), a.max(b), needle, wrap)? else {
            return Ok(false);
        };
        self.select(found)?;
        Ok(true)
    }

    pub(super) fn find_in_blocks(
        blocks: &[DocumentBlock],
        start: usize,
        needle: &str,
        wrap: bool,
    ) -> Result<Option<DocumentSelection>, DocumentError> {
        let flat;
        let text = if let [block] = blocks {
            paragraph(block)?.text()
        } else {
            flat = Self::plain_blocks(blocks)?;
            &flat
        };
        let needle = normalize_lines(needle);
        let matches = |i: usize| {
            text[i..].starts_with(needle.as_ref())
                && grapheme_ceiling(text, i + needle.len()) == i + needle.len()
        };
        let next = text[start..]
            .grapheme_indices(true)
            .map(|(i, _)| i + start)
            .chain(
                text[..if wrap { start } else { 0 }]
                    .grapheme_indices(true)
                    .map(|(i, _)| i),
            )
            .find(|&i| matches(i));
        let Some(index) = next else {
            return Ok(None);
        };
        Ok(Some(DocumentSelection {
            anchor: Self::position_in(blocks, index)?,
            focus: Self::position_in(blocks, index + needle.len())?,
        }))
    }

    fn selected_attribute<T: PartialEq>(
        &self,
        read: impl Fn(TextStyle) -> T,
    ) -> Result<SelectionAttribute<T>, DocumentError> {
        let mut result = SelectionAttribute::Empty;
        self.selected_runs(|_, _, style| {
            result.include(read(style));
        })?;
        Ok(result)
    }

    /// Read one flag independently of other formatting on the same runs.
    pub fn selection_mark(
        &self,
        mark: DocumentMark,
    ) -> Result<SelectionAttribute<bool>, DocumentError> {
        self.selected_attribute(|mut style| *mark.flag(&mut style))
    }

    pub fn selection_font_size(
        &self,
    ) -> Result<SelectionAttribute<Option<InlineFontSize>>, DocumentError> {
        self.selected_attribute(|s| s.font_size)
    }

    pub fn selection_font_family(
        &self,
    ) -> Result<SelectionAttribute<Option<FontFamilyName>>, DocumentError> {
        self.selected_attribute(|s| s.font_family)
    }

    pub fn selection_baseline(&self) -> Result<SelectionAttribute<TextBaseline>, DocumentError> {
        self.selected_attribute(|s| s.baseline)
    }

    pub fn set_font_size(
        &mut self,
        font_size: Option<InlineFontSize>,
    ) -> Result<(), DocumentError> {
        self.format_selection(|style| TextStyle {
            font_size,
            font_scale: None,
            ..style
        })
    }

    pub fn set_font_family(
        &mut self,
        font_family: Option<FontFamilyName>,
    ) -> Result<(), DocumentError> {
        self.format_selection(|style| TextStyle {
            font_family: font_family.clone(),
            ..style
        })
    }

    pub fn set_baseline(&mut self, baseline: TextBaseline) -> Result<(), DocumentError> {
        self.format_selection(|style| TextStyle { baseline, ..style })
    }

    /// Uniform(None) means every glyph inherits its color from the editor.
    pub fn selection_color(
        &self,
    ) -> Result<SelectionAttribute<Option<crate::Color>>, DocumentError> {
        self.selected_attribute(|style| style.color)
    }

    /// Change only the foreground color. None restores the inherited color.
    /// One undo restores every affected paragraph and the selection direction.
    pub fn set_text_color(&mut self, color: Option<crate::Color>) -> Result<(), DocumentError> {
        self.format_selection(|style| TextStyle { color, ..style })
    }

    /// The explicit highlight on the selected text, independent of the
    /// selection brush and the background of the control.
    pub fn selection_background(
        &self,
    ) -> Result<SelectionAttribute<Option<crate::Color>>, DocumentError> {
        self.selected_attribute(|style| style.background)
    }

    /// Set or remove inline highlighting without changing marks or links.
    pub fn set_text_background(
        &mut self,
        background: Option<crate::Color>,
    ) -> Result<(), DocumentError> {
        self.format_selection(|style| TextStyle {
            background,
            ..style
        })
    }

    /// Enable a mark over a mixed selection, or remove it if every character
    /// already carries it. A single undo restores the entire operation.
    pub fn toggle_mark(&mut self, mark: DocumentMark) -> Result<(), DocumentError> {
        let all = self.selection_mark(mark)? == SelectionAttribute::Uniform(true);
        self.format_selection(|mut style| {
            if mark == DocumentMark::Bold {
                style.font_weight = None;
            }
            *mark.flag(&mut style) = !all;
            style
        })
    }

    fn selected_runs(
        &self,
        mut visit: impl FnMut(usize, Range<usize>, TextStyle),
    ) -> Result<(), DocumentError> {
        let ((first, start), (last, end)) = self.ordered(self.selection())?;
        for i in first..=last {
            let DocumentBlockKind::Paragraph(text) = &self.blocks()[i].kind else {
                continue;
            };
            let mut at = if i == first { start } else { 0 };
            let limit = if i == last { end } else { text.text().len() };
            for run in text.runs() {
                if at >= limit || run.start >= limit {
                    break;
                }
                if run.end <= at {
                    continue;
                }
                if at < run.start {
                    visit(i, at..run.start, TextStyle::default());
                }
                let end = run.end.min(limit);
                visit(i, at.max(run.start)..end, run.style.clone());
                at = end;
            }
            if at < limit {
                visit(i, at..limit, TextStyle::default());
            }
        }
        Ok(())
    }

    pub(super) fn format_selection(
        &mut self,
        change: impl Fn(TextStyle) -> TextStyle,
    ) -> Result<(), DocumentError> {
        let mut edits = std::collections::BTreeMap::<usize, Vec<StyledRun>>::new();
        self.selected_runs(|i, span, style| {
            let updated = change(style.clone());
            if style != updated {
                edits.entry(i).or_default().push(StyledRun {
                    start: span.start,
                    end: span.end,
                    style: updated,
                });
            }
        })?;
        if edits.is_empty() {
            return Ok(());
        }
        let mut blocks = self.blocks().to_vec();
        for (index, replacements) in edits {
            let text = paragraph(&blocks[index])?;
            blocks[index].kind = DocumentBlockKind::Paragraph(text.with_style_edits(replacements)?);
        }
        self.commit(blocks, self.selection())?;
        Ok(())
    }
}

impl StyledText {
    /// Derive one replacement from a native whole-buffer update. Prefer the
    /// active selection when repeated text makes more than one edit possible.
    /// The two returned byte ranges belong to the old and new strings.
    #[doc(hidden)]
    pub fn draft_change(
        before: &str,
        after: &str,
        selection: Option<Range<usize>>,
    ) -> (Range<usize>, Range<usize>) {
        if let Some(range) = selection
            && before.get(range.clone()).is_some()
            && after.len() >= range.start + before.len() - range.end
            && after.starts_with(&before[..range.start])
            && after.ends_with(&before[range.end..])
        {
            let inserted = range.start..after.len() - (before.len() - range.end);
            return (range, inserted);
        }
        let prefix = common_bytes(before.graphemes(true), after.graphemes(true));
        let suffix = common_bytes(
            before[prefix..].graphemes(true).rev(),
            after[prefix..].graphemes(true).rev(),
        );
        (prefix..before.len() - suffix, prefix..after.len() - suffix)
    }
}

fn common_bytes<'a, 'b>(
    left: impl Iterator<Item = &'a str>,
    right: impl Iterator<Item = &'b str>,
) -> usize {
    left.zip(right)
        .take_while(|(a, b)| a == b)
        .map(|(s, _)| s.len())
        .sum()
}

impl StyledText {
    /// Style all touched paragraphs. An end exactly at the start of the
    /// following paragraph leaves that paragraph alone.
    pub fn with_paragraph_format(
        &self,
        range: Range<usize>,
        format: ParagraphFormat,
    ) -> Result<Self, DocumentError> {
        self.check_editor_range(&range)?;
        let mut action = format;
        let entries = paragraph_ranges(self.text())
            .filter_map(|line| {
                let mut style = self.paragraph_style_at(line.start);
                if range.start <= line.end
                    && (line.start < range.end || range.is_empty() && line.start == range.start)
                {
                    style = style.changed(action);
                    action = action.following();
                }
                (style != ParagraphStyle::default()).then_some(StyledParagraph {
                    start: line.start,
                    end: line.end,
                    style,
                })
            })
            .collect();
        Ok(self.with_paragraphs(entries)?)
    }

    /// Resolve heading defaults only at layout time. Clearing a heading
    /// recovers the exact explicit sizes and marks from the authored runs.
    #[doc(hidden)]
    pub fn resolve_headings(&self, body_pixels: f32) -> Self {
        let mut edits = Vec::new();
        for p in self.paragraphs() {
            if p.style.heading.is_none() && !p.style.cell.is_some_and(|cell| cell.header) {
                continue;
            }
            let size = p.style.heading.and_then(|heading| {
                InlineFontSize::from_pixels((body_pixels * heading.scale()).clamp(1., 512.).into())
            });
            for (range, mut style, _) in self.spans(p.start..p.end) {
                style.bold = true;
                if style.font_size.is_none() && style.font_scale.is_none() {
                    style.font_size = size;
                }
                edits.push(StyledRun {
                    start: range.start,
                    end: range.end,
                    style,
                });
            }
        }
        self.with_style_edits(edits)
            .unwrap_or_else(|_| self.clone())
    }
}

impl RichDocument {
    /// Apply one paragraph command across a directed selection. Pictures
    /// between the endpoint paragraphs keep their identity and contents.
    pub fn format_paragraphs(&mut self, format: ParagraphFormat) -> Result<(), DocumentError> {
        let selection = self.selection();
        let ((first, start), (last, end)) = self.ordered(selection)?;
        let limit = if end == 0 && last != first {
            last
        } else {
            last + 1
        };
        let mut blocks = self.blocks().to_vec();
        let mut changed = false;
        let mut action = format;
        for (offset, block) in blocks[first..limit].iter_mut().enumerate() {
            if let DocumentBlockKind::Paragraph(text) = &mut block.kind {
                let begin = if offset == 0 { start } else { 0 };
                let finish = if first + offset == last {
                    end
                } else {
                    text.text().len()
                };
                let mut edited = false;
                let parts = paragraph_ranges(text.text())
                    .map(|line| {
                        let mut style = text.paragraph_style_at(line.start);
                        if begin <= line.end
                            && (line.start < finish
                                || line.start == begin
                                || first + offset < last && line.start == finish)
                        {
                            let next = style.changed(action);
                            edited |= style != next;
                            style = next;
                            action = action.following();
                        }
                        StyledParagraph {
                            start: line.start,
                            end: line.end,
                            style,
                        }
                    })
                    .filter(|p| p.style != ParagraphStyle::default())
                    .collect();
                if edited {
                    *text = text.with_block_paragraphs(parts)?;
                    changed = true;
                }
            }
        }
        if changed {
            self.commit(blocks, selection)?;
        }
        Ok(())
    }
}
