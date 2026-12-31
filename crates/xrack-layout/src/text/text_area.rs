use super::typography::{InlineLineMetrics, LineBox};
use crate::{
    EditAction, Point, Rect, TextAlignment, TextEdit, TextPosition, VisualTextLine,
    selection_drag_axis,
};
use std::{ops::Range, sync::Arc, time::Duration};
use unicode_bidi::{BidiInfo, Direction, get_base_direction};
use unicode_segmentation::UnicodeSegmentation;
use xrack_runtime::{Node, TextWrap, combo_editable, is_text_input};

/// Bounds available for text, within the entry part of a compound control.
#[doc(hidden)]
pub fn text_editor_viewport(node: &Node, bounds: Rect) -> Rect {
    use crate::linear::Padding;
    if is_text_input(node.kind) || combo_editable(node) {
        return Padding::for_editor(node).inner_rect(bounds);
    }
    // Numeric steppers and inline table cells use the padding of their host.
    let inset = node
        .length("padding")
        .unwrap_or(Padding::EDITOR_DEFAULT)
        .max(0.0);
    let x = inset.min(bounds.width * 0.5);
    Rect::new(
        bounds.x + x,
        bounds.y,
        bounds.width - 2.0 * x,
        bounds.height,
    )
}

#[doc(hidden)]
pub fn text_editor_line_bounds(viewport: Rect, line_height: f32) -> Rect {
    Rect::new(
        viewport.x,
        viewport.y + ((viewport.height - line_height) * 0.5).max(0.0),
        viewport.width,
        line_height.min(viewport.height),
    )
}

#[derive(Clone, Copy, Debug)]
pub enum TextAreaMotion {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineLeft,
    LineRight,
    ParagraphStart,
    ParagraphEnd,
    NextParagraph,
    DocumentStart,
    DocumentEnd,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

impl TextAreaMotion {
    #[doc(hidden)]
    pub fn from_word_action(action: EditAction<'_>) -> Option<(Self, bool)> {
        match action {
            EditAction::WordLeft(selecting) => Some((Self::WordLeft, selecting)),
            EditAction::WordRight(selecting) => Some((Self::WordRight, selecting)),
            _ => None,
        }
    }

    /// Keep platform shortcuts identical in native windows and embedded previews.
    /// Shift is applied by the caller to preserve the original selection anchor.
    pub fn from_platform_navigation(
        key: crate::NavigationKey,
        modifiers: xrack_runtime::KeyModifiers,
        macos: bool,
    ) -> Option<Self> {
        use crate::NavigationKey as Key;
        let command = modifiers.meta && !modifiers.control && !modifiers.alt;
        let control = modifiers.control && !modifiers.meta && !modifiers.alt;
        let option = modifiers.alt && !modifiers.control && !modifiers.meta;
        match key {
            Key::Left if macos && command => Some(Self::LineLeft),
            Key::Right if macos && command => Some(Self::LineRight),
            Key::Up if macos && command => Some(Self::DocumentStart),
            Key::Down if macos && command => Some(Self::DocumentEnd),
            Key::Home if control || command => Some(Self::DocumentStart),
            Key::End if control || command => Some(Self::DocumentEnd),
            Key::Up if (macos && option) || (!macos && control) => Some(Self::ParagraphStart),
            Key::Down if macos && option => Some(Self::ParagraphEnd),
            Key::Down if !macos && control => Some(Self::NextParagraph),
            _ => {
                Self::from_navigation(key, (modifiers.control || modifiers.meta) && !modifiers.alt)
            }
        }
    }

    /// When collapsing a multiline selection, Home acts on the first
    /// selected line and End on the last, regardless of drag direction.
    pub(crate) fn origin(self, editor: &TextEdit, text: &str, selecting: bool) -> TextPosition {
        if !selecting && matches!(self, Self::Home | Self::End) {
            let range = editor.selection(text);
            if !range.is_empty() {
                let end = matches!(self, Self::End);
                return TextPosition {
                    offset: if end { range.end } else { range.start },
                    trailing: end,
                };
            }
        }
        editor.position(text)
    }

    /// Hard paragraph breaks are independent of soft wraps, inline style
    /// boundaries and the visual order of bidi runs. Treat CRLF as one break.
    pub(crate) fn logical_position(self, text: &str, caret: usize) -> Option<TextPosition> {
        let separators = ['\n', '\r', '\u{2029}'];
        let end = |offset: usize| {
            text[offset..]
                .find(separators)
                .map_or(text.len(), |n| offset + n)
        };
        let after_break = |offset: usize| {
            let suffix = &text[offset..];
            offset
                + if suffix.starts_with("\r\n") {
                    2
                } else {
                    suffix.chars().next().map_or(0, char::len_utf8)
                }
        };
        let offset = match self {
            Self::DocumentStart => 0,
            Self::DocumentEnd => text.len(),
            Self::ParagraphStart => {
                let before = &text[..caret];
                let previous = before
                    .strip_suffix("\r\n")
                    .or_else(|| before.strip_suffix(separators))
                    .unwrap_or(before);
                previous.rfind(separators).map_or(0, after_break)
            }
            Self::ParagraphEnd => {
                let next = end(caret);
                if next == caret {
                    end(after_break(next))
                } else {
                    next
                }
            }
            Self::NextParagraph => after_break(end(caret)),
            _ => return None,
        };
        Some(TextPosition {
            offset,
            trailing: matches!(self, Self::DocumentEnd | Self::ParagraphEnd),
        })
    }

