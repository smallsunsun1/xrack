//! Formatting and splicing an editor's flat styled value. Document blocks
//! and controls share the same grapheme affinity and range normalization.
use super::{
    DocumentError, DocumentMark, ParagraphBuilder, StyledRun, StyledText, TextStyle,
    typing_attributes,
};
use std::ops::Range;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RichTextFormat {
    Toggle(DocumentMark),
    Foreground(Option<crate::Color>),
    Background(Option<crate::Color>),
    FontSize(Option<crate::InlineFontSize>),
    FontWeight(Option<crate::InlineFontWeight>),
    LetterSpacing(Option<crate::TextDistance>),
    WordSpacing(Option<crate::TextDistance>),
    FontFeatures(Option<crate::OpenTypeFeatures>),
    FontVariations(Option<crate::FontVariations>),
    FontFamily(Option<crate::FontFamilyName>),
    ToggleBaseline(crate::TextBaseline),
    Link(Option<String>),
    Paragraph(crate::ParagraphFormat),
    Clear,
}

impl RichTextFormat {
    pub fn change_typing_style(&self, mut style: TextStyle) -> TextStyle {
        match self {
            Self::Toggle(mark) => {
                if *mark == DocumentMark::Bold {
                    style.font_weight = None;
                }
                let flag = mark.flag(&mut style);
                *flag = !*flag;
            }
            Self::Foreground(color) => style.color = *color,
            Self::Background(color) => style.background = *color,
            Self::FontSize(size) => {
                style.font_size = *size;
                style.font_scale = None;
            }
            Self::FontWeight(value) => style.set_font_weight(*value),
            Self::LetterSpacing(value) => style.letter_spacing = *value,
            Self::WordSpacing(value) => style.word_spacing = *value,
            Self::FontFeatures(value) => style.font_features = value.clone(),
            Self::FontVariations(value) => style.font_variations = value.clone(),
            Self::FontFamily(name) => style.font_family = name.clone(),
            Self::ToggleBaseline(target) => {
                style.baseline = if style.baseline == *target {
                    crate::TextBaseline::Normal
                } else {
                    *target
                }
            }
            Self::Clear => style = TextStyle::default(),
            Self::Paragraph(_) | Self::Link(_) => {}
        }
        style
    }
}

impl StyledText {
    /// Copy the selected content immediately after itself. A copied whole
    /// list item continues the local counter instead of restarting it.
    #[doc(hidden)]
    pub fn duplicate_fragment(&self, range: Range<usize>) -> Result<Self, DocumentError> {
        self.check_editor_range(&range)?;
        let mut fragment = self.clipped(range.clone());
        if self.text()[range].ends_with(['\r', '\n'])
            && let Some(item) = fragment.paragraph_style_at(0).list
            && matches!(item.kind, super::ListKind::Numbered { .. })
        {
            fragment = fragment.with_paragraph_format(
                0..0,
                super::ParagraphFormat::List(Some(item.continuation())),
            )?;
        }
        Ok(fragment)
    }

