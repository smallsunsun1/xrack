use super::style_runs::{RunView, StyleRuns};
use crate::{Color, StyledImage, StyledParagraph};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{
    borrow::Cow,
    sync::{Arc, Weak},
};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Shared by editing commands and text queries. Positions are UTF-8 bytes.
pub fn floor_grapheme_boundary(text: &str, position: usize) -> usize {
    if position >= text.len() {
        return text.len();
    }
    // Start after the requested byte's scalar. The previous grapheme starts
    // at or before that byte, including when the byte is inside UTF-8.
    let next = text.ceil_char_boundary(position + 1);
    let mut cursor = GraphemeCursor::new(next, text.len(), true);
    if let Ok(Some(index)) = cursor.prev_boundary(text, 0) {
        return index;
    }
    text.grapheme_indices(true)
        .take_while(|(index, _)| *index <= position)
        .last()
        .map_or(0, |(index, _)| index)
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub overline: bool,
    pub transform: crate::TextTransform,
    /// A factor of the editor body size, resolved after font scaling.
    pub font_scale: Option<crate::LineScale>,
    pub color: Option<Color>,
    /// Inline highlight drawn behind the text, below an active selection.
    pub background: Option<Color>,
    pub font_family: Option<crate::FontFamilyName>,
    pub font_size: Option<crate::InlineFontSize>,
    pub baseline: crate::TextBaseline,
    pub font_weight: Option<crate::InlineFontWeight>,
    pub letter_spacing: Option<crate::TextDistance>,
    pub word_spacing: Option<crate::TextDistance>,
    pub font_features: Option<crate::OpenTypeFeatures>,
    pub font_variations: Option<crate::FontVariations>,
}

impl TextStyle {
    pub(super) fn markdown_code(&mut self) {
        const KERN: &[([u8; 4], u16)] = &[(*b"kern", 1)];
        self.monospace = true;
        self.font_features
            .get_or_insert_with(|| crate::OpenTypeFeatures::from_compiled(KERN));
    }

    pub fn set_font_weight(&mut self, weight: Option<crate::InlineFontWeight>) {
        self.font_weight = weight;
        self.bold = weight.is_some_and(|w| w.value() >= 600);
    }

    pub fn effective_weight(&self, inherited: u16) -> u16 {
        if let Some(weight) = self.font_weight {
            return weight.value();
        }
        if self.bold {
            inherited.max(700)
        } else {
            inherited
        }
    }

    /// Kerning already defaults to on. Retain the author's setting in the
    /// document and HTML, but do not disable the uniform text layout cache
    /// or create a second shaping key for the default feature set.
    #[doc(hidden)]
    pub fn shaping_features(&self) -> Option<&crate::OpenTypeFeatures> {
        self.font_features.as_ref().filter(|features| {
            !features.settings().is_empty() && features.settings() != [(*b"kern", 1)]
        })
    }

    #[doc(hidden)]
    pub fn has_typography(&self) -> bool {
        self.font_size.is_some()
            || self.font_scale.is_some()
            || self.transform != crate::TextTransform::None
            || self.overline
            || self.font_weight.is_some()
            || self.word_spacing.is_some()
            || self.letter_spacing.is_some()
            || self.shaping_features().is_some()
            || self.font_variations.is_some()
            || self.font_family.is_some()
            || self.baseline != crate::TextBaseline::Normal
    }
}

/// A half-open UTF-8 byte range. Gaps use the element's base style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledRun {
    pub start: usize,
    pub end: usize,
    pub style: TextStyle,
}

/// A named HTML target at a UTF-8 grapheme boundary. Targets do not insert
/// characters or turn the surrounding text into a clickable link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledAnchor {
    pub start: usize,
    pub name: Cow<'static, str>,
}

impl StyledAnchor {
    pub(super) fn valid_name(name: &str) -> bool {
        !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || c.is_control())
    }
}

/// A link's visible text range and its application-defined destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledLink {
    pub start: usize,
    pub end: usize,
    pub href: Cow<'static, str>,
}

#[derive(Clone, Debug)]
enum Storage {
    Compiled(&'static CompiledStyledText),
    Owned(Arc<OwnedText>),
}

#[derive(Debug, Default)]
struct TextCache {
    inline_edit: Option<(Weak<OwnedText>, usize)>,
    tables: std::sync::OnceLock<super::document::TableIndex>,
    highlighted: std::sync::OnceLock<bool>,
    typography: std::sync::OnceLock<bool>,
    numbers: std::sync::OnceLock<Box<[u32]>>,
}

/// Static document data shared by generated components. Cloning the value
/// copies a single reference, including access to its lazy list counter.
#[derive(Debug)]
#[doc(hidden)]
pub struct CompiledStyledText {
    text: &'static str,
    runs: &'static [StyledRun],
    links: &'static [StyledLink],
    paragraphs: &'static [StyledParagraph],
    anchors: &'static [StyledAnchor],
    cache: TextCache,
}

impl CompiledStyledText {
    pub const fn new(
        text: &'static str,
        runs: &'static [StyledRun],
        links: &'static [StyledLink],
        paragraphs: &'static [StyledParagraph],
        anchors: &'static [StyledAnchor],
    ) -> Self {
        Self {
            text,
            runs,
            links,
            paragraphs,
            anchors,
            cache: TextCache {
                inline_edit: None,
                tables: std::sync::OnceLock::new(),
                highlighted: std::sync::OnceLock::new(),
                typography: std::sync::OnceLock::new(),
                numbers: std::sync::OnceLock::new(),
            },
        }
    }
}

#[derive(Debug)]
struct OwnedText {
    text: Arc<str>,
    runs: StyleRuns,
    links: Arc<[StyledLink]>,
    paragraphs: Arc<[StyledParagraph]>,
    images: Arc<[StyledImage]>,
    anchors: Arc<[StyledAnchor]>,
    prefix: Option<VerifiedPrefix>,
    cache: TextCache,
}

#[derive(Debug)]
struct VerifiedPrefix {
    previous: Weak<OwnedText>,
    bytes: usize,
    runs: usize,
    links: usize,
}

/// Immutable text with inline styles. Cloning shares the underlying data.
#[derive(Clone, Debug)]
pub struct StyledText(Storage);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StyledTextError {
    #[error("style ranges must be ordered, nonempty and aligned to grapheme boundaries")]
    InvalidRange,
    #[error("link ranges must be ordered, nonempty and aligned to grapheme boundaries")]
    InvalidLinkRange,
    #[error(
        "named targets need a nonempty name without whitespace and an ordered grapheme boundary"
    )]
    InvalidAnchor,
    #[error("paragraph ranges must be ordered, unique and cover complete paragraphs")]
    InvalidParagraphRange,
    #[error(
        "inline image requires a whole static asset, an inline description and dimensions between 1 and 4096 pixels"
    )]
    InvalidImage,
    #[error(
        "inline images must map to ordered, distinct object replacement characters at grapheme boundaries"
    )]
    InvalidImageRange,
    #[error(
        "a table requires a complete, non-overlapping grid with at most 64 columns and 4096 slots"
    )]
    InvalidTable,
    #[error("unsupported Markdown syntax: {0}")]
    Unsupported(&'static str),
}

impl StyledText {
    #[doc(hidden)]
    pub const fn from_compiled(value: &'static CompiledStyledText) -> Self {
        Self(Storage::Compiled(value))
    }
    fn cache(&self) -> &TextCache {
        match &self.0 {
            Storage::Compiled(doc) => &doc.cache,
            Storage::Owned(doc) => &doc.cache,
        }
    }

    fn from_owned(text: Arc<str>, runs: StyleRuns, links: Arc<[StyledLink]>) -> Self {
        Self::from_owned_document(
            text,
            runs,
            links,
            Arc::default(),
            Arc::default(),
            Arc::default(),
        )
    }
    fn from_owned_document(
        text: Arc<str>,
        runs: StyleRuns,
        links: Arc<[StyledLink]>,
        paragraphs: Arc<[StyledParagraph]>,
        images: Arc<[StyledImage]>,
        anchors: Arc<[StyledAnchor]>,
    ) -> Self {
        Self(Storage::Owned(Arc::new(OwnedText {
            text,
            runs,
            links,
            paragraphs,
            images,
            anchors,
            prefix: None,
            cache: TextCache::default(),
        })))
    }

    pub fn from_plain_text(text: impl Into<String>) -> Self {
        Self::from_owned(text.into().into(), StyleRuns::default(), Arc::default())
    }

    /// Restyling leaves all characters and link identities in place.
    pub(super) fn with_edited_runs(&self, runs: Vec<StyledRun>) -> Result<Self, StyledTextError> {
        if !valid_ranges(self.text(), runs.iter().map(|run| (run.start, run.end))) {
            return Err(StyledTextError::InvalidRange);
        }
        let (text, links) = match &self.0 {
            Storage::Compiled(doc) => (Arc::from(doc.text), Arc::from(doc.links)),
            Storage::Owned(value) => (value.text.clone(), value.links.clone()),
        };
        Ok(Self::from_owned_document(
            text,
            runs.into(),
            links,
            self.shared_paragraphs(),
            self.shared_images(),
            self.shared_anchors(),
        ))
    }

    pub fn from_runs(
        text: impl Into<String>,
        runs: Vec<StyledRun>,
    ) -> Result<Self, StyledTextError> {
        Self::from_parts(text, runs, Vec::new())
    }