    pub fn from_navigation(key: crate::NavigationKey, shortcut: bool) -> Option<Self> {
        use crate::NavigationKey;
        Some(match key {
            NavigationKey::Left if !shortcut => Self::Left,
            NavigationKey::Right if !shortcut => Self::Right,
            NavigationKey::Home if !shortcut => Self::Home,
            NavigationKey::End if !shortcut => Self::End,
            NavigationKey::Up => Self::Up,
            NavigationKey::Down => Self::Down,
            NavigationKey::PageUp => Self::PageUp,
            NavigationKey::PageDown => Self::PageDown,
            _ => return None,
        })
    }
}

/// The same visual lines drive hit testing, selection, and drawing.
#[derive(Clone, PartialEq)]
pub struct TextAreaLayout {
    pub area: Rect,
    /// Nominal height, used directly on uniform text. Use line_height_at
    /// when addressing a particular line of a rich document.
    pub line_height: f32,
    pub lines: Arc<[Range<usize>]>,
    pub max_scroll: Point,
    visual: Option<Arc<[VisualTextLine]>>,
    offsets: Option<Arc<[f32]>>,
    pub(super) boxes: Option<Arc<[LineBox]>>,
    lists: crate::ListLayout,
    pub(super) grid: super::table_grid::TableGrid,
    insets: Option<Arc<[super::paragraph_layout::Insets]>>,
}

pub(crate) fn grapheme_boundaries(text: &str) -> Vec<usize> {
    // CRLF is the only possible multi-byte ASCII grapheme.
    if text.is_ascii() && !text.as_bytes().contains(&b'\r') {
        return (0..=text.len()).collect();
    }
    text.grapheme_indices(true)
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .collect()
}

/// Checks for nonempty text entirely in the CJK Unified Ideographs block.
#[doc(hidden)]
pub fn is_basic_han_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}'))
}

pub(crate) fn fitting_prefix(start: usize, last: usize, fits: impl FnMut(usize) -> bool) -> usize {
    fitting_prefix_until(start, last, fits, |_, _| false)
}

pub(crate) fn fitting_prefix_until(
    start: usize,
    last: usize,
    mut fits: impl FnMut(usize) -> bool,
    final_fit: impl FnMut(usize, usize) -> bool,
) -> usize {
    fitting_prefix_from(start, last, start, |index, _| fits(index), final_fit)
}

pub(crate) fn fitting_prefix_from(
    start: usize,
    last: usize,
    mut fit: usize,
    mut fits: impl FnMut(usize, bool) -> bool,
    mut final_fit: impl FnMut(usize, usize) -> bool,
) -> usize {
    let mut probe = (start + (fit - start).saturating_mul(2).max(1)).min(last);
    while probe > fit && fits(probe, true) {
        fit = probe;
        probe = (start + (fit - start).saturating_mul(2)).min(last);
    }
    while probe > fit + 1 && !final_fit(fit, probe - 1) {
        let middle = fit + (probe - fit) / 2;
        if fits(middle, false) {
            fit = middle;
        } else {
            probe = middle;
        }
    }
    fit
}

pub(crate) fn paragraphs(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut separators = text.match_indices(['\r', '\n']).peekable();
    let mut start = Some(0);
    std::iter::from_fn(move || {
        let begin = start.take()?;
        let Some((end, separator)) = separators.next() else {
            return Some(begin..text.len());
        };
        let crlf = separator == "\r" && separators.next_if_eq(&(end + 1, "\n")).is_some();
        start = Some(end + if crlf { 2 } else { 1 });
        Some(begin..end)
    })
}

impl TextAreaLayout {
    /// A one-line editor uses its own vertically centered viewport and
    /// horizontal scroll origin but shares shaping and hit testing.
    #[doc(hidden)]
    pub fn single_line(line: VisualTextLine, len: usize, bounds: Rect, origin: f32) -> Self {
        Self {
            area: bounds,
            line_height: bounds.height.max(1.),
            lines: std::iter::once(0..len).collect(),
            max_scroll: Point::default(),
            visual: Some(std::sync::Arc::from([line])),
            offsets: Some(std::sync::Arc::from([origin - bounds.x])),
            boxes: None,
            lists: Default::default(),
            grid: Default::default(),
            insets: None,
        }
    }

    pub fn new(
        text: &str,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        advance: impl Fn(&str) -> f32,
        word_break: impl Fn(&str) -> usize,
    ) -> Self {
        let lines = Self::wrap_lines(
            text,
            area.width,
            wrap,
            |range| advance(&text[range]),
            word_break,
            false,
            None,
        );
        let width = lines
            .iter()
            .map(|line| advance(&text[line.clone()]))
            .fold(0.0, f32::max);
        Self::from_lines(area, line_height, lines, width, None)
    }

    pub fn shaped(
        text: &str,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        advance: impl Fn(&str) -> f32,
        word_break: impl Fn(&str) -> usize,
        shape: impl Fn(&str) -> VisualTextLine,
    ) -> Self {
        let has_bidi = wrap == TextWrap::WordWrap && BidiInfo::new(text, None).has_rtl();
        let lines = Self::wrap_lines(
            text,
            area.width,
            wrap,
            |range| advance(&text[range]),
            word_break,
            has_bidi,
            None,
        );
        let visual: Arc<[_]> = lines
            .iter()
            .map(|line| shape(&text[line.clone()]))
            .collect();
        let width = visual.iter().map(VisualTextLine::width).fold(0.0, f32::max);
        Self::from_lines(area, line_height, lines, width, Some(visual))
    }

    /// Measure styled text using absolute byte ranges. Equal substrings may
    /// have different fonts and widths, so matching by text is insufficient.
    #[doc(hidden)]
    pub fn shaped_ranges(
        text: &str,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        advance: impl Fn(Range<usize>) -> f32,
        shape: impl Fn(Range<usize>) -> VisualTextLine,
    ) -> Self {
        let lines = Self::wrap_lines(text, area.width, wrap, advance, |_| 0, true, None);
        let visual: Arc<[_]> = lines.iter().cloned().map(shape).collect();
        let width = visual.iter().map(VisualTextLine::width).fold(0.0, f32::max);
        Self::from_lines(area, line_height, lines, width, Some(visual))
    }

    #[doc(hidden)]
    pub fn shaped_document(
        document: &xrack_runtime::StyledText,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        advance: impl Fn(Range<usize>) -> f32,
        shape: impl Fn(Range<usize>) -> VisualTextLine,
    ) -> Self {
        let (lines, grid) =
            Self::wrap_document(document, area.width, line_height / 1.4, wrap, advance);
        let visual: Arc<[_]> = lines.iter().cloned().map(shape).collect();
        let width = visual.iter().map(VisualTextLine::width).fold(0., f32::max);
        let mut plan = Self::from_lines(area, line_height, lines, width, Some(visual));
        plan.grid = grid;
        plan
    }

    pub(super) fn wrap_document(
        document: &xrack_runtime::StyledText,
        width: f32,
        size: f32,
        wrap: TextWrap,
        advance: impl Fn(Range<usize>) -> f32,
    ) -> (Vec<Range<usize>>, super::table_grid::TableGrid) {
        let grid = super::table_grid::TableGrid::measure(document, width, size, wrap, &advance);
        let ranges = Self::wrap_lines(
            document.text(),
            width,
            wrap,
            advance,
            |_| 0,
            true,
            Some((document, &grid)),
        );
        (ranges, grid)
    }

