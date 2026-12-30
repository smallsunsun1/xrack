//! Paragraph properties are sparse and independent of character styles.
//! Offsets exclude the line terminator, including for empty paragraphs.
use super::{DocumentBlockKind, DocumentError, RichDocument, StyledRun, StyledText};
use crate::{InlineFontSize, TextHorizontalAlignment};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum HeadingLevel {
    H1 = 1,
    H2,
    H3,
    H4,
    H5,
    H6,
}

impl HeadingLevel {
    pub fn new(level: i64) -> Option<Self> {
        Some(match level {
            1 => Self::H1,
            2 => Self::H2,
            3 => Self::H3,
            4 => Self::H4,
            5 => Self::H5,
            6 => Self::H6,
            _ => return None,
        })
    }
    pub fn number(self) -> u8 {
        self as u8
    }
    pub fn scale(self) -> f32 {
        match self {
            Self::H1 => 2.,
            Self::H2 => 1.5,
            Self::H3 => 1.17,
            Self::H4 => 1.,
            Self::H5 => 0.83,
            Self::H6 => 0.67,
        }
    }
}

/// A nonnegative paragraph margin in logical pixels, stored in 1/64 px units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParagraphSpace(u16);

impl ParagraphSpace {
    pub fn from_pixels(pixels: f64) -> Option<Self> {
        (0.0..=512.0)
            .contains(&pixels)
            .then(|| Self((pixels * 64.).round() as u16))
    }
    pub fn pixels(self) -> f32 {
        f32::from(self.0) / 64.
    }
    #[doc(hidden)]
    pub fn units(self) -> u16 {
        self.0
    }
    #[doc(hidden)]
    pub const fn from_units(units: u16) -> Self {
        if units <= 512 * 64 {
            Self(units)
        } else {
            Self(0)
        }
    }
}

/// Signed lengths for hanging indents and spacing, quantized like font sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextDistance(i32);

impl TextDistance {
    pub fn from_pixels(value: f64) -> Option<Self> {
        (-512.0..=512.0)
            .contains(&value)
            .then(|| Self((value * 64.).round() as i32))
    }

    pub fn pixels(self) -> f32 {
        self.0 as f32 / 64.
    }

    #[doc(hidden)]
    pub const fn units(self) -> i32 {
        self.0
    }
    #[doc(hidden)]
    pub const fn from_units(units: i32) -> Self {
        if units >= -32768 && units <= 32768 {
            Self(units)
        } else {
            Self(0)
        }
    }
}

/// One thousand units per natural line height.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineScale(u16);