    pub fn from_parts(
        text: impl Into<String>,
        runs: Vec<StyledRun>,
        links: Vec<StyledLink>,
    ) -> Result<Self, StyledTextError> {
        let text = text.into();
        if !valid_ranges(&text, runs.iter().map(|run| (run.start, run.end))) {
            return Err(StyledTextError::InvalidRange);
        }
        if !valid_ranges(&text, links.iter().map(|link| (link.start, link.end))) {
            return Err(StyledTextError::InvalidLinkRange);
        }
        Ok(Self::from_owned(text.into(), runs.into(), links.into()))
    }

    pub fn text(&self) -> &str {
        match &self.0 {
            Storage::Compiled(doc) => doc.text,
            Storage::Owned(document) => &document.text,
        }
    }

    pub fn runs(&self) -> &[StyledRun] {
        match &self.0 {
            Storage::Compiled(doc) => doc.runs,
            Storage::Owned(document) => document.runs.slice(),
        }
    }

    pub(super) fn run_view(&self) -> RunView<'_> {
        match &self.0 {
            Storage::Compiled(doc) => RunView::compiled(doc.runs),
            Storage::Owned(doc) => doc.runs.view(),
        }
    }

    /// Access style metadata without expanding deferred byte offsets.
    #[doc(hidden)]
    pub fn run_count(&self) -> usize {
        self.run_view().len()
    }

    #[doc(hidden)]
    pub fn styles_in(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = &TextStyle> {
        let runs = self.run_view();
        let first = runs.partition_end(|end| end <= range.start);
        (first..runs.len())
            .filter_map(move |i| runs.get(i))
            .take_while(move |r| range.start <= range.end && r.start < range.end)
            .map(|r| r.style)
    }

    /// Verify that every style before the returned index is unchanged
    /// and all later ones moved by the document's byte length delta.
    #[doc(hidden)]
    pub fn shifted_runs_from(&self, previous: &Self) -> Option<usize> {
        let (Storage::Owned(new), Storage::Owned(old)) = (&self.0, &previous.0) else {
            return None;
        };
        new.runs
            .suffix_from(&old.runs, new.text.len() as isize - old.text.len() as isize)
    }

    #[doc(hidden)]
    pub fn has_typography(&self) -> bool {
        if !self.paragraphs().is_empty() || !self.inline_images().is_empty() {
            return true;
        }
        let check = || {
            self.styles_in(0..self.text().len())
                .any(TextStyle::has_typography)
        };
        *self.cache().typography.get_or_init(check)
    }

    /// Keep the common unhighlighted paint path to a single traversal.
    #[doc(hidden)]
    pub fn has_highlights(&self) -> bool {
        let check = || {
            self.styles_in(0..self.text().len())
                .any(|style| style.background.is_some())
        };
        *self.cache().highlighted.get_or_init(check)
    }

    pub fn links(&self) -> &[StyledLink] {
        match &self.0 {
            Storage::Compiled(doc) => doc.links,
            Storage::Owned(document) => &document.links,
        }
    }

    /// Only explicitly styled paragraphs have an entry. A zero-length
    /// range represents an empty paragraph, including the final one.
    pub fn paragraphs(&self) -> &[StyledParagraph] {
        match &self.0 {
            Storage::Compiled(doc) => doc.paragraphs,
            Storage::Owned(doc) => &doc.paragraphs,
        }
    }

    pub(super) fn list_number(&self, index: usize) -> u32 {
        let compute = || super::document::list_numbers(self.text(), self.paragraphs());
        self.cache().numbers.get_or_init(compute)[index]
    }

    pub fn inline_images(&self) -> &[StyledImage] {
        match &self.0 {
            Storage::Compiled(..) => &[],
            Storage::Owned(doc) => &doc.images,
        }
    }

    /// Targets are in document order. A duplicate name resolves to its first occurrence.
    pub fn anchors(&self) -> &[StyledAnchor] {
        match &self.0 {
            Storage::Compiled(doc) => doc.anchors,
            Storage::Owned(doc) => &doc.anchors,
        }
    }

    pub fn anchor_position(&self, name: &str) -> Option<usize> {
        self.anchors()
            .iter()
            .find(|a| a.name.as_ref() == name)
            .map(|a| a.start)
    }

    fn shared_anchors(&self) -> Arc<[StyledAnchor]> {
        match &self.0 {
            Storage::Compiled(doc) => Arc::from(doc.anchors),
            Storage::Owned(doc) => doc.anchors.clone(),
        }
    }

    /// Names are literal, without a leading URL fragment separator.
    pub fn with_anchors(&self, anchors: Vec<StyledAnchor>) -> Result<Self, StyledTextError> {
        if anchors == self.anchors() {
            return Ok(self.clone());
        }
        let mut boundaries = self
            .text()
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .chain(std::iter::once(self.text().len()))
            .peekable();
        for anchor in &anchors {
            while boundaries.peek().is_some_and(|at| *at < anchor.start) {
                boundaries.next();
            }
            if boundaries.peek() != Some(&anchor.start) || !StyledAnchor::valid_name(&anchor.name) {
                return Err(StyledTextError::InvalidAnchor);
            }
        }
        let (text, runs, links) = self.shared_parts();
        Ok(Self::from_owned_document(
            text,
            runs,
            links,
            self.shared_paragraphs(),
            self.shared_images(),
            anchors.into(),
        ))
    }

    fn shared_images(&self) -> Arc<[StyledImage]> {
        match &self.0 {
            Storage::Compiled(..) => Arc::default(),
            Storage::Owned(doc) => doc.images.clone(),
        }
    }

    /// Attach or replace images without changing editor offsets or styling.
    pub fn with_inline_images(&self, images: Vec<StyledImage>) -> Result<Self, StyledTextError> {
        if images == self.inline_images() {
            return Ok(self.clone());
        }
        if !images
            .iter()
            .all(|item| self.text().get(item.start..item.end()) == Some(crate::INLINE_OBJECT))
            || !valid_ranges(
                self.text(),
                images.iter().map(|item| (item.start, item.end())),
            )
        {
            return Err(StyledTextError::InvalidImageRange);
        }
        let (text, runs, links) = self.shared_parts();
        Ok(Self::from_owned_document(
            text,
            runs,
            links,
            self.shared_paragraphs(),
            images.into(),
            self.shared_anchors(),
        ))
    }

    fn shared_parts(&self) -> (Arc<str>, StyleRuns, Arc<[StyledLink]>) {
        match &self.0 {
            Storage::Compiled(doc) => (
                Arc::from(doc.text),
                StyleRuns::from(doc.runs),
                Arc::from(doc.links),
            ),
            Storage::Owned(doc) => (doc.text.clone(), doc.runs.clone(), doc.links.clone()),
        }
    }

    fn shared_paragraphs(&self) -> Arc<[StyledParagraph]> {
        match &self.0 {
            Storage::Compiled(doc) => Arc::from(doc.paragraphs),
            Storage::Owned(doc) => doc.paragraphs.clone(),
        }
    }

    /// Replace ordinary text in an unformatted gap. No style or image can
    /// change sides. Both new joins must be grapheme boundaries. Keep
    /// the styles shared and translate the affected suffix on demand.
    pub(super) fn splice_plain_gap(
        &self,
        range: &std::ops::Range<usize>,
        replacement: &str,
    ) -> Option<Self> {
        let text = self.text();
        if self.run_count() == 0 && self.links().is_empty()
            || !self.anchors().is_empty()
            || !self.inline_images().is_empty()
            || self.paragraphs().iter().any(|p| p.style.cell.is_some())
            || self.paragraph_style_at(range.start).rule
        {
            return None;
        }

        let runs = self.run_view();
        let links = self.links();
        let run = runs.partition_end(|end| end < range.start);
        let link = links.partition_point(|r| r.end < range.start);
        // Let the general builder handle mark inheritance, touching ranges
        // and any coalescing of previously adjacent annotations.
        if runs.get(run).is_some_and(|r| r.start <= range.end)
            || links.get(link).is_some_and(|r| r.start <= range.end)
            // Only the splice builders set inline_edit, after merging or
            // checking adjacent annotations. Imported values need one check.
            || (self.cache().inline_edit.is_none() && (
                self.runs().windows(2).any(|r| r[0].end == r[1].start && r[0].style == r[1].style)
                || links.windows(2).any(|r| r[0].end == r[1].start && r[0].href == r[1].href)))
        {
            return None;
        }
        let mut updated = String::with_capacity(text.len() - range.len() + replacement.len());
        updated.push_str(&text[..range.start]);
        updated.push_str(replacement);
        updated.push_str(&text[range.end..]);
        // The caller has checked the original range. A combining mark,
        // emoji join or ambiguous regional-indicator context at either new
        // edge requires the full builder to recheck the surrounding marks.
        if !local_boundary(&updated, range.start)
            || !local_boundary(&updated, range.start + replacement.len())
        {
            return None;
        }
        let (_, mut runs, mut links) = self.shared_parts();
        if range.len() != replacement.len() {
            let shift = |byte| range.start + replacement.len() + (byte - range.end);
            runs.shift_suffix(run, replacement.len() as isize - range.len() as isize);
            if link < links.len() {
                for item in &mut Arc::make_mut(&mut links)[link..] {
                    item.start = shift(item.start);
                    item.end = shift(item.end);
                }
            }
        }
        let mut result = Self::from_owned(updated.into(), runs, links);
        if !result.rebase_inline_metadata(self, range, replacement, true) {
            return None;
        }
        // These flags depend only on marks. A plain gap changes neither
        // their values nor their count, even when the last run moves.
        let old = self.cache();
        let new = result.cache();
        if let Some(&flag) = old.typography.get() {
            let _ = new.typography.set(flag);
        }
        if let Some(&flag) = old.highlighted.get() {
            let _ = new.highlighted.set(flag);
        }
        Some(result)
    }

    /// Record a verified local edit. Neither the text nor the paragraph
    /// before or after the edited paragraph needs to be segmented again.
    /// This is only used for a fresh, validated splice of text and annotations.
    pub(super) fn rebase_inline_metadata(
        &mut self,
        source: &Self,
        range: &std::ops::Range<usize>,
        inserted: &str,
        unchanged_neighbors: bool,
    ) -> bool {
        let separators = ['\r', '\n', '\u{2028}', '\u{2029}'];
        if inserted.contains(separators)
            || source.text()[range.clone()].contains(separators)
            || (inserted.is_empty()
                && source.text()[..range.start].ends_with('\r')
                && source.text()[range.end..].starts_with('\n'))
            || source.paragraph_style_at(range.start).rule
            || source.paragraphs().iter().any(|p| p.style.cell.is_some())
        {
            return false;
        }
        let Storage::Owned(next) = &mut self.0 else {
            return false;
        };
        let Some(next) = Arc::get_mut(next) else {
            return false;
        };
        if !next.paragraphs.is_empty() {
            return false;
        }
        let mut entries = source.shared_paragraphs();
        if inserted.len() != range.len() {
            let first = entries.partition_point(|p| p.end < range.start);
            if first < entries.len() {
                let tail = range.start + inserted.len();
                for p in &mut Arc::make_mut(&mut entries)[first..] {
                    if p.start > range.start {
                        p.start = tail + (p.start - range.end);
                    }
                    p.end = tail + (p.end - range.end);
                }
            }
        }
        next.paragraphs = entries;
        if unchanged_neighbors && let Storage::Owned(old) = &source.0 {
            // The weak identity cannot alias a recycled allocation and does
            // not retain an undo chain or the previous contents.
            next.cache.inline_edit = Some((Arc::downgrade(old), range.start));
        }
        true
    }

    /// If only one paragraph changed, return an offset in that paragraph.
    /// This proof is valid for the immediately preceding storage only.
    #[doc(hidden)]
    pub fn inline_edit_since(&self, previous: &Self) -> Option<usize> {
        let Storage::Owned(previous) = &previous.0 else {
            return None;
        };
        let (old, at) = self.cache().inline_edit.as_ref()?;
        (old.as_ptr() == Arc::as_ptr(previous)).then_some(*at)
    }

    /// Replace paragraph metadata without changing the string, runs or links.
    pub fn with_paragraphs(
        &self,
        paragraphs: Vec<StyledParagraph>,
    ) -> Result<Self, StyledTextError> {
        let value = self.store_paragraphs(paragraphs)?;
        value.index_tables(false)?;
        Ok(value)
    }

    fn index_tables(&self, isolated: bool) -> Result<(), StyledTextError> {
        if self.paragraphs().iter().any(|p| p.style.cell.is_some()) {
            let index =
                super::document::TableIndex::build(self.text(), self.paragraphs(), isolated)?;
            let _ = self.cache().tables.set(index);
        }
        Ok(())
    }

    pub(super) fn table_index(&self) -> &super::document::TableIndex {
        self.cache().tables.get_or_init(|| {
            let isolated = self
                .paragraphs()
                .first()
                .is_some_and(|p| p.start == 0 && p.style.cell.is_some())
                && !self.text().contains(['\r', '\n']);
            super::document::TableIndex::build(self.text(), self.paragraphs(), isolated)
                .unwrap_or_default()
        })
    }

    pub fn with_block_style(&self, style: crate::ParagraphStyle) -> Result<Self, StyledTextError> {
        self.with_block_paragraphs(
            super::document::paragraph_ranges(self.text())
                .map(|p| StyledParagraph {
                    start: p.start,
                    end: p.end,
                    style,
                })
                .collect(),
        )
    }

    /// One RichDocument block may own several independently styled
    /// paragraphs in the same cell. Neighboring cells are validated on assembly.
    pub fn with_block_paragraphs(
        &self,
        entries: Vec<StyledParagraph>,
    ) -> Result<Self, StyledTextError> {
        if self.text().contains(['\r', '\n']) {
            return Err(StyledTextError::InvalidParagraphRange);
        }
        let value = self.store_paragraphs(entries)?;
        value.index_tables(true)?;
        Ok(value)
    }

    fn store_paragraphs(
        &self,
        mut paragraphs: Vec<StyledParagraph>,
    ) -> Result<Self, StyledTextError> {
        if paragraphs == self.paragraphs() {
            return Ok(self.clone());
        }
        let mut lines = super::document::paragraph_ranges(self.text());
        for p in &paragraphs {
            if !p.style.rule_width.is_valid()
                || !p.style.rule && p.style.rule_width != crate::TableWidth::Auto
                || p.style.list_style != crate::ListStyle::Default
                    && !p.style.list.is_some_and(|l| {
                        p.style
                            .list_style
                            .accepts(matches!(l.kind, crate::ListKind::Numbered { .. }))
                            && !matches!(l.kind, crate::ListKind::Task { .. })
                    })
                || p.style.quote_depth > crate::ParagraphStyle::MAX_QUOTE_DEPTH
                || p.style.rule
                    && (p.start != p.end
                        || p.style.list.is_some()
                        || p.style.cell.is_some()
                        || p.style.heading.is_some())
            {
                return Err(StyledTextError::InvalidParagraphRange);
            }
            if p.style.cell.is_some_and(|cell| !cell.is_valid()) {
                return Err(StyledTextError::InvalidTable);
            }
            if let Some(item) = p.style.list
                && (!(1..=crate::ListItem::MAX_DEPTH).contains(&item.depth)
                    || p.style.heading.is_some())
            {
                return Err(StyledTextError::InvalidParagraphRange);
            }
            if lines.find(|line| line.start >= p.start) != Some(p.start..p.end) {
                return Err(StyledTextError::InvalidParagraphRange);
            }
        }
        paragraphs.retain(|p| p.style != crate::ParagraphStyle::default());
        let (text, runs, links) = self.shared_parts();
        Ok(Self::from_owned_document(
            text,
            runs,
            links,
            paragraphs.into(),
            self.shared_images(),
            self.shared_anchors(),
        ))
    }

    pub(super) fn with_edited_links(
        &self,
        links: Vec<StyledLink>,
    ) -> Result<Self, StyledTextError> {
        if links == self.links() {
            return Ok(self.clone());
        }
        if !valid_ranges(self.text(), links.iter().map(|l| (l.start, l.end))) {
            return Err(StyledTextError::InvalidLinkRange);
        }
        let (text, runs, _) = self.shared_parts();
        Ok(Self::from_owned_document(
            text,
            runs,
            links.into(),
            self.shared_paragraphs(),
            self.shared_images(),
            self.shared_anchors(),
        ))
    }

    /// Split a UTF-8 range at each change of style, image or link, including plain
    /// gaps. Offsets refer to the whole string, even for a single visual line.
    /// An invalid range yields no spans.
    pub fn spans(
        &self,
        range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = (std::ops::Range<usize>, TextStyle, Option<&StyledLink>)> + '_ {
        self.borrowed_spans(range)
            .map(|(r, style, link)| (r, style.cloned().unwrap_or_default(), link))
    }

    /// Layout checks can compare marks in place. Gaps have no explicit
    /// style. Spans still split at all image and link boundaries.
    #[doc(hidden)]
    pub fn borrowed_spans(
        &self,
        range: std::ops::Range<usize>,
    ) -> impl Iterator<
        Item = (
            std::ops::Range<usize>,
            Option<&TextStyle>,
            Option<&StyledLink>,
        ),
    > + '_ {
        let mut at = range.start;
        let end = self.text().get(range.clone()).map_or(at, |_| range.end);
        let runs = self.run_view();
        let links = self.links();
        let mut r = runs.partition_end(|end| end <= at);
        let mut l = links.partition_point(|link| link.end <= at);
        let images = self.images_in(range);
        let mut i = 0;
        std::iter::from_fn(move || {
            if at >= end {
                return None;
            }
            let mut to = end;
            let mut style = None;
            let mut target = None;
            if let Some(image) = images.get(i) {
                to = to.min(if image.start == at {
                    image.end()
                } else {
                    image.start
                });
            }
            if let Some(run) = runs.get(r) {
                if run.start > at {
                    to = to.min(run.start);
                } else {
                    style = Some(run.style);
                    to = to.min(run.end);
                }
            }
            if let Some(link) = links.get(l) {
                if link.start > at {
                    to = to.min(link.start);
                } else {
                    target = Some(link);
                    to = to.min(link.end);
                }
            }
            if runs.get(r).is_some_and(|run| run.end == to) {
                r += 1;
            }
            if links.get(l).is_some_and(|link| link.end == to) {
                l += 1;
            }
            if images.get(i).is_some_and(|image| image.end() == to) {
                i += 1;
            }
            let range = at..to;
            at = to;
            Some((range, style, target))
        })
    }

    /// Rewrite link destinations and add links to runs outside explicit links.
    /// Ranges come from the document's validated annotations, in source order.
    pub fn rewrite_links(
        &self,
        destination: impl FnMut(&StyledLink) -> Option<Cow<'static, str>>,
        run_destination: impl FnMut(&StyledRun) -> Option<Cow<'static, str>>,
    ) -> Self {
        self.rewrite_links_from(None, destination, run_destination)
    }

    fn rewrite_links_from(
        &self,
        previous: Option<(&Self, &Self)>,
        mut destination: impl FnMut(&StyledLink) -> Option<Cow<'static, str>>,
        mut run_destination: impl FnMut(&StyledRun) -> Option<Cow<'static, str>>,
    ) -> Self {
        let (runs, explicit, mut links, prefix) = previous
            .and_then(|(source, rewritten)| {
                let (bytes, runs, links) = self.verified_prefix_from(source)?;
                let Storage::Owned(rewritten) = &rewritten.0 else {
                    return None;
                };
                let kept = rewritten.links.partition_point(|link| link.end <= bytes);
                let prefix = VerifiedPrefix {
                    previous: Arc::downgrade(rewritten),
                    bytes,
                    runs,
                    links: kept,
                };
                Some((
                    &self.runs()[runs..],
                    &self.links()[links..],
                    rewritten.links[..kept].to_vec(),
                    Some(prefix),
                ))
            })
            .unwrap_or_else(|| (self.runs(), self.links(), Vec::new(), None));
        let mut remap = |link: &StyledLink| {
            destination(link).map(|href| StyledLink {
                start: link.start,
                end: link.end,
                href,
            })
        };
        let mut explicit = explicit.iter().peekable();
        for run in runs {
            while let Some(link) = explicit.next_if(|link| link.end <= run.start) {
                links.extend(remap(link));
            }
            if explicit.peek().is_none_or(|link| link.start >= run.end)
                && let Some(href) = run_destination(run)
            {
                links.push(StyledLink {
                    start: run.start,
                    end: run.end,
                    href,
                });
            }
        }
        links.extend(explicit.filter_map(remap));
        if links == self.links()
            && prefix.as_ref().is_none_or(|prefix| {
                matches!(&self.0, Storage::Owned(input)
                    if input.prefix.as_ref().is_some_and(|original|
                        original.previous.ptr_eq(&prefix.previous)))
            })
        {
            return self.clone();
        }
        let (text, runs) = match &self.0 {
            Storage::Compiled(doc) => (Arc::from(doc.text), StyleRuns::from(doc.runs)),
            Storage::Owned(document) => (document.text.clone(), document.runs.clone()),
        };
        Self(Storage::Owned(Arc::new(OwnedText {
            text,
            runs,
            links: links.into(),
            paragraphs: self.shared_paragraphs(),
            images: self.shared_images(),
            anchors: self.shared_anchors(),
            prefix,
            cache: TextCache::default(),
        })))
    }

    /// The unchanged text bytes, complete style runs, and complete links
    /// copied from the previous document by a Markdown stream update.
    #[doc(hidden)]
    pub fn verified_prefix_from(&self, previous: &Self) -> Option<(usize, usize, usize)> {
        let (Storage::Owned(current), Storage::Owned(previous)) = (&self.0, &previous.0) else {
            return None;
        };
        let prefix = current.prefix.as_ref()?;
        // The weak reference keeps the identity live without keeping the old
        // document data or a chain of older revisions alive.
        (prefix.previous.as_ptr() == Arc::as_ptr(previous)).then_some((
            prefix.bytes,
            prefix.runs,
            prefix.links,
        ))
    }

    pub fn from_markdown(source: &str) -> Result<Self, StyledTextError> {
        let mut builder = Markdown::default();
        for event in Parser::new_ext(source, Markdown::options()) {
            if matches!(
                event,
                Event::Start(Tag::HtmlBlock) | Event::Html(_) | Event::InlineHtml(_)
            ) {
                return Self::from_markdown_with_inline_images(source, |_| {
                    Err("unresolved image".into())
                })
                .map_err(|_| StyledTextError::Unsupported("unsafe or invalid Markdown fragment"));
            }
            builder.push_event(event)?;
        }
        Ok(builder.finish())
    }
}

