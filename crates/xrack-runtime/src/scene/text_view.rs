//! Reactive text observations belong to a mounted control, never to a
//! renderer or an IME. Native and interpreted components share this state.
use crate::{Bounds2D, CheckState, Length, Property, SelectionAttribute, StyledText, text_query};
use std::{any::Any, rc::Rc};
use unicode_bidi::{BidiClass, bidi_class};

/// Geometry supplied by the layout engine. Coordinates are local logical
/// pixels and offsets refer to committed UTF-8, including during composition.
pub trait TextPositionMap: Any {
    fn position_at(&self, x: f32, y: f32) -> usize;
    fn position_to_rectangle(&self, offset: usize) -> Bounds2D;
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct TextViewMetrics {
    pub width: f32,
    pub height: f32,
    pub lines: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextViewLink {
    pub bounds: Bounds2D,
    pub href: Rc<str>,
}

#[derive(Clone, Default, PartialEq)]
struct SelectionMarks {
    bold: CheckState,
    italic: CheckState,
    underline: CheckState,
    strikethrough: CheckState,
    overline: CheckState,
    monospace: CheckState,
    superscript: CheckState,
    subscript: CheckState,
    family: SelectionAttribute<Option<crate::FontFamilyName>>,
    size: SelectionAttribute<Option<crate::InlineFontSize>>,
    weight: SelectionAttribute<Option<crate::InlineFontWeight>>,
    tracking: SelectionAttribute<Option<crate::TextDistance>>,
    words: SelectionAttribute<Option<crate::TextDistance>>,
    features: SelectionAttribute<Option<crate::OpenTypeFeatures>>,
    variations: SelectionAttribute<Option<crate::FontVariations>>,
    foreground: SelectionAttribute<Option<crate::Color>>,
    background: SelectionAttribute<Option<crate::Color>>,
}

fn explicit_state<T>(attribute: SelectionAttribute<Option<T>>) -> CheckState {
    match attribute {
        SelectionAttribute::Mixed => CheckState::PartiallyChecked,
        SelectionAttribute::Uniform(Some(_)) => CheckState::Checked,
        _ => CheckState::Unchecked,
    }
}

fn uniform<T>(attribute: SelectionAttribute<Option<T>>) -> Option<T> {
    if let SelectionAttribute::Uniform(value) = attribute {
        value
    } else {
        None
    }
}

impl SelectionMarks {
    fn read(
        document: &StyledText,
        range: std::ops::Range<usize>,
        typing: Option<crate::TextStyle>,
    ) -> Self {
        let mut marks = [SelectionAttribute::Empty; 8];
        let mut weight = SelectionAttribute::Empty;
        let mut tracking = SelectionAttribute::Empty;
        let mut words = SelectionAttribute::Empty;
        let mut features = SelectionAttribute::Empty;
        let mut variations = SelectionAttribute::Empty;
        let mut family = SelectionAttribute::Empty;
        let mut size = SelectionAttribute::Empty;
        let mut foreground = SelectionAttribute::Empty;
        let mut background = SelectionAttribute::Empty;
        let mut collect = |style: crate::TextStyle| {
            weight.include(style.font_weight);
            tracking.include(style.letter_spacing);
            words.include(style.word_spacing);
            features.include(style.font_features);
            variations.include(style.font_variations);
            family.include(style.font_family);
            size.include(style.font_size);
            foreground.include(style.color);
            background.include(style.background);
            let flags = [
                style.bold,
                style.italic,
                style.underline,
                style.strikethrough,
                style.overline,
                style.monospace,
                style.baseline == crate::TextBaseline::Superscript,
                style.baseline == crate::TextBaseline::Subscript,
            ];
            for (mark, flag) in marks.iter_mut().zip(flags) {
                mark.include(flag);
            }
        };
        if let Some(style) = typing.filter(|_| range.is_empty()) {
            collect(style);
        } else {
            document.visit_selected_styles(range, collect);
        }
        let [
            bold,
            italic,
            underline,
            strikethrough,
            overline,
            monospace,
            superscript,
            subscript,
        ] = marks.map(|mark| match mark {
            SelectionAttribute::Empty => CheckState::Unchecked,
            SelectionAttribute::Uniform(value) => value.into(),
            SelectionAttribute::Mixed => CheckState::PartiallyChecked,
        });
        Self {
            weight,
            tracking,
            words,
            features,
            variations,
            family,
            size,
            foreground,
            background,
            bold,
            italic,
            underline,
            strikethrough,
            overline,
            monospace,
            superscript,
            subscript,
        }
    }
}

#[derive(Default)]
pub struct TextView {
    needs: text_query::Requirements,
    bytes: Property<i64>,
    committed: Property<StyledText>,
    display: Property<Rc<str>>,
    preedit: Property<Rc<str>>,
    metrics: Property<TextViewMetrics>,
    cursor: Property<Bounds2D>,
    map: Property<Option<Rc<dyn TextPositionMap>>>,
    links: Property<Rc<[TextViewLink]>>,
    hovered: Property<Rc<str>>,
    selected_link: Property<Rc<str>>,
    marks: Property<SelectionMarks>,
    paragraph: Property<crate::ParagraphStyle>,
    list_marker: Property<Option<crate::ListMarker>>,
}

fn update(value: &Property<Rc<str>>, text: &str) {
    if value.explicit_value().as_deref() != Some(text) {
        value.set(Rc::from(text));
    }
}

impl TextView {
    pub(crate) fn new(needs: text_query::Requirements) -> Self {
        Self {
            needs,
            ..Default::default()
        }
    }

    pub fn observes(&self, mask: text_query::Requirements) -> bool {
        self.needs & mask != 0
    }

    pub fn publish_text(
        &self,
        source: &str,
        styles: Option<&StyledText>,
        display: &str,
        preedit: &str,
        password: bool,
    ) {
        if self.observes(text_query::LENGTH) {
            self.bytes.set_if_changed(source.len() as i64);
        }
        if self.observes(text_query::SOURCE) {
            if password {
                self.committed.set_if_changed(StyledText::default());
            } else if let Some(value) = styles.filter(|value| value.text() == source) {
                self.committed.set_if_changed(value.clone());
            } else if self.committed.explicit_value().is_none_or(|v| {
                v.text() != source
                    || v.run_count() > 0
                    || !v.links().is_empty()
                    || !v.anchors().is_empty()
                    || !v.paragraphs().is_empty()
                    || !v.inline_images().is_empty()
            }) {
                self.committed.set(StyledText::from_plain_text(source));
            }
        }
        if self.observes(text_query::DISPLAY) {
            update(&self.display, display);
        }
        if self.observes(text_query::PREEDIT) {
            update(&self.preedit, if password { "" } else { preedit });
        }
    }

    pub fn publish_metrics(&self, metrics: TextViewMetrics) {
        self.metrics.set_if_changed(metrics);
    }

    pub fn publish_cursor(&self, cursor: Bounds2D) {
        self.cursor.set_if_changed(cursor);
    }

    pub fn publish_map<T: TextPositionMap + PartialEq>(&self, map: T) {
        if let Some(Some(previous)) = self.map.explicit_value()
            && (previous.as_ref() as &dyn Any).downcast_ref::<T>() == Some(&map)
        {
            return;
        }
        self.map.set(Some(Rc::new(map)));
    }

    pub fn clear_map(&self) {
        if self.map.explicit_value().flatten().is_some() {
            self.map.set(None);
        }
    }

    pub fn publish_links(&self, links: Vec<TextViewLink>) {
        if self.links.explicit_value().as_deref() != Some(links.as_slice()) {
            self.links.set(links.into());
        }
    }

    pub fn publish_hovered_link(&self, href: &str) {
        if self.observes(text_query::HOVER) {
            update(&self.hovered, href);
        }
    }

    pub fn publish_formatting(&self, selection: Option<(&StyledText, std::ops::Range<usize>)>) {
        self.publish_formatting_with_typing(selection, None);
    }

    pub fn publish_formatting_with_typing(
        &self,
        selection: Option<(&StyledText, std::ops::Range<usize>)>,
        typing: Option<crate::TextStyle>,
    ) {
        if self.observes(text_query::SELECTION_LINK) {
            let href = selection
                .as_ref()
                .and_then(|(doc, range)| doc.selection_link(range.clone()))
                .unwrap_or_default();
            update(&self.selected_link, href);
        }
        self.marks.set_if_changed(
            selection.map_or_else(SelectionMarks::default, |(doc, range)| {
                SelectionMarks::read(doc, range, typing)
            }),
        );
    }

    pub fn clear(&self) {
        if self.observes(text_query::PARAGRAPH) {
            self.publish_paragraph(Default::default(), None);
        }
        self.publish_text("", None, "", "", false);
        self.publish_cursor(Bounds2D::default());
        self.publish_metrics(TextViewMetrics::default());
        self.clear_map();
        if self.observes(text_query::LINKS) {
            self.publish_links(Vec::new());
        }
        self.publish_hovered_link("");
        if self.observes(text_query::FORMATTING) {
            self.publish_formatting(None);
        }
    }

    pub fn selection_bold(&self) -> CheckState {
        self.marks.get(Default::default).bold
    }

    pub fn publish_paragraph(
        &self,
        style: crate::ParagraphStyle,
        marker: Option<crate::ListMarker>,
    ) {
        self.paragraph.set_if_changed(style);
        self.list_marker.set_if_changed(marker);
    }
    pub fn list_depth(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .list
            .map_or(0, |item| i64::from(item.depth))
    }
    pub fn table_row(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or(-1, |c| c.row.into())
    }
    pub fn table_column(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or(-1, |c| c.column.into())
    }
    pub fn table_rows(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or(0, |c| c.rows.into())
    }
    pub fn table_columns(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or(0, |c| c.columns.into())
    }
    pub fn table_header(&self) -> bool {
        self.paragraph
            .get(Default::default)
            .cell
            .is_some_and(|c| c.header)
    }
    pub fn list_marker(&self) -> String {
        self.list_marker
            .get(Default::default)
            .map(|m| m.to_string())
            .unwrap_or_default()
    }
    pub fn task_checked(&self) -> bool {
        matches!(
            self.list_marker.get(Default::default),
            Some(crate::ListMarker::Task(true))
        )
    }
    pub fn paragraph_alignment(&self) -> crate::TextHorizontalAlignment {
        self.paragraph
            .get(Default::default)
            .alignment
            .unwrap_or_default()
    }
    pub fn paragraph_direction(&self) -> crate::LayoutDirection {
        self.paragraph
            .get(Default::default)
            .direction
            .unwrap_or_default()
    }
    pub fn paragraph_space_before(&self) -> crate::Length {
        crate::Length(
            self.paragraph
                .get(Default::default)
                .space_before
                .pixels()
                .into(),
        )
    }
    pub fn paragraph_margin_left(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.margin_left.pixels().into())
    }
    pub fn paragraph_margin_right(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.margin_right.pixels().into())
    }
    pub fn first_line_indent(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.first_line_indent.pixels().into())
    }
    pub fn paragraph_line_height(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(match p.line_height {
            crate::ParagraphLineHeight::Fixed(sz) => sz.pixels().into(),
            _ => 0.,
        })
    }
    pub fn paragraph_line_height_factor(&self) -> f64 {
        let p = self.paragraph.get(Default::default);
        match p.line_height {
            crate::ParagraphLineHeight::Multiple(scale) => f64::from(scale.units()) / 1000.,
            crate::ParagraphLineHeight::Natural => 1.,
            _ => 0.,
        }
    }
    pub fn quote_depth(&self) -> i64 {
        let p = self.paragraph.get(Default::default);
        i64::from(p.quote_depth)
    }
    pub fn paragraph_background(&self) -> crate::Color {
        let p = self.paragraph.get(Default::default);
        p.background.unwrap_or_default()
    }
    pub fn horizontal_rule(&self) -> bool {
        let p = self.paragraph.get(Default::default);
        p.rule
    }
    pub fn table_depth(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or(0, |c| i64::from(c.depth) + 1)
    }
    pub fn table_cell_vertical_alignment(&self) -> crate::TextVerticalAlignment {
        self.paragraph
            .get(Default::default)
            .cell
            .map_or_else(Default::default, |c| c.format.vertical)
    }
    pub fn table_row_span(&self) -> i64 {
        let p = self.paragraph.get(Default::default);
        p.cell.map_or(0, |c| i64::from(c.row_span))
    }
    pub fn table_column_span(&self) -> i64 {
        let p = self.paragraph.get(Default::default);
        p.cell.map_or(0, |c| i64::from(c.column_span))
    }
    pub fn table_width_percent(&self) -> f64 {
        let p = self.paragraph.get(Default::default);
        p.cell.map_or(0., |c| c.table.width.percent_value())
    }
    pub fn table_preferred_width(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.cell.map_or(0., |c| c.table.width.pixels_value()))
    }
    pub fn table_column_width(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.cell.map_or(0., |c| c.format.width.pixels_value()))
    }
    pub fn table_column_width_percent(&self) -> f64 {
        let p = self.paragraph.get(Default::default);
        p.cell.map_or(0., |c| c.format.width.percent_value())
    }
    pub fn table_cell_spacing(&self) -> crate::Length {
        let p = self.paragraph.get(Default::default);
        crate::Length(p.cell.map_or(0., |c| f64::from(c.table.gap())))
    }
    pub fn selection_font_weight(&self) -> i64 {
        uniform(self.marks.get(Default::default).weight).map_or(0, |n| i64::from(n.value()))
    }
    pub fn selection_font_weight_state(&self) -> crate::CheckState {
        explicit_state(self.marks.get(Default::default).weight)
    }
    pub fn selection_letter_spacing(&self) -> crate::Length {
        uniform(self.marks.get(Default::default).tracking)
            .map_or(crate::Length(0.), |d| crate::Length(d.pixels().into()))
    }
    pub fn selection_letter_spacing_state(&self) -> crate::CheckState {
        explicit_state(self.marks.get(Default::default).tracking)
    }
    pub fn selection_word_spacing(&self) -> crate::Length {
        uniform(self.marks.get(Default::default).words)
            .map_or(crate::Length(0.), |d| crate::Length(d.pixels().into()))
    }
    pub fn selection_word_spacing_state(&self) -> crate::CheckState {
        explicit_state(self.marks.get(Default::default).words)
    }
    pub fn selection_font_features(&self) -> String {
        uniform(self.marks.get(Default::default).features)
            .map_or_else(String::new, |s| s.to_string())
    }
    pub fn selection_font_features_state(&self) -> crate::CheckState {
        explicit_state(self.marks.get(Default::default).features)
    }
    pub fn selection_font_variations(&self) -> String {
        uniform(self.marks.get(Default::default).variations)
            .map_or_else(String::new, |s| s.to_string())
    }
    pub fn selection_font_variations_state(&self) -> crate::CheckState {
        explicit_state(self.marks.get(Default::default).variations)
    }
    pub fn paragraph_space_after(&self) -> crate::Length {
        crate::Length(
            self.paragraph
                .get(Default::default)
                .space_after
                .pixels()
                .into(),
        )
    }
    pub fn heading_level(&self) -> i64 {
        self.paragraph
            .get(Default::default)
            .heading
            .map_or(0, |level| i64::from(level.number()))
    }
    pub fn selection_italic(&self) -> CheckState {
        self.marks.get(Default::default).italic
    }
    pub fn selection_underline(&self) -> CheckState {
        self.marks.get(Default::default).underline
    }
    pub fn selection_overline(&self) -> CheckState {
        self.marks.get(Default::default).overline
    }
    pub fn selection_strikethrough(&self) -> CheckState {
        self.marks.get(Default::default).strikethrough
    }
    pub fn selection_monospace(&self) -> CheckState {
        self.marks.get(Default::default).monospace
    }
    pub fn selection_superscript(&self) -> CheckState {
        self.marks.get(Default::default).superscript
    }
    pub fn selection_subscript(&self) -> CheckState {
        self.marks.get(Default::default).subscript
    }

    pub fn selection_link(&self) -> String {
        self.selected_link.get(Default::default).to_string()
    }
    pub fn selection_font_family(&self) -> String {
        uniform(self.marks.get(Default::default).family)
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default()
    }
    pub fn selection_font_size(&self) -> Length {
        Length(uniform(self.marks.get(Default::default).size).map_or(0., |v| v.pixels().into()))
    }
    pub fn selection_text_color(&self) -> crate::Color {
        uniform(self.marks.get(Default::default).foreground).unwrap_or_default()
    }
    pub fn selection_text_background(&self) -> crate::Color {
        uniform(self.marks.get(Default::default).background).unwrap_or_default()
    }
    pub fn selection_font_family_state(&self) -> CheckState {
        explicit_state(self.marks.get(Default::default).family)
    }
    pub fn selection_font_size_state(&self) -> CheckState {
        explicit_state(self.marks.get(Default::default).size)
    }
    pub fn selection_text_color_state(&self) -> CheckState {
        explicit_state(self.marks.get(Default::default).foreground)
    }
    pub fn selection_text_background_state(&self) -> CheckState {
        explicit_state(self.marks.get(Default::default).background)
    }

    pub fn text_length(&self) -> i64 {
        self.bytes.get(|| 0)
    }
    pub fn display_text(&self) -> String {
        self.display.get(Default::default).to_string()
    }
    pub fn preedit_text(&self) -> String {
        self.preedit.get(Default::default).to_string()
    }
    pub fn content_width(&self) -> Length {
        Length(self.metrics.get(Default::default).width.into())
    }
    pub fn content_height(&self) -> Length {
        Length(self.metrics.get(Default::default).height.into())
    }
    pub fn line_count(&self) -> i64 {
        self.metrics.get(Default::default).lines as i64
    }
    pub fn truncated(&self) -> bool {
        self.metrics.get(Default::default).truncated
    }
    pub fn cursor_rectangle(&self) -> Bounds2D {
        self.cursor.get(Default::default)
    }
    pub fn hovered_link(&self) -> String {
        self.hovered.get(Default::default).to_string()
    }
    pub fn link_at(&self, x: Length, y: Length) -> String {
        self.links
            .get(Default::default)
            .iter()
            .find(|link| {
                let (min, max) = (link.bounds.min(), link.bounds.max());
                x.0 >= min.x.0 && x.0 < max.x.0 && y.0 >= min.y.0 && y.0 < max.y.0
            })
            .map(|link| link.href.to_string())
            .unwrap_or_default()
    }
    pub fn position_at(&self, x: Length, y: Length) -> i64 {
        if !x.0.is_finite() || !y.0.is_finite() {
            return -1;
        }
        self.map
            .get(|| None)
            .map_or(-1, |map| map.position_at(x.0 as f32, y.0 as f32) as i64)
    }
    pub fn position_to_rectangle(&self, offset: i64) -> Bounds2D {
        let offset = usize::try_from(offset.max(0)).unwrap_or(usize::MAX);
        self.map
            .get(|| None)
            .map_or_else(Bounds2D::default, |map| map.position_to_rectangle(offset))
    }

    fn read_range<T>(
        &self,
        a: i64,
        b: i64,
        f: impl FnOnce(&StyledText, std::ops::Range<usize>) -> T,
    ) -> T {
        let value = self.committed.get(Default::default);
        let text = value.text();
        let clamp = |i: i64| {
            crate::floor_grapheme_boundary(text, usize::try_from(i.max(0)).unwrap_or(usize::MAX))
        };
        f(&value, clamp(a.min(b))..clamp(a.max(b)))
    }

    pub fn get_text(&self, start: i64, end: i64) -> String {
        self.read_range(start, end, |value, range| value.text()[range].to_owned())
    }
    pub fn get_formatted_text(&self, start: i64, end: i64) -> StyledText {
        self.read_range(start, end, StyledText::clipped)
    }
    pub fn is_right_to_left(&self, start: i64, end: i64) -> bool {
        self.read_range(start, end, |value, range| {
            value.text()[range]
                .chars()
                .find_map(|c| match bidi_class(c) {
                    BidiClass::R | BidiClass::AL => Some(true),
                    BidiClass::L => Some(false),
                    _ => None,
                })
                .unwrap_or(false)
        })
    }
}