impl LineScale {
    pub fn new(factor: f64) -> Option<Self> {
        (0.1..=10.)
            .contains(&factor)
            .then(|| Self((factor * 1000.).round() as u16))
    }
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 1000.
    }
    #[doc(hidden)]
    pub const fn units(self) -> u16 {
        self.0
    }
    #[doc(hidden)]
    pub const fn from_units(units: u16) -> Self {
        if units >= 100 && units <= 10000 {
            Self(units)
        } else {
            Self(1000)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParagraphLineHeight {
    #[default]
    Natural,
    Multiple(LineScale),
    Fixed(InlineFontSize),
}

impl ParagraphLineHeight {
    pub fn resolve(self, natural: f32) -> f32 {
        match self {
            Self::Natural => natural,
            Self::Multiple(scale) => natural * scale.factor(),
            Self::Fixed(size) => size.pixels(),
        }
        .max(1.)
    }
}

/// Physical side occupied by an image or table outside the inline flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatSide {
    Left,
    Right,
}

impl FloatSide {
    pub const fn css(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Pagination instructions survive interchange. A continuous viewport
/// does not introduce artificial gaps at a requested page boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageBreaks {
    pub before: bool,
    pub after: bool,
}

/// None inherits the control's alignment or the ordinary body font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParagraphStyle {
    pub alignment: Option<TextHorizontalAlignment>,
    /// An explicit Unicode paragraph base direction. None uses the text.
    pub direction: Option<crate::LayoutDirection>,
    pub heading: Option<HeadingLevel>,
    pub list: Option<super::ListItem>,
    pub list_style: super::ListStyle,
    pub cell: Option<super::TableCell>,
    pub space_before: ParagraphSpace,
    pub space_after: ParagraphSpace,
    pub margin_left: ParagraphSpace,
    pub margin_right: ParagraphSpace,
    pub first_line_indent: TextDistance,
    pub line_height: ParagraphLineHeight,
    /// Suppress soft breaks. Hard line separators still start a line.
    pub no_wrap: bool,
    pub page_breaks: PageBreaks,
    pub background: Option<crate::Color>,
    pub quote_depth: u8,
    /// Thematic break on an empty paragraph. Typing into it creates body text.
    pub rule: bool,
    pub rule_width: super::TableWidth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyledParagraph {
    pub start: usize,
    pub end: usize,
    pub style: ParagraphStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphFormat {
    Alignment(Option<TextHorizontalAlignment>),
    Direction(Option<crate::LayoutDirection>),
    SpaceBefore(ParagraphSpace),
    SpaceAfter(ParagraphSpace),
    MarginLeft(ParagraphSpace),
    MarginRight(ParagraphSpace),
    FirstLineIndent(TextDistance),
    LineHeight(ParagraphLineHeight),
    NoWrap(bool),
    PageBreaks(PageBreaks),
    Background(Option<crate::Color>),
    QuoteDepth(u8),
    Heading(Option<HeadingLevel>),
    List(Option<super::ListItem>),
    IndentList,
    OutdentList,
    ToggleTask,
}

impl ParagraphFormat {
    fn following(self) -> Self {
        if let Self::List(Some(item)) = self {
            Self::List(Some(item.continuation()))
        } else {
            self
        }
    }
}

impl ParagraphStyle {
    pub const MAX_QUOTE_DEPTH: u8 = 8;

    #[doc(hidden)]
    pub fn resolve_direction(
        text: &str,
        offset: usize,
        fallback: crate::LayoutDirection,
    ) -> crate::LayoutDirection {
        let caret = text.floor_char_boundary(offset.min(text.len()));
        let start = text[..caret]
            .rmatch_indices(['\r', '\n', '\u{2029}'])
            .next()
            .map_or(0, |(i, s)| i + s.len());
        let end = text[caret..]
            .find(['\r', '\n', '\u{2029}'])
            .map_or(text.len(), |i| caret + i);
        match unicode_bidi::get_base_direction(&text[start..end]) {
            unicode_bidi::Direction::Ltr => crate::LayoutDirection::LeftToRight,
            unicode_bidi::Direction::Rtl => crate::LayoutDirection::RightToLeft,
            unicode_bidi::Direction::Mixed => fallback,
        }
    }

    pub fn changed(mut self, format: ParagraphFormat) -> Self {
        match format {
            ParagraphFormat::Alignment(value) => self.alignment = value,
            ParagraphFormat::Direction(value) => self.direction = value,
            ParagraphFormat::SpaceBefore(value) => self.space_before = value,
            ParagraphFormat::SpaceAfter(value) => self.space_after = value,
            ParagraphFormat::MarginLeft(value) => self.margin_left = value,
            ParagraphFormat::MarginRight(value) => self.margin_right = value,
            ParagraphFormat::FirstLineIndent(value) => self.first_line_indent = value,
            ParagraphFormat::LineHeight(value) => self.line_height = value,
            ParagraphFormat::NoWrap(value) => self.no_wrap = value,
            ParagraphFormat::PageBreaks(value) => self.page_breaks = value,
            ParagraphFormat::Background(value) => self.background = value,
            ParagraphFormat::QuoteDepth(value) => {
                self.quote_depth = value.min(Self::MAX_QUOTE_DEPTH)
            }
            ParagraphFormat::Heading(value) => {
                self.heading = value;
                self.rule &= value.is_none();
                if value.is_some() {
                    self.list = None;
                }
            }
            ParagraphFormat::List(value) => {
                self.list = value;
                self.list_style = Default::default();
                self.rule &= value.is_none();
                if value.is_some() {
                    self.heading = None;
                }
            }
            ParagraphFormat::IndentList => {
                if let Some(item) = &mut self.list {
                    item.depth = item.depth.saturating_add(1).min(super::ListItem::MAX_DEPTH);
                }
            }
            ParagraphFormat::OutdentList => {
                if let Some(item) = &mut self.list {
                    if item.depth <= 1 {
                        self.list = None;
                    } else {
                        item.depth -= 1;
                    }
                }
            }
            ParagraphFormat::ToggleTask => {
                if let Some(super::ListItem {
                    kind: super::ListKind::Task { checked },
                    ..
                }) = &mut self.list
                {
                    *checked = !*checked;
                }
            }
        }
        if self.list.is_none() {
            self.list_style = Default::default();
        }
        if !self.rule {
            self.rule_width = Default::default();
        }
        self
    }
    pub(super) fn continuation(self) -> Self {
        Self {
            heading: None,
            page_breaks: PageBreaks::default(),
            rule: false,
            rule_width: Default::default(),
            list: self.list.map(super::ListItem::continuation),
            ..self
        }
    }
}

pub(crate) fn paragraph_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    text.match_indices(['\r', '\n', '\u{2029}'])
        .chain(std::iter::once((text.len(), "")))
        .filter_map(move |(end, separator)| {
            if end < start {
                return None;
            }
            let range = start..end;
            start = end + separator.len();
            if separator == "\r" && text[start..].starts_with('\n') {
                start += 1;
            }
            Some(range)
        })
}

impl StyledText {
    /// Include both separators so the rule can be inserted between any
    /// two graphemes without reusing the adjacent paragraph's formatting.
    pub fn horizontal_rule() -> Self {
        Self::from_plain_text("\n\n")
            .with_paragraphs(vec![StyledParagraph {
                start: 1,
                end: 1,
                style: ParagraphStyle {
                    rule: true,
                    ..Default::default()
                },
            }])
            .unwrap_or_default()
    }

    /// Resolve an authored direction first, then the paragraph's first
    /// strong character. Neutral and empty paragraphs inherit the fallback.
    pub fn paragraph_direction_at(
        &self,
        offset: usize,
        fallback: crate::LayoutDirection,
    ) -> crate::LayoutDirection {
        if let Some(direction) = self.paragraph_style_at(offset).direction {
            return direction;
        }
        ParagraphStyle::resolve_direction(self.text(), offset, fallback)
    }

    /// Collapse adjacent margins once at a hard break. Outer margins and
    /// soft wraps contribute no extra space to a control's text area.
    pub fn paragraph_gap_before(&self, offset: usize) -> f32 {
        let Some(prefix) = self.text().get(..offset) else {
            return 0.;
        };
        let previous = if let Some(prefix) = prefix.strip_suffix("\r\n") {
            prefix.len()
        } else if let Some(prefix) = prefix.strip_suffix(['\r', '\n', '\u{2029}']) {
            prefix.len()
        } else {
            return 0.;
        };
        self.paragraph_style_at(previous)
            .space_after
            .max(self.paragraph_style_at(offset).space_before)
            .pixels()
    }

    /// At a line terminator the caret still belongs to the preceding paragraph.
    pub fn paragraph_style_at(&self, offset: usize) -> ParagraphStyle {
        let items = self.paragraphs();
        let i = items.partition_point(|p| p.end < offset);
        items
            .get(i)
            .filter(|p| p.start <= offset)
            .map_or_else(ParagraphStyle::default, |p| p.style)
    }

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

    pub(super) fn slice_paragraphs(&self, range: Range<usize>, value: Self) -> Self {
        if self.paragraphs().is_empty() {
            return value;
        }
        // The first visible item of each open level must not be renumbered
        // when a formatted slice is inserted into a different document.
        let mut numbered = [false; super::ListItem::MAX_DEPTH as usize];
        let entries = paragraph_ranges(value.text())
            .filter_map(|line| {
                let at = range.start + line.start;
                let mut style = self.paragraph_style_at(at);
                if style.cell.is_some()
                    && !self
                        .table_range_at(at)
                        .is_some_and(|table| range.start <= table.start && range.end >= table.end)
                {
                    style.cell = None;
                }
                if let Some(item) = &mut style.list {
                    let depth = item.depth.clamp(1, super::ListItem::MAX_DEPTH) as usize;
                    numbered[depth..].fill(false);
                    let previous = &mut numbered[depth - 1];
                    if let super::ListKind::Numbered { start } = &mut item.kind {
                        if !*previous
                            && start.is_none()
                            && let Some(
                                super::ListMarker::Numbered(n) | super::ListMarker::Styled(_, n),
                            ) = self.list_marker_at(at)
                        {
                            *start = Some(n);
                        }
                        *previous = true;
                    } else {
                        *previous = false;
                    }
                } else {
                    numbered.fill(false);
                }
                (style != ParagraphStyle::default()).then_some(StyledParagraph {
                    start: line.start,
                    end: line.end,
                    style,
                })
            })
            .collect();
        value.with_paragraphs(entries).unwrap_or(value)
    }

    pub(super) fn check_table_edit(&self, range: Range<usize>) -> Result<(), DocumentError> {
        let Some(cell) = self.table_cell_at(range.start) else {
            return Ok(());
        };
        let end = range.end;
        if end > cell.end
            || self.table_cell_at(end) != Some(cell)
            || self.paragraphs()[self.paragraphs().partition_point(|p| p.end < range.start)..]
                .iter()
                .take_while(|p| p.start <= end)
                .any(|p| p.style.cell != cell.style.cell)
        {
            return Err(crate::StyledTextError::InvalidTable.into());
        }
        Ok(())
    }

    pub(super) fn preserve_paragraphs(
        &self,
        range: Range<usize>,
        inserted: &str,
        fragment: Option<&Self>,
        value: Self,
    ) -> Result<Self, DocumentError> {
        if self.paragraphs().is_empty() && fragment.is_none_or(|f| f.paragraphs().is_empty()) {
            return Ok(value);
        }
        self.check_table_edit(range.clone())?;
        let before = self.paragraph_style_at(range.start);
        let after = self.paragraph_style_at(range.end);
        if (before.cell.is_some() || after.cell.is_some())
            && (inserted.contains(['\r', '\n'])
                || self.text()[range.clone()].contains(['\r', '\n']))
        {
            return Err(crate::StyledTextError::InvalidTable.into());
        }
        let at_start = |at| at == 0 || self.text()[..at].ends_with(['\r', '\n', '\u{2029}']);
        let tail = range.start + inserted.len();
        let fragment = fragment.filter(|f| !f.paragraphs().is_empty());
        let prepend = fragment.is_none()
            && range.is_empty()
            && at_start(range.start)
            && inserted.ends_with(['\r', '\n']);
        let entries = paragraph_ranges(value.text())
            .filter_map(|line| {
                let start = line.start;
                let mut style = if start < range.start {
                    self.paragraph_style_at(start)
                } else if start > tail {
                    self.paragraph_style_at(range.end + (start - tail))
                } else if start == tail && at_start(range.end) {
                    if prepend {
                        after.after_prepend()
                    } else if inserted.is_empty() && !range.is_empty() {
                        let middle = paragraph_ranges(&self.text()[range.clone()])
                            .skip(1)
                            .take_while(|p| p.start < range.len())
                            .map(|p| self.paragraph_style_at(range.start + p.start));
                        after.after_deleting_items(before, middle)
                    } else {
                        after
                    }
                } else if before.cell.is_some()
                    && start == range.start
                    && !inserted.contains(['\r', '\n'])
                {
                    before
                } else if let Some(fragment) = fragment {
                    fragment.paragraph_style_at(start - range.start)
                } else if start == range.start && prepend {
                    before.prepended()
                } else if start == range.start {
                    before
                } else {
                    before.continuation()
                };
                style.rule &= line.is_empty();
                if !style.rule {
                    style.rule_width = Default::default();
                }
                (style != ParagraphStyle::default()).then_some(StyledParagraph {
                    start,
                    end: line.end,
                    style,
                })
            })
            .collect();
        Ok(value.with_paragraphs(entries)?)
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