/// Reuses rewritten links in verified prefixes of successive documents.
/// The supplied rules must return the same result for the same annotation
/// and its text. If the rules change, start a new rewriter.
pub struct StyledLinkRewriter {
    destination: fn(&StyledLink) -> Option<Cow<'static, str>>,
    run_destination: fn(&StyledText, &StyledRun) -> Option<Cow<'static, str>>,
    previous: Option<(StyledText, StyledText)>,
}

impl StyledLinkRewriter {
    pub fn new(
        destination: fn(&StyledLink) -> Option<Cow<'static, str>>,
        run_destination: fn(&StyledText, &StyledRun) -> Option<Cow<'static, str>>,
    ) -> Self {
        Self {
            destination,
            run_destination,
            previous: None,
        }
    }

    pub fn rewrite(&mut self, document: StyledText) -> StyledText {
        let result = document.rewrite_links_from(
            self.previous
                .as_ref()
                .map(|(source, output)| (source, output)),
            self.destination,
            |run| (self.run_destination)(&document, run),
        );
        self.previous = Some((document, result.clone()));
        result
    }
}

/// Keeps a verified prefix when a Markdown document is updated repeatedly.
#[derive(Default)]
pub struct MarkdownStream {
    sealed_source: String,
    document: StyledText,
    checkpoint: Option<MarkdownCheckpoint>,
}