    pub(super) fn check_editor_range(&self, range: &Range<usize>) -> Result<(), DocumentError> {
        if range.start > range.end
            || range.end > self.text().len()
            || [range.start, range.end]
                .into_iter()
                .any(|i| crate::floor_grapheme_boundary(self.text(), i) != i)
        {
            return Err(DocumentError::InvalidPosition);
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn normalized_lines(&self) -> Result<Self, DocumentError> {
        if !self.text().contains('\r') {
            return Ok(self.clone());
        }
        let crlf: Vec<_> = self
            .text()
            .match_indices("\r\n")
            .map(|(start, _)| start)
            .collect();
        let normalized = |offset: usize| offset - crlf.partition_point(|start| *start < offset);
        let mut runs = self.runs().to_vec();
        let mut links = self.links().to_vec();
        let mut anchors = self.anchors().to_vec();
        for anchor in &mut anchors {
            anchor.start = normalized(anchor.start);
        }
        for run in &mut runs {
            run.start = normalized(run.start);
            run.end = normalized(run.end);
        }
        for link in &mut links {
            link.start = normalized(link.start);
            link.end = normalized(link.end);
        }
        let mut paragraphs = self.paragraphs().to_vec();
        let mut images = self.inline_images().to_vec();
        for image in &mut images {
            image.start = normalized(image.start);
        }
        for p in &mut paragraphs {
            p.start = normalized(p.start);
            p.end = normalized(p.end);
        }
        Ok(
            Self::from_parts(super::normalize_lines(self.text()), runs, links)?
                .with_paragraphs(paragraphs)?
                .with_inline_images(images)?
                .with_anchors(anchors)?,
        )
    }

    /// Exact replacement, including the case where the visible text remains
    /// unchanged. Inserted styles belong to the fragment, never its neighbors.
    pub fn with_fragment(
        &self,
        range: Range<usize>,
        fragment: &StyledText,
    ) -> Result<Self, DocumentError> {
        self.check_editor_range(&range)?;
        if self.table_cell_at(range.start).is_some() {
            return Ok(self.insert_cell_fragment(range, fragment)?.document);
        }
        let mut builder = ParagraphBuilder::default();
        builder.append(self, 0..range.start);
        builder.append_through(fragment, 0..fragment.text().len());
        builder.append_through(self, range.end..self.text().len());
        self.preserve_paragraphs(range, fragment.text(), Some(fragment), builder.finish()?)
    }

    pub fn typing_style_at(&self, offset: usize) -> Result<TextStyle, DocumentError> {
        self.check_editor_range(&(offset..offset))?;
        Ok(typing_attributes(self, offset, None).0.unwrap_or_default())
    }

    /// Plain clipboard text inherits the surviving left context. A paragraph
    /// start has no left context. Never turn a paste at either link endpoint
    /// or a replacement crossing out of a link into an active destination.
    #[doc(hidden)]
    pub fn with_plain_paste(
        &self,
        range: Range<usize>,
        value: &str,
        typing: Option<TextStyle>,
    ) -> Result<Self, DocumentError> {
        self.check_editor_range(&range)?;
        let local;
        let value = if value.contains(['\r', '\n']) && self.table_cell_at(range.start).is_some() {
            local = super::normalize_lines(value).replace('\n', "\u{2029}");
            local.as_str()
        } else {
            value
        };
        let (mut inherited, link) = typing_attributes(self, range.start, None);
        if range.start == 0 || self.text()[..range.start].ends_with(['\r', '\n', '\u{2029}']) {
            inherited = None;
        }
        let link = link.filter(|link| range.end <= link.end && !value.contains(['\r', '\n']));
        let mut builder = ParagraphBuilder::default();
        builder.append(self, 0..range.start);
        builder.insert(
            value,
            typing.or(inherited).filter(|s| *s != TextStyle::default()),
            link,
        );
        builder.append_through(self, range.end..self.text().len());
        builder.finish_typing(self, range, value)
    }

    /// A mixed range is enabled on toggle. Do not format paragraph breaks,
    /// change the text, or merge link identities while editing a style.
    pub fn with_format(
        &self,
        range: Range<usize>,
        format: RichTextFormat,
    ) -> Result<Self, DocumentError> {
        if let RichTextFormat::Paragraph(paragraph) = format {
            return self.with_paragraph_format(range, paragraph);
        }
        if let RichTextFormat::Link(href) = format {
            return self.with_link(range, href.as_deref());
        }
        self.check_editor_range(&range)?;
        if range.is_empty() {
            return Ok(self.clone());
        }
        let mut all = true;
        if let RichTextFormat::ToggleBaseline(target) = format {
            self.visit_selected_styles(range.clone(), |style| all &= style.baseline == target);
        }
        if let RichTextFormat::Toggle(mark) = format {
            self.visit_selected_styles(range.clone(), |mut style| all &= *mark.flag(&mut style));
        }
        let mut edits = Vec::new();
        for (part, style, _) in self.spans(range.clone()) {
            let mut changed = style.clone();
            match &format {
                RichTextFormat::Toggle(mark) => {
                    if *mark == DocumentMark::Bold {
                        changed.font_weight = None;
                    }
                    *mark.flag(&mut changed) = !all;
                }
                RichTextFormat::ToggleBaseline(target) => {
                    changed.baseline = if all {
                        crate::TextBaseline::Normal
                    } else {
                        *target
                    }
                }
                _ => changed = format.change_typing_style(changed),
            }
            if style == changed {
                continue;
            }
            let mut start = part.start;
            for chunk in self.text()[part].split_inclusive(['\r', '\n']) {
                let value = chunk.trim_end_matches(['\r', '\n']);
                if !value.is_empty() {
                    edits.push(StyledRun {
                        start,
                        end: start + value.len(),
                        style: changed.clone(),
                    });
                }
                start += chunk.len();
            }
        }
        self.with_style_edits(edits)
    }

    /// Apply sorted, nonoverlapping changes to the run table only. The two
    /// editor models share this operation and the same merge rules.
    pub(super) fn with_style_edits(&self, edits: Vec<StyledRun>) -> Result<Self, DocumentError> {
        if edits.is_empty() {
            return Ok(self.clone());
        }
        let mut result: Vec<StyledRun> = Vec::with_capacity(self.runs().len());
        let mut add = |start: usize, end: usize, style: TextStyle| {
            if start >= end || style == TextStyle::default() {
                return;
            }
            if let Some(last) = result
                .last_mut()
                .filter(|last| last.end == start && last.style == style)
            {
                last.end = end;
            } else {
                result.push(StyledRun { start, end, style });
            }
        };
        let mut at = 0;
        let mut runs = self.runs().iter().peekable();
        for edit in edits {
            while let Some(run) = runs.peek().filter(|run| run.start < edit.start) {
                add(
                    at.max(run.start),
                    edit.start.min(run.end),
                    run.style.clone(),
                );
                if run.end > edit.start {
                    break;
                }
                runs.next();
            }
            add(edit.start, edit.end, edit.style);
            at = edit.end;
        }
        for run in runs {
            add(at.max(run.start), run.end, run.style.clone());
        }
        Ok(self.with_edited_runs(result)?)
    }
}