    fn wrap_lines(
        text: &str,
        width: f32,
        wrap: TextWrap,
        advance: impl Fn(Range<usize>) -> f32,
        word_break: impl Fn(&str) -> usize,
        logical_breaks: bool,
        document: Option<(&xrack_runtime::StyledText, &super::table_grid::TableGrid)>,
    ) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        Self::hard_lines(text, width, document, |range, width| {
            Self::wrap_hard_line(
                text,
                range,
                width,
                wrap,
                &advance,
                &word_break,
                logical_breaks,
                document.map(|d| d.0),
                &mut lines,
            )
        });
        lines
    }

    pub(super) fn hard_lines(
        text: &str,
        width: f32,
        document: Option<(&xrack_runtime::StyledText, &super::table_grid::TableGrid)>,
        mut visit: impl FnMut(Range<usize>, f32),
    ) {
        for range in paragraphs(text) {
            if let Some((_, grid)) =
                document.filter(|(_, grid)| grid.inner_width(range.start).is_some())
            {
                for part in super::table_columns::cell_lines(text, range) {
                    let inner = grid.inner_width(part.start).unwrap_or(width);
                    // Padding can put a column a few ULPs below its measured content.
                    visit(part, inner + 4. * f32::EPSILON * inner);
                }
            } else {
                visit(range, width);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn wrap_hard_line(
        text: &str,
        range: Range<usize>,
        width: f32,
        wrap: TextWrap,
        mut advance: impl FnMut(Range<usize>) -> f32,
        word_break: impl Fn(&str) -> usize,
        logical_breaks: bool,
        document: Option<&xrack_runtime::StyledText>,
        lines: &mut Vec<Range<usize>>,
    ) {
        let content = &text[range.clone()];
        if content.is_empty()
            || wrap == TextWrap::NoWrap
            || width <= 0.
            || document.is_some_and(|doc| doc.paragraph_style_at(range.start).no_wrap)
        {
            lines.push(range);
            return;
        }
        // Most short paragraphs need neither segmentation nor prefix probes.
        // Bound the lookahead on long lines so each wrap stays local.
        if logical_breaks && content.len() <= 512 {
            let inset = document.map_or(0., |doc| {
                super::paragraph_layout::Insets::at(doc, range.start).total()
            });
            if advance(range.clone()) <= (width - inset).max(0.) {
                lines.push(range);
                return;
            }
        }
        let breaks = grapheme_boundaries(content);
        let mut start = 0;
        while start < breaks.len() - 1 {
            let width = document.map_or(width, |doc| {
                let inset = super::paragraph_layout::Insets::at(doc, range.start + breaks[start]);
                (width - inset.total()).max(0.)
            });
            let next = next_soft_break(
                content,
                range.start,
                &breaks,
                start,
                width,
                wrap,
                &mut advance,
                (!logical_breaks).then_some(&word_break as &dyn Fn(&str) -> usize),
            );
            lines.push(range.start + breaks[start]..range.start + breaks[next]);
            start = next;
        }
    }

    pub(super) fn from_flow(
        area: Rect,
        line_height: f32,
        placed: super::float_layout::Placed,
        visual: Arc<[VisualTextLine]>,
    ) -> Self {
        let mut plan = Self::from_lines(area, line_height, placed.ranges, 0., Some(visual));
        plan.grid = placed.grid;
        plan.boxes = Some(placed.boxes.into());
        let width = (0..plan.lines.len())
            .map(|i| plan.content_line_width(i))
            .fold(0., f32::max);
        plan.max_scroll = Point {
            x: (width + 1. - area.width).max(0.),
            y: (plan.content_height() - area.height).max(0.),
        };
        plan
    }

    /// Image offsets and rectangles are in unscrolled content coordinates.
    /// A tall picture can remain visible after its anchor line has scrolled away.
    pub fn floating_image_at(&self, offset: usize) -> Option<Rect> {
        self.grid.picture(offset)
    }

    /// All floating images in document order, including offscreen anchors.
    pub fn floating_images(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        self.grid
            .pictures()
            .iter()
            .map(|item| (item.at, item.bounds))
    }

    pub(super) fn from_lines(
        area: Rect,
        line_height: f32,
        lines: Vec<Range<usize>>,
        width: f32,
        visual: Option<Arc<[VisualTextLine]>>,
    ) -> Self {
        let max_scroll = Point {
            x: (width + 1.0 - area.width).max(0.0),
            y: (lines.len() as f32 * line_height - area.height).max(0.0),
        };
        Self {
            area,
            line_height,
            lines: lines.into(),
            max_scroll,
            visual,
            offsets: None,
            boxes: None,
            lists: Default::default(),
            grid: Default::default(),
            insets: None,
        }
    }

    #[doc(hidden)]
    pub fn with_lists(mut self, lists: crate::ListLayout) -> Self {
        if lists.is_empty() {
            return self;
        }
        self.lists = lists;
        let width = (0..self.lines.len())
            .map(|i| self.content_line_width(i))
            .fold(0., f32::max);
        self.max_scroll.x = (width + 1. - self.area.width).max(0.);
        self
    }

    pub fn content_line_width(&self, i: usize) -> f32 {
        if let Some(cell) = self.grid.at(i) {
            return cell.table_width;
        }
        self.visual_line(i).map_or(0., VisualTextLine::width)
            + self.grid.band(i).width()
            + self.lists.gutter(self.lines[i].start)
            + self.insets.as_ref().map_or(0., |v| v[i].total())
    }

    pub fn paragraph_band(
        &self,
        document: &xrack_runtime::StyledText,
        i: usize,
    ) -> Option<crate::ParagraphBand> {
        let line = self.lines.get(i)?;
        crate::ParagraphBand::for_line(
            document,
            line.start,
            self.grid.band_bounds(
                i,
                Rect::new(
                    0.,
                    self.line_top(i),
                    self.area.width,
                    self.line_height_at(i),
                ),
            ),
        )
    }

    pub fn table_cell_rect(&self, i: usize) -> Option<(Rect, bool)> {
        self.grid.at(i).map(|cell| (cell.rect, cell.meta.header))
    }

    /// Return a frame only for the first visual line of each cell.
    pub fn table_frame(&self, i: usize) -> Option<crate::TableCellFrame<'_>> {
        self.grid
            .at(i)
            .filter(|cell| cell.lines.start == i)
            .map(|cell| cell.frame())
    }

    pub fn visual_row_count(&self) -> usize {
        self.grid.row_count(self.lines.len())
    }

    pub fn line_at_point(&self, x: f32, y: f32) -> usize {
        if let Some(pic) = self
            .grid
            .pictures()
            .iter()
            .find(|item| item.bounds.contains(Point { x, y }))
        {
            return pic.line;
        }
        self.grid
            .line_at(x, y, self.boxes.as_deref().unwrap_or_default())
            .unwrap_or_else(|| self.line_at_y(y))
    }

    /// The label and its x coordinate relative to the editable viewport.
    pub fn list_marker(&self, index: usize) -> Option<(xrack_runtime::ListMarker, f32)> {
        let marker = self.lists.marker(self.lines.get(index)?.start)?;
        let x = self.line_offset(index)
            + if marker.rtl {
                self.visual_line(index)?.width()
            } else {
                -marker.gutter
            };
        Some((marker.label, x + marker.shift))
    }

    pub fn aligned(
        self,
        text: &str,
        alignment: TextAlignment,
        advance: impl Fn(&str) -> f32,
    ) -> Self {
        self.aligned_paragraphs(text, None, alignment, advance)
    }

    #[doc(hidden)]
    pub fn aligned_paragraphs(
        mut self,
        text: &str,
        document: Option<&xrack_runtime::StyledText>,
        alignment: TextAlignment,
        advance: impl Fn(&str) -> f32,
    ) -> Self {
        if let Some(doc) = document.filter(|d| !d.paragraphs().is_empty()) {
            self.insets = Some(
                self.lines
                    .iter()
                    .map(|r| super::paragraph_layout::Insets::at(doc, r.start))
                    .collect(),
            );
        }
        if let Some(visual) = &mut self.visual {
            for (index, line) in self.lines.iter().enumerate() {
                if !alignment.at_paragraph(document, line.start).is_justified()
                    || !super::paragraph_layout::soft_end(text, line.clone())
                    || self
                        .lines
                        .get(index + 1)
                        .is_none_or(|next| next.start != line.end)
                {
                    continue;
                }
                let space = self
                    .grid
                    .at(index)
                    .map_or(self.area.width - 1., |c| c.inner_width());
                let inset = self.insets.as_ref().map_or(0., |v| v[index].total());
                let target =
                    space - self.grid.band(index).width() - inset - self.lists.gutter(line.start);
                Arc::make_mut(visual)[index].justify(&text[line.clone()], target);
            }
        }
        if self.insets.is_some() {
            let width = (0..self.lines.len())
                .map(|i| self.content_line_width(i))
                .fold(0., f32::max);
            self.max_scroll.x = (width + 1. - self.area.width).max(0.);
        }
        self.offsets = (alignment.has_offset()
            || !self.grid.pictures().is_empty()
            || document.is_some_and(|d| !d.paragraphs().is_empty()))
        .then(|| {
            self.lines
                .iter()
                .enumerate()
                .map(|(index, _)| self.aligned_offset(text, document, alignment, index, &advance))
                .collect()
        });
        self
    }

    fn aligned_offset(
        &self,
        text: &str,
        document: Option<&xrack_runtime::StyledText>,
        alignment: TextAlignment,
        index: usize,
        advance: &impl Fn(&str) -> f32,
    ) -> f32 {
        let line = &self.lines[index];
        if line.is_empty()
            && let Some(x) = self.grid.edge_x(index)
        {
            return x;
        }
        let value = &text[line.clone()];
        let alignment = alignment.at_paragraph(document, line.start);
        let natural = alignment.needs_natural_direction();
        let (width, rtl) = self.visual_line(index).map_or_else(
            || {
                (
                    advance(value),
                    natural && get_base_direction(value) == Direction::Rtl,
                )
            },
            |line| (line.width(), natural && line.is_rtl()),
        );
        let mut inset = self
            .insets
            .as_ref()
            .map_or_else(Default::default, |v| v[index]);
        let band = self.grid.band(index);
        inset.left += band.left;
        inset.right += band.right;
        if let Some(cell) = self.grid.at(index) {
            let free = (cell.inner_width() - width - inset.total() - self.lists.gutter(line.start))
                .max(0.);
            return cell.rect.x
                + cell.padding[3]
                + inset.left
                + self.lists.leading(line.start)
                + alignment.offset(free, rtl);
        }
        let gutter = self.lists.gutter(line.start);
        self.lists.leading(line.start)
            + inset.left
            + alignment.offset(
                (self.area.width - width - 1.0 - gutter - inset.total()).max(0.0),
                rtl,
            )
    }

    pub(super) fn can_patch_editor(
        &self,
        lines: &Arc<[Range<usize>]>,
        visual: &Arc<[VisualTextLine]>,
    ) -> bool {
        self.grid.is_empty()
            && self.lists.is_empty()
            && Arc::ptr_eq(&self.lines, lines)
            && self.visual.as_ref().is_some_and(|v| Arc::ptr_eq(v, visual))
    }

    pub(super) fn release_editor_arrays(&mut self) {
        self.lines = Arc::default();
        self.visual = None;
    }

    pub(super) fn patch_editor(
        mut self,
        doc: &xrack_runtime::StyledText,
        area: Rect,
        alignment: TextAlignment,
        lines: Arc<[Range<usize>]>,
        visual: Arc<[VisualTextLine]>,
        changed: Range<usize>,
    ) -> Self {
        self.lines = lines;
        self.visual = Some(visual);
        if let Some(insets) = self.insets.as_mut() {
            let insets = Arc::make_mut(insets);
            for index in changed.clone() {
                insets[index] = super::paragraph_layout::Insets::at(doc, self.lines[index].start);
            }
        }
        if let Some(mut offsets) = self.offsets.take() {
            for index in changed.clone() {
                Arc::make_mut(&mut offsets)[index] =
                    self.aligned_offset(doc.text(), Some(doc), alignment, index, &|_| {
                        unreachable!("missing editor line")
                    });
            }
            self.offsets = Some(offsets);
        }
        let inspect = if self.max_scroll.x > 0. {
            0..self.lines.len()
        } else {
            changed
        };
        let widest = inspect
            .map(|i| self.content_line_width(i))
            .fold(0., f32::max);
        self.max_scroll.x = (widest + 1. - area.width).max(0.);
        self.with_viewport(area)
    }

    #[doc(hidden)]
    pub fn with_run_metrics(
        self,
        document: &xrack_runtime::StyledText,
        mut measure: impl FnMut(&xrack_runtime::TextStyle) -> InlineLineMetrics,
    ) -> Self {
        if !document.has_typography() {
            return self;
        }
        let base = measure(&xrack_runtime::TextStyle::default());
        let ranges = self.lines.clone();
        self.with_line_metrics(
            document,
            ranges
                .iter()
                .map(|range| InlineLineMetrics::for_range(document, range, base, &mut measure)),
        )
    }

    pub(super) fn with_line_metrics(
        mut self,
        document: &xrack_runtime::StyledText,
        metrics: impl Iterator<Item = InlineLineMetrics>,
    ) -> Self {
        let mut y = 0.;
        let mut boxes: Vec<_> = self
            .lines
            .iter()
            .zip(metrics)
            .map(|(range, metrics)| {
                y += document.paragraph_gap_before(range.start);
                let line = LineBox { top: y, metrics };
                y = line.bottom();
                line
            })
            .collect();
        debug_assert_eq!(boxes.len(), self.lines.len());
        self.grid.place(document, &self.lines, &mut boxes);
        self.boxes = Some(boxes.into());
        self.max_scroll.y = (self.content_height() - self.area.height).max(0.);
        if !self.grid.is_empty() {
            let width = (0..self.lines.len())
                .map(|i| self.content_line_width(i))
                .fold(0., f32::max);
            self.max_scroll.x = (width + 1. - self.area.width).max(0.);
        }
        self
    }

    pub fn line_top(&self, index: usize) -> f32 {
        self.boxes.as_ref().map_or_else(
            || index as f32 * self.line_height,
            |lines| {
                lines
                    .get(index)
                    .map_or_else(|| self.content_height(), |line| line.top)
            },
        )
    }

    pub fn line_height_at(&self, index: usize) -> f32 {
        self.boxes
            .as_ref()
            .and_then(|lines| lines.get(index))
            .map_or(self.line_height, |line| line.metrics.height())
    }

    pub fn line_baseline(&self, index: usize) -> Option<f32> {
        self.boxes
            .as_ref()?
            .get(index)
            .map(|line| line.metrics.above)
    }

    pub fn content_height(&self) -> f32 {
        if let Some(bottom) = self.grid.bottom() {
            return bottom;
        }
        self.boxes
            .as_deref()
            .and_then(|lines| lines.last())
            .map_or(self.line_height * self.lines.len() as f32, |line| {
                line.bottom()
            })
    }

    pub fn line_at_y(&self, y: f32) -> usize {
        if let Some(line) = self
            .grid
            .line_at(0., y, self.boxes.as_deref().unwrap_or_default())
        {
            return line;
        }
        self.boxes
            .as_ref()
            .map_or_else(
                || (y / self.line_height).floor() as usize,
                |lines| {
                    let i = lines.partition_point(|line| line.bottom() <= y);
                    if i > 0 && i < lines.len() && y - lines[i - 1].bottom() < lines[i].top - y {
                        i - 1
                    } else {
                        i
                    }
                },
            )
            .min(self.lines.len().saturating_sub(1))
    }

    pub fn height_at_y(&self, y: f32) -> f32 {
        self.line_height_at(self.line_at_y(y))
    }

    pub fn line_offset(&self, index: usize) -> f32 {
        self.offsets.as_ref().map_or(0.0, |offsets| offsets[index])
    }

    pub fn visual_line(&self, index: usize) -> Option<&VisualTextLine> {
        self.visual.as_ref()?.get(index)
    }

    pub fn with_viewport(mut self, area: Rect) -> Self {
        debug_assert_eq!(area.width, self.area.width);
        self.area = area;
        self.max_scroll.y = (self.content_height() - area.height).max(0.0);
        self
    }

    pub fn clamp_scroll(&self, scroll: Point) -> Point {
        Point {
            x: scroll.x.clamp(0.0, self.max_scroll.x),
            y: scroll.y.clamp(0.0, self.max_scroll.y),
        }
    }

    /// Scroll toward a captured selection drag and hit-test at the visible edge.
    #[doc(hidden)]
    pub fn selection_drag(
        &self,
        point: Point,
        scroll: Point,
        elapsed: Duration,
    ) -> (Point, Point, bool) {
        let (x, scroll_x, horizontal) = selection_drag_axis(
            point.x,
            self.area.x,
            self.area.width,
            scroll.x,
            self.max_scroll.x,
            elapsed,
        );
        let (y, scroll_y, vertical) = selection_drag_axis(
            point.y,
            self.area.y,
            self.area.height,
            scroll.y,
            self.max_scroll.y,
            elapsed,
        );
        (
            Point { x, y },
            Point {
                x: scroll_x,
                y: scroll_y,
            },
            horizontal || vertical,
        )
    }

    pub fn keep_visible(&self, scroll: Point, caret: Point) -> Point {
        self.clamp_scroll(Point {
            x: scroll.x.max(caret.x + 1.0 - self.area.width).min(caret.x),
            y: scroll
                .y
                .max(
                    caret.y + self.line_height_at(self.line_at_point(caret.x, caret.y))
                        - self.area.height,
                )
                .min(caret.y),
        })
    }

    pub fn visible_lines(&self, scroll: Point) -> Range<usize> {
        if let Some(range) = self.grid.visible(scroll.y, scroll.y + self.area.height) {
            return range;
        }
        if let Some(lines) = &self.boxes {
            let start = lines.partition_point(|line| line.bottom() <= scroll.y);
            let end = lines.partition_point(|line| line.top < scroll.y + self.area.height);
            return start..end.max(start);
        }
        let top = (scroll.y / self.line_height).floor() as usize;
        let bottom = ((scroll.y + self.area.height) / self.line_height).ceil() as usize;
        top.min(self.lines.len())..bottom.min(self.lines.len())
    }

    pub fn line_index(&self, position: TextPosition) -> usize {
        let line = self
            .lines
            .partition_point(|line| line.start <= position.offset)
            .saturating_sub(1);
        if position.trailing && line > 0 && self.lines[line - 1].end == position.offset {
            line - 1
        } else {
            line
        }
    }

    pub fn caret_point(
        &self,
        text: &str,
        position: TextPosition,
        advance: impl Fn(&str) -> f32,
    ) -> Point {
        let line = self.line_index(position);
        let range = &self.lines[line];
        let end = position.offset.clamp(range.start, range.end);
        Point {
            x: self.line_offset(line)
                + self.visual_line(line).map_or_else(
                    || advance(&text[range.start..end]),
                    |visual| {
                        visual.caret_x(TextPosition {
                            offset: end - range.start,
                            trailing: position.trailing,
                        })
                    },
                ),
            y: self.line_top(line),
        }
    }

    fn position_on_line(
        &self,
        text: &str,
        line: usize,
        x: f32,
        advance: impl Fn(&str) -> f32,
    ) -> TextPosition {
        let range = &self.lines[line];
        let x = x - self.line_offset(line);
        if let Some(visual) = self.visual_line(line) {
            return line_offset(visual.hit(x), range.start);
        }
        let content = &text[range.clone()];
        let breaks = grapheme_boundaries(content);
        let after = breaks.partition_point(|&byte| advance(&content[..byte]) < x);
        let right = breaks[after.min(breaks.len() - 1)];
        let left = breaks[after.saturating_sub(1).min(breaks.len() - 1)];
        let offset = if x - advance(&content[..left]) <= advance(&content[..right]) - x {
            left
        } else {
            right
        };
        TextPosition {
            offset: range.start + offset,
            trailing: offset != 0 && offset == content.len(),
        }
    }

    pub fn hit(
        &self,
        text: &str,
        point: Point,
        scroll: Point,
        advance: impl Fn(&str) -> f32,
    ) -> TextPosition {
        let local = Point {
            x: point.x - self.area.x + scroll.x,
            y: point.y - self.area.y + scroll.y,
        };
        if let Some((at, bounds)) = self.floating_images().find(|(_, r)| r.contains(local)) {
            let after = local.x >= bounds.x + bounds.width * 0.5;
            return TextPosition {
                offset: at
                    + if after {
                        xrack_runtime::INLINE_OBJECT.len()
                    } else {
                        0
                    },
                trailing: after,
            };
        }
        let line = self.line_at_point(local.x, local.y);
        self.position_on_line(
            text,
            line.min(self.lines.len() - 1),
            point.x - self.area.x + scroll.x,
            advance,
        )
    }

    pub fn move_caret(
        &self,
        text: &str,
        editor: &mut TextEdit,
        motion: TextAreaMotion,
        selecting: bool,
        advance: impl Fn(&str) -> f32,
    ) {
        let caret = motion.origin(editor, text, selecting);
        if let Some(position) = motion.logical_position(text, caret.offset) {
            editor.place_caret(text, position, selecting);
            return;
        }
        let line = self.line_index(caret);
        let range = &self.lines[line];
        match motion {
            TextAreaMotion::Left
            | TextAreaMotion::Right
            | TextAreaMotion::WordLeft
            | TextAreaMotion::WordRight => {
                let right = matches!(motion, TextAreaMotion::Right | TextAreaMotion::WordRight);
                let word = matches!(motion, TextAreaMotion::WordLeft | TextAreaMotion::WordRight);
                let fallback = match (word, right) {
                    (true, true) => EditAction::WordRight(selecting),
                    (true, false) => EditAction::WordLeft(selecting),
                    (false, true) => EditAction::Right(selecting),
                    (false, false) => EditAction::Left(selecting),
                };
                let Some(visual) = self
                    .visual_line(line)
                    .filter(|visual| !word || visual.graphemes().iter().any(|cell| cell.rtl))
                else {
                    editor.apply_multiline(text, fallback);
                    return;
                };
                let selection = editor.selection(text);
                if !selecting && !selection.is_empty() {
                    let edge = if right {
                        selection.end
                    } else {
                        selection.start
                    };
                    let selected_line = self.line_index(TextPosition {
                        offset: edge,
                        trailing: right,
                    });
                    let start = self.lines[selected_line].start;
                    let bytes =
                        selection.start.saturating_sub(start)..selection.end.saturating_sub(start);
                    if let Some(position) = self
                        .visual_line(selected_line)
                        .and_then(|visual| visual.selection_edge(bytes, right))
                    {
                        editor.place_caret(text, line_offset(position, start), false);
                        return;
                    }
                }
                let local = TextPosition {
                    offset: caret.offset - range.start,
                    trailing: caret.trailing,
                };
                let step = |visual: &VisualTextLine, position, range: &Range<usize>| {
                    if word {
                        visual.word_step(&text[range.clone()], position, right)
                    } else {
                        visual.step(position, right)
                    }
                };
                let position = step(visual, local, range)
                    .map(|position| line_offset(position, range.start))
                    .or_else(|| {
                        let next = if right != visual.is_rtl() {
                            line.checked_add(1)
                        } else {
                            line.checked_sub(1)
                        }?;
                        let next_visual = self.visual_line(next)?;
                        let edge = next_visual.edge(!right);
                        let position = if word {
                            step(next_visual, edge, &self.lines[next]).unwrap_or(edge)
                        } else {
                            edge
                        };
                        Some(line_offset(position, self.lines[next].start))
                    });
                if let Some(position) = position {
                    editor.place_caret(text, position, selecting);
                }
            }
            TextAreaMotion::Home
            | TextAreaMotion::End
            | TextAreaMotion::LineLeft
            | TextAreaMotion::LineRight => {
                let end = matches!(motion, TextAreaMotion::End | TextAreaMotion::LineRight);
                let position = self.visual_line(line).map_or(
                    TextPosition {
                        offset: if end { range.end } else { range.start },
                        trailing: end,
                    },
                    |visual| {
                        let physical =
                            matches!(motion, TextAreaMotion::LineLeft | TextAreaMotion::LineRight);
                        line_offset(
                            visual.edge(end != (!physical && visual.is_rtl())),
                            range.start,
                        )
                    },
                );
                editor.place_caret(text, position, selecting);
            }
            _ => {
                let page = (self.area.height / self.line_height).floor().max(1.0) as usize;
                let x = editor
                    .preferred_x()
                    .unwrap_or_else(|| self.caret_point(text, caret, &advance).x);
                let up = matches!(motion, TextAreaMotion::Up | TextAreaMotion::PageUp);
                let step = if up {
                    line.saturating_sub(1)
                } else {
                    (line + 1).min(self.lines.len() - 1)
                };
                let next = match motion {
                    TextAreaMotion::PageUp | TextAreaMotion::PageDown if self.boxes.is_some() => {
                        let line_y = self.line_top(line)
                            + if up {
                                -self.area.height
                            } else {
                                self.area.height
                            };
                        let at = self.line_at_point(x, line_y);
                        if at == line && self.grid.is_empty() {
                            step
                        } else {
                            at
                        }
                    }
                    TextAreaMotion::PageUp => line.saturating_sub(page),
                    TextAreaMotion::PageDown => (line + page).min(self.lines.len() - 1),
                    TextAreaMotion::Up | TextAreaMotion::Down if !self.grid.is_empty() => {
                        let bounds = self.table_cell_rect(line).map(|p| p.0);
                        if self
                            .grid
                            .at(line)
                            .is_some_and(|c| c.lines.contains(&step) && step != line)
                        {
                            step
                        } else {
                            let edge = if up {
                                bounds.map_or(self.line_top(line), |r| r.y)
                            } else {
                                bounds
                                    .map_or(self.line_top(line) + self.line_height_at(line), |r| {
                                        r.y + r.height
                                    })
                            };
                            let amount =
                                0.1 + self.grid.at(line).map_or(0., |c| c.meta.table.gap());
                            let mut next =
                                self.line_at_point(x, edge + if up { -amount } else { amount });
                            if next == line && step != line && bounds.is_none() {
                                next = step;
                            }
                            next
                        }
                    }
                    TextAreaMotion::Up | TextAreaMotion::Down => step,
                    _ => unreachable!("vertical movement only"),
                };
                let position = self.position_on_line(text, next, x, advance);
                editor.place_caret(text, position, selecting);
                editor.set_preferred_x(x);
            }
        }
    }
}

fn line_offset(mut position: TextPosition, start: usize) -> TextPosition {
    position.offset += start;
    position
}

/// Shared prefix selection for uniform lines and the variable widths
/// beside floats. All indices into breaks refer to complete graphemes.
#[allow(clippy::too_many_arguments)]
pub(super) fn next_soft_break(
    content: &str,
    base: usize,
    breaks: &[usize],
    start: usize,
    width: f32,
    wrap: TextWrap,
    mut advance: impl FnMut(Range<usize>) -> f32,
    word_break: Option<&dyn Fn(&str) -> usize>,
) -> usize {
    match wrap {
        TextWrap::CharWrap => fitting_prefix(start, breaks.len() - 1, |index| {
            advance(base + breaks[start]..base + breaks[index]) <= width
        })
        .max(start + 1),
        TextWrap::WordWrap => {
            let tail = &content[breaks[start]..];
            let prefix = if let Some(word_break) = word_break {
                word_break(tail)
            } else {
                let first = base + breaks[start];
                logical_word_prefix(tail, width, |part| advance(first..first + part.len()))
            };
            if prefix == 0 && word_break.is_none() {
                fitting_prefix(start, breaks.len() - 1, |index| {
                    advance(base + breaks[start]..base + breaks[index]) <= width
                })
                .max(start + 1)
            } else {
                let end = breaks[start].saturating_add(prefix);
                breaks
                    .partition_point(|&byte| byte <= end)
                    .saturating_sub(1)
                    .max(start + 1)
            }
        }
        TextWrap::NoWrap => breaks.len() - 1,
    }
}

fn logical_word_prefix(text: &str, width: f32, mut advance: impl FnMut(&str) -> f32) -> usize {
    // Probe whole word boundaries. Keep shaping the actual candidate so
    // kerning, ligatures and context-dependent scripts survive a line break.
    let mut boundaries = text
        .split_word_bound_indices()
        .map(|(index, word)| index + word.len())
        .filter(|&end| {
            end == text.len()
                || !(text[..end].ends_with('\u{a0}') || text[end..].starts_with('\u{a0}'))
        });
    let mut ends = vec![0];
    let mut probe = 8;
    loop {
        ends.extend(boundaries.by_ref().take(probe));
        let last = ends.len() - 1;
        if advance(&text[..ends[last]]) > width {
            let mut lo = last.saturating_sub(probe);
            let mut hi = last;
            while lo + 1 < hi {
                let mid = lo + (hi - lo) / 2;
                if advance(&text[..ends[mid]]) <= width {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return ends[lo];
        }
        if ends[last] == text.len() {
            return text.len();
        }
        probe *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_han_shortcut_matches_unicode_boundaries() {
        let text = (0x4e00..=0x9fff)
            .filter_map(char::from_u32)
            .flat_map(|ch| [ch, ch])
            .collect::<String>();
        assert!(is_basic_han_text(&text));
        assert!(
            text.grapheme_indices(true)
                .map(|(byte, _)| byte)
                .eq((0..text.len()).step_by(3))
        );
        assert!(
            text.split_word_bound_indices()
                .map(|(byte, _)| byte)
                .eq((0..text.len()).step_by(3))
        );
        for contextual in ["", "汉字。", "汉\u{fe00}", "字\u{0301}", "漢א", "A漢"] {
            assert!(!is_basic_han_text(contextual));
        }
    }

    fn advance(text: &str) -> f32 {
        text.graphemes(true).count() as f32
    }

    #[test]
    fn edge_drag_clamps_the_hit_and_scrolls_only_while_there_is_overflow() {
        let geometry = TextAreaLayout::new(
            "abcdefghijklmnopqrst\nsecond line\nthird line",
            Rect::new(10.0, 20.0, 8.0, 12.0),
            10.0,
            TextWrap::NoWrap,
            advance,
            str::len,
        );
        let outside = Point { x: 30.0, y: 70.0 };
        let (edge, offset, pending) =
            geometry.selection_drag(outside, Point::default(), Duration::ZERO);
        assert!(geometry.area.contains(edge));
        assert_eq!(offset, Point::default());
        assert!(pending);
        let (_, offset, _) = geometry.selection_drag(outside, offset, Duration::from_millis(16));
        assert!(offset.x > 0.0 && offset.y > offset.x);
        let (_, end, pending) = geometry.selection_drag(outside, offset, Duration::from_secs(1));
        assert_eq!(end, geometry.max_scroll);
        assert!(!pending);
        let (_, unchanged, pending) =
            geometry.selection_drag(Point { x: 12.0, y: 24.0 }, end, Duration::from_millis(16));
        assert_eq!(unchanged, end);
        assert!(!pending);
        let (_, start, pending) =
            geometry.selection_drag(Point::default(), end, Duration::from_secs(1));
        assert_eq!(start, Point::default());
        assert!(!pending);
    }

    #[test]
    fn paragraph_motion_keeps_crlf_graphemes_and_selection_anchors_intact() {
        use TextAreaMotion::*;
        let text = "α👩‍🚀\r\n\n中文\u{2029}last";
        let layout = TextAreaLayout::new(
            text,
            Rect::new(0., 0., 1., 70.),
            10.,
            TextWrap::CharWrap,
            advance,
            str::len,
        );
        let mut editor = TextEdit::default();
        let first = "α👩‍🚀".len();
        let last = text.find("last").unwrap();
        for (motion, offset) in [
            (ParagraphEnd, first),
            (ParagraphEnd, first + 2),
            (NextParagraph, first + 3),
            (NextParagraph, last),
            (ParagraphStart, first + 3),
            (ParagraphStart, first + 2),
            (ParagraphStart, 0),
            (DocumentEnd, text.len()),
            (DocumentStart, 0),
        ] {
            layout.move_caret(text, &mut editor, motion, true, advance);
            assert_eq!(editor.selection(text), 0..offset, "{motion:?}");
            assert_eq!(editor.caret(text), offset);
        }
        editor.place_caret(
            text,
            TextPosition {
                offset: last,
                trailing: false,
            },
            false,
        );
        layout.move_caret(text, &mut editor, ParagraphStart, true, advance);
        assert_eq!(&text[editor.selection(text)], "中文\u{2029}");
        layout.move_caret(text, &mut editor, DocumentEnd, false, advance);
        assert!(editor.selection(text).is_empty());
    }

    #[test]
    fn home_and_end_collapse_from_the_corresponding_selected_line() {
        let text = "abc\ndef\nghi";
        let layout = TextAreaLayout::new(
            text,
            Rect::new(0., 0., 200., 70.),
            10.,
            TextWrap::NoWrap,
            advance,
            str::len,
        );
        let mut editor = TextEdit::default();
        for (anchor, offset) in [(1, 6), (6, 1)] {
            for (motion, expected) in [(TextAreaMotion::Home, 0), (TextAreaMotion::End, 7)] {
                editor.set_selection(
                    text,
                    anchor,
                    TextPosition {
                        offset,
                        trailing: false,
                    },
                );
                layout.move_caret(text, &mut editor, motion, false, advance);
                assert_eq!(editor.selection(text), expected..expected);
            }
        }
    }

    #[test]
    fn paragraph_shortcuts_respect_platform_and_alt_graph() {
        use crate::NavigationKey as K;
        use xrack_runtime::KeyModifiers;
        let ctrl = KeyModifiers {
            control: true,
            ..Default::default()
        };
        let cmd = KeyModifiers {
            meta: true,
            ..Default::default()
        };
        let opt = KeyModifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        let motion = TextAreaMotion::from_platform_navigation;
        assert!(matches!(
            motion(K::Right, cmd, true),
            Some(TextAreaMotion::LineRight)
        ));
        assert!(matches!(
            motion(K::Up, cmd, true),
            Some(TextAreaMotion::DocumentStart)
        ));
        assert!(matches!(
            motion(K::Down, opt, true),
            Some(TextAreaMotion::ParagraphEnd)
        ));
        assert!(matches!(
            motion(K::Down, ctrl, false),
            Some(TextAreaMotion::NextParagraph)
        ));
        assert!(matches!(
            motion(K::End, ctrl, false),
            Some(TextAreaMotion::DocumentEnd)
        ));
        assert!(!matches!(
            motion(K::Up, KeyModifiers { alt: true, ..ctrl }, false),
            Some(TextAreaMotion::ParagraphStart)
        ));
    }

    #[test]
    fn wrapping_preserves_graphemes_empty_lines_and_soft_wrap_affinity() {
        let text = "ab👩‍🚀c\r\n\n末\n";
        let layout = TextAreaLayout::new(
            text,
            Rect::new(0.0, 0.0, 2.0, 20.0),
            10.0,
            TextWrap::CharWrap,
            advance,
            str::len,
        );
        assert_eq!(
            layout
                .lines
                .iter()
                .map(|range| &text[range.clone()])
                .collect::<Vec<_>>(),
            ["ab", "👩‍🚀c", "", "末", ""]
        );
        let upstream = layout.hit(text, Point { x: 2.0, y: 1.0 }, Point::default(), advance);
        let downstream = layout.hit(text, Point { x: 0.0, y: 11.0 }, Point::default(), advance);
        assert_eq!(upstream.offset, downstream.offset);
        assert!(upstream.trailing);
        assert!(!downstream.trailing);
        assert_eq!(
            layout.caret_point(text, upstream, advance),
            Point { x: 2.0, y: 0.0 }
        );
        assert_eq!(
            layout.caret_point(text, downstream, advance),
            Point { x: 0.0, y: 10.0 }
        );
        assert_eq!(layout.visible_lines(Point { x: 0.0, y: 25.0 }), 2..5);
    }

    #[test]
    fn vertical_selection_keeps_the_preferred_column_through_short_lines() {
        let text = "abcdefghij\nx\nabcdefghij";
        let layout = TextAreaLayout::new(
            text,
            Rect::new(0.0, 0.0, 100.0, 20.0),
            10.0,
            TextWrap::NoWrap,
            advance,
            str::len,
        );
        let mut editor = TextEdit::default();
        editor.place_caret(
            text,
            TextPosition {
                offset: 7,
                trailing: false,
            },
            false,
        );
        layout.move_caret(text, &mut editor, TextAreaMotion::Down, true, advance);
        assert_eq!(editor.caret(text), 12);
        layout.move_caret(text, &mut editor, TextAreaMotion::Down, true, advance);
        assert_eq!(editor.selection(text), 7..20);
        let caret = layout.caret_point(text, editor.position(text), advance);
        assert_eq!(layout.keep_visible(Point::default(), caret).y, 10.0);
        assert_eq!(
            editor.apply_multiline(text, EditAction::Insert("甲\r\n乙")),
            Some("abcdefg甲\n乙hij".into())
        );
        assert_eq!(
            TextEdit::default().apply("", EditAction::Insert("甲\r\n乙")),
            Some("甲乙".into())
        );
    }
}