#[derive(Clone, Copy)]
struct MarkdownCheckpoint {
    source_end: usize,
    text_end: usize,
}

impl MarkdownStream {
    pub fn update(&mut self, source: &str) -> Result<StyledText, StyledTextError> {
        let mut checkpoint = self.checkpoint.filter(|checkpoint| {
            // A BOM at the suffix start would be interpreted as a document BOM.
            source.starts_with(&self.sealed_source)
                && !source[checkpoint.source_end..].starts_with('\u{feff}')
        });
        let mut offset = checkpoint.map_or(0, |prefix| prefix.source_end);
        let mut parser = Parser::new_ext(&source[offset..], Markdown::options());
        // Reference definitions can change earlier links, even across blocks.
        if offset != 0 && parser.reference_definitions().iter().next().is_some() {
            checkpoint = None;
            offset = 0;
            parser = Parser::new_ext(source, Markdown::options());
        }
        let reference_free = parser.reference_definitions().iter().next().is_none();
        let mut builder = checkpoint.map_or_else(Markdown::default, |prefix| {
            Markdown::from_prefix(&self.document, prefix.text_end)
        });
        let previous = checkpoint.and_then(|prefix| {
            let Storage::Owned(document) = &self.document.0 else {
                return None;
            };
            Some((Arc::downgrade(document), prefix.text_end))
        });
        for (event, range) in parser.into_offset_iter() {
            if matches!(
                event,
                Event::Start(Tag::HtmlBlock) | Event::Html(_) | Event::InlineHtml(_)
            ) {
                let value = StyledText::from_markdown(source)?;
                *self = Self::default();
                return Ok(value);
            }
            let paragraph = matches!(event, Event::End(TagEnd::Paragraph));
            builder.push_event(event)?;
            if reference_free
                && paragraph
                && builder.stack.is_empty()
                && !builder.text.is_empty()
                && !builder.text.ends_with(['\r', '\n'])
                && let Some(source_end) = sealed_paragraph_end(source, offset + range.end)
            {
                checkpoint = Some(MarkdownCheckpoint {
                    source_end,
                    text_end: builder.text.len(),
                });
            }
        }
        let document = builder.finish_with_prefix(previous);
        self.sealed_source.truncate(offset);
        if let Some(checkpoint) = checkpoint {
            self.sealed_source
                .push_str(&source[offset..checkpoint.source_end]);
            self.document = document.clone();
        } else {
            self.document = StyledText::default();
        }
        self.checkpoint = checkpoint;
        Ok(document)
    }
}

// OffsetIter puts a paragraph's end at the following line. A complete blank
// line proves that later input cannot extend the paragraph or turn it into a heading.
fn sealed_paragraph_end(source: &str, paragraph_end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    if bytes.get(paragraph_end.checked_sub(1)?) != Some(&b'\n') {
        return None;
    }
    let spaces = bytes[paragraph_end..]
        .iter()
        .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
        .count();
    let blank = paragraph_end + spaces;
    match bytes.get(blank..) {
        Some([b'\n', ..]) => Some(blank + 1),
        Some([b'\r', b'\n', ..]) => Some(blank + 2),
        _ => None,
    }
}

impl Default for StyledText {
    fn default() -> Self {
        static EMPTY: CompiledStyledText = CompiledStyledText::new("", &[], &[], &[], &[]);
        Self::from_compiled(&EMPTY)
    }
}

impl PartialEq for StyledText {
    fn eq(&self, other: &Self) -> bool {
        // Scene snapshots and link targets often clone the immutable storage.
        match (&self.0, &other.0) {
            (Storage::Owned(a), Storage::Owned(b)) if Arc::ptr_eq(a, b) => return true,
            (Storage::Compiled(a), Storage::Compiled(b)) if std::ptr::eq(*a, *b) => return true,
            _ => {}
        }
        self.text() == other.text()
            && self.runs() == other.runs()
            && self.links() == other.links()
            && self.anchors() == other.anchors()
            && self.paragraphs() == other.paragraphs()
            && self.inline_images() == other.inline_images()
    }
}

impl Eq for StyledText {}

/// A fast positive test. A negative result also includes a request for
/// earlier context (e.g. the parity of a run of regional indicators).
pub(super) fn local_boundary(text: &str, offset: usize) -> bool {
    if !text.is_char_boundary(offset) {
        return false;
    }
    if offset == 0 || offset == text.len() {
        return true;
    }
    let bytes = text.as_bytes();
    let (before, after) = (bytes[offset - 1], bytes[offset]);
    // The only joined ASCII pair in the grapheme rules is CRLF.
    if before.is_ascii() && after.is_ascii() {
        return (before, after) != (b'\r', b'\n');
    }
    let context = char::MAX.len_utf8();
    let start = text.floor_char_boundary(offset.saturating_sub(context));
    let end = text.ceil_char_boundary((offset + context).min(text.len()));
    GraphemeCursor::new(offset, text.len(), true).is_boundary(&text[start..end], start) == Ok(true)
}

pub(super) fn valid_ranges(text: &str, ranges: impl Iterator<Item = (usize, usize)>) -> bool {
    let mut boundaries = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .peekable();
    let mut previous_end = 0;
    for (start, end) in ranges {
        if start < previous_end || start >= end || end > text.len() {
            return false;
        }
        for offset in [start, end] {
            if local_boundary(text, offset) {
                continue;
            }
            while boundaries.peek().is_some_and(|&index| index < offset) {
                boundaries.next();
            }
            if boundaries.peek().copied() != Some(offset) {
                return false;
            }
        }
        previous_end = end;
    }
    true
}

#[derive(Default)]
pub(super) struct Markdown {
    text: String,
    runs: Vec<StyledRun>,
    links: Vec<StyledLink>,
    pub(super) anchors: Vec<StyledAnchor>,
    pub(super) paragraph: crate::ParagraphStyle,
    paragraphs: Vec<StyledParagraph>,
    pub(super) active_link: Option<StyledLink>,
    pub(super) style: TextStyle,
    pub(super) stack: Vec<TextStyle>,
    trusted_runs: usize,
    trusted_links: usize,
    pub(super) paragraph_break: bool,
    tables: Vec<super::document::TableBuilder>,
    after_table: bool,
    code_start: Option<(usize, bool)>,
    lists: Vec<ListState>,
}

struct ListState {
    next: Option<u64>,
    first: bool,
    depth: u8,
}

impl Markdown {
    pub(super) fn options() -> Options {
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
    }

    pub(super) fn in_table(&self) -> bool {
        !self.tables.is_empty()
    }
    pub(super) fn in_cell(&self) -> bool {
        self.tables.last().is_some_and(|t| t.in_cell())
    }
    pub(super) fn begin_table(
        &mut self,
        alignments: Vec<pulldown_cmark::Alignment>,
    ) -> Result<(), StyledTextError> {
        if (self.in_table() && !self.in_cell())
            || self.active_link.is_some()
            || !self.lists.is_empty()
            || self.paragraph.heading.is_some()
        {
            return Err(StyledTextError::InvalidTable);
        }
        let table = super::document::TableBuilder::new(self.tables.len(), alignments)?;
        if let Some(parent) = self.tables.last_mut() {
            parent.begin_child(&self.text)?;
        }
        self.tables.push(table);
        self.paragraph_break = false;
        Ok(())
    }
    pub(super) fn set_table_format(
        &mut self,
        format: crate::TableFormat,
    ) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .format = format;
        Ok(())
    }

    pub(super) fn table_row(&mut self, header: bool) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .begin_row(header)
    }
    pub(super) fn end_row(&mut self) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .end_row()
    }
    pub(super) fn table_cell(
        &mut self,
        style: crate::ParagraphStyle,
        header: bool,
        span: (u16, u16),
        format: crate::TableCellFormat,
    ) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .begin_cell(&mut self.text, style, header, span, format)
    }
    pub(super) fn cell_paragraph(
        &mut self,
        style: crate::ParagraphStyle,
    ) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .paragraph(style, &mut self.text)
    }
    pub(super) fn end_cell(&mut self) -> Result<(), StyledTextError> {
        self.tables
            .last_mut()
            .ok_or(StyledTextError::InvalidTable)?
            .end_cell(&self.text)
    }
    pub(super) fn end_table(&mut self) -> Result<(), StyledTextError> {
        let cells = self
            .tables
            .pop()
            .ok_or(StyledTextError::InvalidTable)?
            .finish()?;
        if let Some(parent) = self.tables.last_mut() {
            return parent.end_child(cells, &mut self.text);
        }
        self.paragraphs.extend(cells);
        self.text.push('\n');
        self.paragraph_break = false;
        self.after_table = true;
        Ok(())
    }

    /// Qt represents the table's closing insertion point separately from
    /// the following explicit paragraph. Retain both for clipboard offsets.
    pub(super) fn keep_table_break(&mut self) {
        if let Some(parent) = self.tables.last_mut() {
            parent.keep_child_break();
        }
        self.after_table = false;
    }

    fn from_prefix(document: &StyledText, end: usize) -> Self {
        // Appending the next block inserts a paragraph break. The trusted
        // prefix's graphemes and annotations cannot extend into that block.
        let trusted_runs = document.runs().partition_point(|run| run.end <= end);
        let trusted_links = document.links().partition_point(|link| link.end <= end);
        Self {
            text: document.text()[..end].to_owned(),
            runs: document.runs()[..trusted_runs].to_vec(),
            links: document.links()[..trusted_links].to_vec(),
            paragraphs: document
                .paragraphs()
                .iter()
                .take_while(|p| p.end <= end)
                .copied()
                .collect(),
            trusted_runs,
            trusted_links,
            paragraph_break: true,
            ..Self::default()
        }
    }

    pub(super) fn push_event(&mut self, event: Event<'_>) -> Result<(), StyledTextError> {
        match event {
            Event::Start(tag) => {
                self.stack.push(self.style.clone());
                match tag {
                    Tag::Paragraph => {}
                    Tag::Table(alignments) => self.begin_table(alignments)?,
                    Tag::TableHead => self.table_row(true)?,
                    Tag::TableRow => self.table_row(false)?,
                    Tag::TableCell => {
                        self.table_cell(Default::default(), false, (1, 1), Default::default())?
                    }
                    Tag::Strong => self.style.bold = true,
                    Tag::Heading { level, .. } => {
                        self.paragraph.heading = crate::HeadingLevel::new(level as i64)
                    }
                    Tag::Emphasis => self.style.italic = true,
                    Tag::CodeBlock(kind) => {
                        self.code_start = Some((self.text.len(), self.paragraph.no_wrap));
                        self.paragraph.no_wrap |=
                            matches!(kind, pulldown_cmark::CodeBlockKind::Fenced(_));
                        self.style.markdown_code();
                    }
                    Tag::BlockQuote(_) => self.begin_quote()?,
                    Tag::Strikethrough => self.style.strikethrough = true,
                    Tag::List(start) => self.begin_list(start),
                    Tag::Item => self.begin_item()?,
                    Tag::HtmlBlock => return Err(StyledTextError::Unsupported("HTML")),
                    Tag::Link {
                        link_type,
                        dest_url,
                        ..
                    } => self.begin_link(if link_type == pulldown_cmark::LinkType::Email {
                        format!("mailto:{dest_url}")
                    } else {
                        dest_url.into_string()
                    }),
                    Tag::Image { .. } => return Err(StyledTextError::Unsupported("images")),
                    _ => return Err(StyledTextError::Unsupported("block or inline element")),
                }
            }
            Event::End(tag) => {
                self.style = self.stack.pop().unwrap_or_default();
                match tag {
                    TagEnd::TableCell => self.end_cell()?,
                    TagEnd::TableHead | TagEnd::TableRow => self.end_row()?,
                    TagEnd::Table => self.end_table()?,
                    TagEnd::BlockQuote(_) => {
                        self.paragraph.quote_depth = self.paragraph.quote_depth.saturating_sub(1);
                        self.paragraph_break = true;
                    }
                    TagEnd::CodeBlock => self.end_code_block(),
                    _ => {}
                }
                if matches!(tag, TagEnd::Heading(_)) {
                    self.paragraph.heading = None;
                }
                if matches!(tag, TagEnd::Item) {
                    self.paragraph = crate::ParagraphStyle {
                        quote_depth: self.paragraph.quote_depth,
                        ..Default::default()
                    };
                }
                if tag == TagEnd::Link {
                    self.end_link();
                }
                if matches!(tag, TagEnd::List(_)) {
                    self.lists.pop();
                    self.paragraph_break = true;
                }
                if matches!(
                    tag,
                    TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock
                ) {
                    self.paragraph_break = true;
                }
            }
            Event::Rule => self.thematic_break()?,
            Event::TaskListMarker(checked) => self.set_task(checked)?,
            Event::Text(text) => self.append(&text, self.style.clone()),
            Event::Code(text) => {
                let mut style = self.style.clone();
                style.markdown_code();
                self.append(&text, style);
            }
            Event::SoftBreak => self.append(" ", self.style.clone()),
            Event::HardBreak => self.append("\n", self.style.clone()),
            Event::Html(_) | Event::InlineHtml(_) => {
                return Err(StyledTextError::Unsupported("HTML"));
            }
            _ => return Err(StyledTextError::Unsupported("inline element")),
        }
        Ok(())
    }

    pub(super) fn begin_quote(&mut self) -> Result<(), StyledTextError> {
        if self.paragraph.quote_depth >= crate::ParagraphStyle::MAX_QUOTE_DEPTH {
            return Err(StyledTextError::Unsupported("quote nesting limit exceeded"));
        }
        self.paragraph.quote_depth += 1;
        self.paragraph_break = true;
        Ok(())
    }

    pub(super) fn thematic_break(&mut self) -> Result<(), StyledTextError> {
        self.rule(Default::default())
    }
    pub(super) fn rule(&mut self, width: crate::TableWidth) -> Result<(), StyledTextError> {
        if self.in_table() || self.active_link.is_some() {
            return Err(StyledTextError::Unsupported("rule inside a cell or link"));
        }
        let previous = self.paragraph;
        self.compact_paragraph(
            crate::ParagraphStyle {
                quote_depth: previous.quote_depth,
                rule: true,
                rule_width: width,
                ..Default::default()
            },
            !self.is_empty(),
        );
        self.paragraph = previous;
        self.paragraph_break = true;
        Ok(())
    }

    fn end_code_block(&mut self) {
        // The parser includes the LF before the closing fence. It is a
        // delimiter, unlike any earlier blank lines authored inside the block.
        let Some((start, no_wrap)) = self.code_start.take() else {
            return;
        };
        self.paragraph.no_wrap = no_wrap;
        if self.text.len() > start && self.text.ends_with('\n') {
            self.text.pop();
            let end = self.text.len();
            if self.paragraphs.last().is_some_and(|p| p.start > end) {
                self.paragraphs.pop();
            }
            if let Some(run) = self.runs.last_mut().filter(|r| r.end > end) {
                run.end = end;
                if run.start >= end {
                    self.runs.pop();
                }
            }
        }
    }

    fn begin_list(&mut self, start: Option<u64>) {
        if self.lists.is_empty() {
            self.paragraph_break = true;
        }
        let depth = self
            .lists
            .last()
            .map_or(1, |list| list.depth.saturating_add(1));
        self.lists.push(ListState {
            next: start,
            first: true,
            depth,
        });
    }

    pub(super) fn set_list_depth(&mut self, depth: u8) {
        if let Some(list) = self.lists.last_mut() {
            list.depth = depth;
        }
    }

    pub(super) fn update_current_paragraph(&mut self, style: crate::ParagraphStyle) {
        self.paragraph = style;
        if let Some(table) = self.tables.last_mut() {
            table.update(style);
        } else if let Some(last) = self.paragraphs.last_mut() {
            last.style = style;
        }
    }
    pub(super) fn set_task(&mut self, checked: bool) -> Result<(), StyledTextError> {
        let Some(item) = self.paragraph.list.as_mut() else {
            return Err(StyledTextError::Unsupported("task outside a list"));
        };
        item.kind = crate::ListKind::Task { checked };
        self.paragraph.list_style = Default::default();
        self.update_current_paragraph(self.paragraph);
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.paragraphs.is_empty()
    }

    pub(super) fn content(&self) -> &str {
        &self.text
    }

    /// Complete an outer list or preformatted block without changing the
    /// text or assigning margins to every line of a long block.
    pub(super) fn outer_margin(&mut self, at: usize, before: bool, amount: crate::ParagraphSpace) {
        if amount == crate::ParagraphSpace::default() {
            return;
        }
        let style = if let Some(table) = self.tables.last_mut() {
            let Some(style) = table.style_at_mut(at) else {
                return;
            };
            style
        } else {
            let Some(rest) = self.text.get(at..) else {
                return;
            };
            match self.paragraphs.binary_search_by_key(&at, |p| p.start) {
                Ok(i) => &mut self.paragraphs[i].style,
                Err(i) => {
                    if rest.is_empty() || (at > 0 && !self.text[..at].ends_with(['\r', '\n'])) {
                        return;
                    }
                    let end = at + rest.find(['\r', '\n']).unwrap_or(rest.len());
                    self.paragraphs.insert(
                        i,
                        StyledParagraph {
                            start: at,
                            end,
                            style: Default::default(),
                        },
                    );
                    &mut self.paragraphs[i].style
                }
            }
        };
        if before {
            style.space_before = style.space_before.max(amount);
        } else {
            style.space_after = style.space_after.max(amount);
        }
    }

    pub(super) fn append_object(&mut self) -> usize {
        self.append(crate::INLINE_OBJECT, self.style.clone());
        self.text.len() - crate::INLINE_OBJECT.len()
    }

    fn begin_item(&mut self) -> Result<(), StyledTextError> {
        let Some(list) = self.lists.last_mut() else {
            return Err(StyledTextError::Unsupported("item outside a list"));
        };
        if !(1..=crate::ListItem::MAX_DEPTH).contains(&list.depth) {
            return Err(StyledTextError::Unsupported("list nesting limit exceeded"));
        }
        let kind =
            match list.next {
                None => crate::ListKind::Bullet,
                Some(n) => crate::ListKind::Numbered {
                    start: if list.first {
                        Some(u32::try_from(n).map_err(|_| {
                            StyledTextError::Unsupported("list number out of range")
                        })?)
                    } else {
                        None
                    },
                },
            };
        list.first = false;
        let item = crate::ListItem {
            kind,
            depth: list.depth,
        };
        let style = crate::ParagraphStyle {
            list: Some(item),
            quote_depth: self.paragraph.quote_depth,
            ..Default::default()
        };
        if self.in_cell() {
            self.cell_paragraph(style)?;
            self.paragraph = style;
            self.paragraph_break = false;
        } else {
            self.compact_paragraph(style, !self.is_empty());
        }
        Ok(())
    }

    pub(super) fn begin_link(&mut self, href: String) {
        self.active_link = Some(StyledLink {
            start: 0,
            end: 0,
            href: Cow::Owned(href),
        });
    }

    pub(super) fn end_link(&mut self) {
        if let Some(link) = self.active_link.take().filter(|link| link.start < link.end) {
            self.links.push(link);
        }
    }

    /// A compact HTML paragraph has precisely one separator. Empty lines
    /// can carry alignment even if they have no text or style runs.
    pub(super) fn compact_paragraph(&mut self, style: crate::ParagraphStyle, separator: bool) {
        self.paragraph_break = false;
        if separator && !self.after_table {
            self.text.push('\n');
        }
        self.after_table = false;
        self.paragraph = style;
        self.record_paragraph(self.text.len(), self.text.len());
    }

    fn record_paragraph(&mut self, start: usize, end: usize) {
        if self.paragraph == crate::ParagraphStyle::default() {
            return;
        }
        if let Some(last) = self.paragraphs.last_mut().filter(|p| p.end == start) {
            last.end = end;
        } else {
            self.paragraphs.push(StyledParagraph {
                start,
                end,
                style: self.paragraph,
            });
        }
    }

    pub(super) fn append(&mut self, text: &str, style: TextStyle) {
        self.append_inner(text, style, self.code_start.is_some());
    }

    pub(super) fn append_preformatted(&mut self, text: &str, style: TextStyle) {
        self.append_inner(text, style, true);
    }

    fn append_inner(&mut self, text: &str, style: TextStyle, separate_lines: bool) {
        if text.is_empty() {
            return;
        }
        // A block boundary is one editable separator. Paragraph spacing
        // belongs to layout, not to empty paragraphs inserted into the text.
        if std::mem::take(&mut self.paragraph_break)
            && !self.is_empty()
            && !self.after_table
            && !self.in_table()
        {
            self.text.push('\n');
        }
        self.after_table = false;
        let start = self.text.len();
        self.text.push_str(text);
        if !self.in_table() && self.paragraph != crate::ParagraphStyle::default() {
            for line in super::document::paragraph_ranges(text) {
                self.record_paragraph(start + line.start, start + line.end);
            }
        }
        if let Some(link) = &mut self.active_link {
            if link.start == link.end {
                link.start = start;
            }
            link.end = self.text.len();
        }
        if separate_lines && text.contains(['\r', '\n']) {
            // Match the block editor: marks belong to the code on each
            // line, never to the delimiters separating editable paragraphs.
            for range in super::document::paragraph_ranges(text) {
                if !range.is_empty() {
                    push_run(
                        &mut self.runs,
                        start + range.start,
                        start + range.end,
                        style.clone(),
                    );
                }
            }
        } else {
            push_run(&mut self.runs, start, self.text.len(), style);
        }
    }

    fn finish(self) -> StyledText {
        self.finish_with_prefix(None)
    }

    pub(super) fn has_inline_text(&self) -> bool {
        !self.paragraph_break
            && !self.text.is_empty()
            && !self.text.ends_with(['\n', '\u{2029}', '\u{2028}'])
    }

    /// Finish the text before an image while retaining open emphasis and
    /// list state. This is used only by the non-streaming document importer.
    pub(super) fn take_text(&mut self) -> Option<StyledText> {
        self.paragraph_break = false;
        if self.text.is_empty() && self.paragraphs.is_empty() && self.anchors.is_empty() {
            return None;
        }
        Some(
            Self {
                text: std::mem::take(&mut self.text),
                runs: std::mem::take(&mut self.runs),
                links: std::mem::take(&mut self.links),
                anchors: std::mem::take(&mut self.anchors),
                paragraphs: std::mem::take(&mut self.paragraphs),
                ..Self::default()
            }
            .finish(),
        )
    }

    fn finish_with_prefix(self, previous: Option<(Weak<OwnedText>, usize)>) -> StyledText {
        // The builder emits ordered, nonoverlapping ranges. Keep those ranges
        // if every endpoint is already a grapheme boundary. A single UTF-8
        // scalar on each side is sufficient for common boundaries. If the
        // cursor needs more context, segment the document once below.
        let boundary = |offset| local_boundary(&self.text, offset);
        let preserve_ranges = self.runs[self.trusted_runs..]
            .iter()
            .all(|run| boundary(run.start) && boundary(run.end))
            && self.links[self.trusted_links..]
                .iter()
                .all(|link| boundary(link.start) && boundary(link.end));
        let prefix = previous
            .filter(|_| preserve_ranges)
            .map(|(previous, bytes)| VerifiedPrefix {
                previous,
                bytes,
                runs: self.trusted_runs,
                links: self.trusted_links,
            });
        let (runs, links) = if preserve_ranges {
            (self.runs, self.links)
        } else {
            self.normalize_ranges()
        };
        let mut anchors = self.anchors;
        if !anchors.is_empty() {
            // A raw tag can separate a combining sequence. Snap markers
            // forward as a group, with one linear pass over grapheme stops.
            let mut boundaries = self
                .text
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .peekable();
            for anchor in &mut anchors {
                while boundaries.peek().is_some_and(|at| *at < anchor.start) {
                    boundaries.next();
                }
                anchor.start = boundaries.peek().copied().unwrap_or(self.text.len());
            }
        }
        StyledText(Storage::Owned(Arc::new(OwnedText {
            anchors: anchors.into(),
            text: self.text.into(),
            runs: runs.into(),
            links: links.into(),
            paragraphs: self.paragraphs.into(),
            images: Arc::default(),
            prefix,
            cache: TextCache::default(),
        })))
    }

    fn normalize_ranges(&self) -> (Vec<StyledRun>, Vec<StyledLink>) {
        // Markdown delimiters can fall between the code points of one grapheme.
        // The base code point's style applies to the entire grapheme in that case.
        let mut runs = Vec::new();
        let mut links = self.links.iter().peekable();
        let mut normalized_links: Vec<StyledLink> = Vec::new();
        let mut last_link_start = None;
        let mut index = 0;
        for (start, grapheme) in self.text.grapheme_indices(true) {
            while self.runs.get(index).is_some_and(|run| run.end <= start) {
                index += 1;
            }
            while links.peek().is_some_and(|link| link.end <= start) {
                links.next();
            }
            if let Some(link) = links.peek().filter(|link| link.start <= start) {
                let end = start + grapheme.len();
                if last_link_start == Some(link.start)
                    && let Some(previous) = normalized_links.last_mut()
                {
                    previous.end = end;
                } else {
                    normalized_links.push(StyledLink {
                        start,
                        end,
                        href: link.href.clone(),
                    });
                    last_link_start = Some(link.start);
                }
            }
            if let Some(run) = self.runs.get(index).filter(|run| run.start <= start) {
                push_run(&mut runs, start, start + grapheme.len(), run.style.clone());
            }
        }
        (runs, normalized_links)
    }
}

fn push_run(runs: &mut Vec<StyledRun>, start: usize, end: usize, style: TextStyle) {
    if style == TextStyle::default() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.end == start
        && last.style == style
    {
        last.end = end;
    } else {
        runs.push(StyledRun { start, end, style });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_verified_prefix(previous: &StyledText, next: &StyledText) {
        if let Some((bytes, runs, links)) = next.verified_prefix_from(previous) {
            assert_eq!(next.text()[..bytes], previous.text()[..bytes]);
            assert_eq!(next.runs()[..runs], previous.runs()[..runs]);
            assert_eq!(next.links()[..links], previous.links()[..links]);
        }
    }

    #[test]
    fn streaming_markdown_keeps_a_verified_prefix() {
        let mut stream = MarkdownStream::default();
        let first = "**a**&#769; [link](#ref)\n\n";
        let previous = stream.update(first).unwrap();
        let independent = StyledText::from_markdown(first).unwrap();
        assert_eq!(previous, independent);
        assert_eq!(stream.sealed_source, first);
        let source = format!("{first}**تحديث** [خيار](#next)\n\nnew tail");
        let next = stream.update(&source).unwrap();
        assert_eq!(next, StyledText::from_markdown(&source).unwrap());
        assert_eq!(
            next.verified_prefix_from(&previous),
            Some((
                previous.text().len(),
                previous.runs().len(),
                previous.links().len()
            ))
        );
        check_verified_prefix(&previous, &next);
        assert!(next.verified_prefix_from(&independent).is_none());
        assert!(stream.sealed_source.ends_with("](#next)\n\n"));
        let edited = source.replace("link", "updated link");
        let reparsed = stream.update(&edited).unwrap();
        assert_eq!(reparsed, StyledText::from_markdown(&edited).unwrap());
        assert!(reparsed.verified_prefix_from(&next).is_none());

        let mut stream = MarkdownStream::default();
        let previous = stream.update(first).unwrap();
        let source = format!("{first}**b**&#769;");
        let normalized = stream.update(&source).unwrap();
        assert_eq!(normalized, StyledText::from_markdown(&source).unwrap());
        assert!(normalized.verified_prefix_from(&previous).is_none());
    }

    #[test]
    fn streamed_prefixes_equal_complete_markdown_with_context_changes() {
        for source in [
            "前文 **你好** `code`\n\n尾部 [港](file.rs:8)\n\n🇩🇪🇨[🇦](#flag) [🧑](#dev)&#8205;💻",
            "[forward][key]\n\ncontinue\n\n[key]: /later\n\n[key]",
            "> quoted \n> a block\n\nlead\n\n```rs\nlet a = [1; 4];\n\n```\n\ntail",
            "one\r\n  \r\n**two**\r\n\r\nlast",
            "begin\n\n\u{feff}following file `t.rs`\n\nend",
            "before\n\nx&#10;&#10;\n\n**a**&#769;\n\nplain\n---",
            "safe\n\n<p>unsupported</p>\n\nafter",
            "- list item\n\n- more\n\nparagraph\n\n    indented code",
        ] {
            let mut stream = MarkdownStream::default();
            let ends = || source.char_indices().map(|(offset, _)| offset);
            let mut previous = StyledText::default();
            for end in ends().chain([source.len()]).chain(ends().rev()) {
                let prefix = &source[..end];
                let next = stream.update(prefix);
                assert_eq!(next, StyledText::from_markdown(prefix), "{prefix:?}");
                if let Ok(next) = next {
                    check_verified_prefix(&previous, &next);
                    previous = next;
                }
            }
        }
    }

    #[test]
    fn structured_lists_compiled_values_share_the_index_until_an_edit() {
        const fn item(start: usize, end: usize, number: Option<u32>) -> StyledParagraph {
            StyledParagraph {
                start,
                end,
                style: crate::ParagraphStyle {
                    alignment: None,
                    direction: None,
                    heading: None,
                    list_style: crate::ListStyle::Default,
                    rule_width: crate::TableWidth::Auto,
                    no_wrap: false,
                    page_breaks: crate::PageBreaks {
                        before: false,
                        after: false,
                    },
                    cell: None,
                    list: Some(crate::ListItem::new(crate::ListKind::Numbered {
                        start: number,
                    })),
                    space_before: crate::ParagraphSpace::from_units(0),
                    space_after: crate::ParagraphSpace::from_units(0),
                    margin_left: crate::ParagraphSpace::from_units(0),
                    margin_right: crate::ParagraphSpace::from_units(0),
                    first_line_indent: crate::TextDistance::from_units(0),
                    line_height: crate::ParagraphLineHeight::Natural,
                    background: None,
                    quote_depth: 0,
                    rule: false,
                },
            }
        }
        static DATA: CompiledStyledText = CompiledStyledText::new(
            "North\nEast\nSouth",
            &[],
            &[],
            &[item(0, 5, Some(8)), item(6, 10, None), item(11, 16, None)],
            &[StyledAnchor {
                start: 6,
                name: Cow::Borrowed("east"),
            }],
        );
        let a = StyledText::from_compiled(&DATA);
        let b = a.clone();
        assert_eq!(a.list_marker_at(11), Some(crate::ListMarker::Numbered(10)));
        let index = a.cache().numbers.get().unwrap();
        assert!(std::ptr::eq(index, b.cache().numbers.get().unwrap()));
        let edited = b.with_typed_text(5..5, "\nNew", None).unwrap();
        assert_eq!(
            edited.list_marker_at(15),
            Some(crate::ListMarker::Numbered(11))
        );
        assert_eq!(a.list_marker_at(11), Some(crate::ListMarker::Numbered(10)));
        assert_eq!(edited.anchor_position("east"), Some(10));
        assert_ne!(edited, b);
        assert_eq!(a, b);
    }

    #[test]
    fn markdown_lists_keep_order_indentation_and_inline_styles() {
        let text = StyledText::from_markdown(
            "计划\n\n3. **构建**示例\n   - 运行测试\n4. 检查输出\n\n完成后记录结果",
        )
        .unwrap();
        use crate::ListMarker;
        assert!(
            text.text()
                .contains("构建示例\n运行测试\n检查输出\n完成后记录结果")
        );
        for (content, marker, depth) in [
            ("构建示例", ListMarker::Numbered(3), 1),
            ("运行测试", ListMarker::Bullet, 2),
            ("检查输出", ListMarker::Numbered(4), 1),
        ] {
            let offset = text.text().find(content).unwrap();
            assert_eq!(text.list_marker_at(offset), Some(marker));
            assert_eq!(text.paragraph_style_at(offset).list.unwrap().depth, depth);
        }
        assert!(
            text.runs()
                .iter()
                .any(|run| run.style.bold && &text.text()[run.start..run.end] == "构建")
        );
    }

    #[test]
    fn markdown_merges_nested_styles_and_preserves_paragraphs() {
        let text = StyledText::from_markdown("**粗体 *italic***\n\n`code` ~~old~~").unwrap();
        assert_eq!(text.text(), "粗体 italic\ncode old");
        let runs = text.runs();
        assert_eq!(runs.len(), 4);
        let value = |run: &StyledRun| &text.text()[run.start..run.end];
        assert_eq!(value(&runs[0]), "粗体 ");
        assert!(runs[0].style.bold && !runs[0].style.italic);
        assert_eq!(value(&runs[1]), "italic");
        assert!(runs[1].style.bold && runs[1].style.italic);
        assert_eq!(value(&runs[2]), "code");
        assert!(runs[2].style.monospace);
        assert_eq!(value(&runs[3]), "old");
        assert!(runs[3].style.strikethrough);
    }

    #[test]
    fn typing_in_gaps_defers_run_offsets_without_changing_retained_snapshots() {
        let initial = StyledText::from_html(
            "<p>01234<b>North</b>56789<i>East</i>abcde<a href='#x'>link</a></p>",
        )
        .unwrap();
        let mut saved = Vec::new();
        let mut current = initial.clone();
        for (marker, change) in [
            ("6", "abc"),
            ("6", "def"),
            ("1", "Q"),
            ("1", "xx"),
            ("6", "Y"),
        ] {
            let at = current.text().find(marker).unwrap() + 1;
            let next = current.with_typed_text(at..at, change, None).unwrap();
            let mut expected_runs = current.runs().to_vec();
            let first = expected_runs.partition_point(|run| run.end < at);
            for run in &mut expected_runs[first..] {
                run.start += change.len();
                run.end += change.len();
            }
            let mut expected_links = current.links().to_vec();
            for link in &mut expected_links {
                link.start += change.len();
                link.end += change.len();
            }
            let mut text = current.text().to_owned();
            text.insert_str(at, change);
            let expected = StyledText::from_parts(text, expected_runs, expected_links)
                .unwrap()
                .with_paragraphs(next.paragraphs().to_vec())
                .unwrap();
            assert_eq!(next.run_count(), expected.runs().len());
            for begin in 0..=next.text().len() {
                let end = (begin + 6).min(next.text().len());
                assert!(
                    next.styles_in(begin..end)
                        .eq(expected.styles_in(begin..end))
                );
                assert!(next.spans(begin..end).eq(expected.spans(begin..end)));
            }
            assert_eq!(next, next.clone());
            let Storage::Owned(owned) = &next.0 else {
                unreachable!()
            };
            assert!(owned.runs.deferred());
            saved.push((next.clone(), expected));
            current = next;
        }
        for (actual, expected) in saved.into_iter().rev() {
            assert_eq!(actual.to_html(), expected.to_html());
            assert_eq!(actual, expected);
            assert!(std::ptr::eq(actual.runs(), actual.clone().runs()));
        }
        assert_eq!(initial.text(), "01234North56789Eastabcdelink");
    }

    #[test]
    fn repeated_gap_shifts_compose_cancel_and_expire_before_a_different_edit() {
        let start = StyledText::from_html("ab cd<b>é</b>ef gh<i>好</i>").unwrap();
        let one = start.with_typed_text(2..2, "x", None).unwrap();
        let two = one.with_typed_text(3..3, "yz", None).unwrap();
        assert_eq!(two.shifted_runs_from(&one), Some(0));
        assert_eq!(two.shifted_runs_from(&start), Some(0));
        assert_eq!(start.shifted_runs_from(&two), Some(0));
        let shorter = two.with_typed_text(1..5, "", None).unwrap();
        assert_eq!(shorter.shifted_runs_from(&start), Some(0));
        assert_eq!(shorter.runs()[0].start, start.runs()[0].start - 1);
        let restored = two.with_typed_text(2..5, "", None).unwrap();
        assert!(std::ptr::eq(restored.runs(), start.runs()));
        assert_eq!(restored, start);
        let at = two.text().find("ef").unwrap() + 1;
        let different = two.with_typed_text(at..at, "q", None).unwrap();
        assert_eq!(different.shifted_runs_from(&two), None);
        assert_eq!(different.runs()[0], two.runs()[0]);
        assert_eq!(different.runs()[1].start, two.runs()[1].start + 1);
        let inside = different.text().find('é').unwrap();
        let formatted = different
            .with_typed_text(inside..inside + "é".len(), "Z", None)
            .unwrap();
        assert_eq!(formatted.shifted_runs_from(&different), None);
        assert!(formatted.runs()[0].style.bold);
        assert_eq!(
            &formatted.text()[formatted.runs()[0].start..formatted.runs()[0].end],
            "Z"
        );
        assert_eq!(
            StyledText::from_html(&formatted.to_html()).unwrap(),
            formatted
        );
    }

    #[test]
    fn plain_splices_keep_only_flags_that_describe_unchanged_annotations() {
        let note = StyledText::from_html(
            "left text <span style='background-color:#ffeeaa;font-size:24px'>end</span>",
        )
        .unwrap();
        assert!(note.has_highlights() && note.has_typography());
        let one = note.with_typed_text(2..2, "x", None).unwrap();
        let two = one.with_typed_text(3..4, "", None).unwrap();
        assert_eq!(two.cache().highlighted.get(), Some(&true));
        assert_eq!(two.cache().typography.get(), Some(&true));
        let tail = two.text().find("end").unwrap();
        let plain = two
            .with_typed_text(tail..two.text().len(), "", None)
            .unwrap();
        assert!(!plain.has_highlights() && !plain.has_typography());
        assert_eq!(note.text(), "left text end");
    }

    #[test]
    fn markdown_link_ranges_keep_graphemes_and_distinguish_adjacent_anchors() {
        let text = StyledText::from_markdown("[a](#first)&#769;[**b**](#first)").unwrap();
        assert_eq!(text.text(), "a\u{301}b");
        assert_eq!(
            text.links(),
            &[
                StyledLink {
                    start: 0,
                    end: 3,
                    href: "#first".into()
                },
                StyledLink {
                    start: 3,
                    end: 4,
                    href: "#first".into()
                },
            ]
        );
        assert!(text.runs()[0].style.bold);
        assert_eq!(
            StyledText::from_parts(
                text.text(),
                vec![],
                vec![StyledLink {
                    start: 0,
                    end: 1,
                    href: "#invalid".into()
                },]
            )
            .unwrap_err(),
            StyledTextError::InvalidLinkRange,
        );
    }

    #[test]
    fn inline_styles_cannot_split_a_grapheme() {
        let plain = "a\u{301}🧑‍💻";
        let style = TextStyle {
            bold: true,
            ..Default::default()
        };
        let invalid = StyledRun {
            start: 0,
            end: 1,
            style,
        };
        assert_eq!(
            StyledText::from_runs(plain, vec![invalid.clone()]).unwrap_err(),
            StyledTextError::InvalidRange
        );
        let text = StyledText::from_markdown("**a**&#769;🧑‍💻").unwrap();
        assert_eq!(text.text(), plain);
        assert_eq!(
            text.runs(),
            &[StyledRun {
                end: "a\u{301}".len(),
                ..invalid
            }]
        );
    }

    #[test]
    fn markdown_link_boundaries_preserve_flags_and_joined_emoji() {
        let document = StyledText::from_markdown("🇩🇪🇨[🇦](#flag) [🧑](#dev)&#8205;💻").unwrap();
        assert_eq!(document.text(), "🇩🇪🇨🇦 🧑‍💻");
        let [link] = document.links() else {
            panic!("link inside a flag must be dropped and the emoji link kept");
        };
        assert_eq!(&document.text()[link.start..link.end], "🧑‍💻");
        assert_eq!(link.href, "#dev");
    }

    #[test]
    fn rewriting_links_shares_document_data_and_preserves_graphemes() {
        let original = StyledText::from_markdown("**a**&#769; [b](#old)").unwrap();
        let linked = original.rewrite_links(|_| None, |_| Some("#new".into()));
        assert!(std::ptr::eq(original.text(), linked.text()));
        assert!(std::ptr::eq(original.runs(), linked.runs()));
        assert_eq!(linked.links()[0].end, "a\u{301}".len());
        assert_eq!(linked.links()[0].href, "#new");
        assert_eq!(original.links()[0].href, "#old");
    }
}
