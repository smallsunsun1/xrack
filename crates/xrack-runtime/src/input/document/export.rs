//! A small interoperable HTML fragment, independent of the native clipboard.
//! The serializer emits known tags only. It never passes input markup through.
use super::{StyledText, TextStyle};
use std::{fmt::Write, ops::Range};

#[derive(Clone, Copy, Default)]
struct HtmlImages<'a> {
    sources: &'a [(usize, String)],
    png: bool,
    missing_alt: &'static str,
}

impl StyledText {
    /// Export the visible text, inline marks, RGB colors and portable links.
    /// File paths and application actions remain ordinary, inert labels.
    pub fn to_html(&self) -> String {
        self.serialize_html(0..self.text().len(), HtmlImages::default())
    }

    /// Export only application-approved references. Original import locations
    /// never become clipboard or export URLs implicitly. File hosts can return
    /// a relative asset name. Self-contained documents can supply PNG data.
    pub fn to_markup_with_images(
        &self,
        format: super::DocumentMarkup,
        mut name: impl FnMut(&crate::InlineImage) -> Result<String, String>,
    ) -> Result<String, super::DocumentError> {
        use super::{DocumentError, DocumentMarkup};
        if self.inline_images().is_empty() {
            return Ok(match format {
                DocumentMarkup::Html => self.to_html(),
                DocumentMarkup::Markdown => self.to_markdown(),
            });
        }
        let mut sources = Vec::with_capacity(self.inline_images().len());
        for item in self.inline_images() {
            let value = name(&item.image).map_err(DocumentError::Image)?;
            if !image_reference(&value) {
                return Err(DocumentError::Markup("unsupported exported image source"));
            }
            sources.push((item.start, value));
        }
        let references = sources
            .iter()
            .zip(self.inline_images())
            .map(|((_, name), item)| (name.as_str(), item.image.source()))
            .collect::<std::collections::HashMap<_, _>>();
        if sources
            .iter()
            .zip(self.inline_images())
            .any(|((_, name), item)| {
                references.get(&name[..]).copied() != Some(item.image.source())
            })
        {
            return Err(DocumentError::Markup(
                "one image source refers to different assets",
            ));
        }
        if format == DocumentMarkup::Markdown
            && let Some(text) = self.native_markdown(&sources)
            && Self::from_markdown_with_inline_images(&text, |name| {
                references
                    .get(name)
                    .map(|img| crate::ImageAsset::from((**img).clone()))
                    .ok_or_else(|| "unmapped Markdown image".into())
            })
            .is_ok_and(|doc| doc == *self)
        {
            return Ok(text);
        }
        let html = self.serialize_html(
            0..self.text().len(),
            HtmlImages {
                sources: &sources,
                ..Default::default()
            },
        );
        Ok(if format == DocumentMarkup::Markdown {
            format!("<div>{html}</div>")
        } else {
            html
        })
    }

    /// Both endpoints must be committed UTF-8 grapheme boundaries.
    pub fn html_fragment(&self, range: Range<usize>) -> Option<String> {
        self.checked_fragment(range, HtmlImages::default())
    }

    /// A host may supply base64 PNG data for selected inline images.
    /// Keys are absolute byte offsets. No URI from source markup survives.
    #[doc(hidden)]
    pub fn html_fragment_with_png(
        &self,
        range: Range<usize>,
        images: &[(usize, String)],
    ) -> Option<String> {
        self.checked_fragment(
            range,
            HtmlImages {
                sources: images,
                png: true,
                missing_alt: crate::INLINE_OBJECT,
            },
        )
    }

    fn checked_fragment(&self, range: Range<usize>, pictures: HtmlImages<'_>) -> Option<String> {
        self.text().get(range.clone())?;
        let images = pictures.sources;
        if images.windows(2).any(|pair| pair[0].0 >= pair[1].0)
            || images.iter().any(|(at, data)| {
                !range.contains(at) || self.inline_image_at(*at).is_none() || !png_payload(data)
            })
        {
            return None;
        }
        if [range.start, range.end]
            .iter()
            .any(|&i| crate::floor_grapheme_boundary(self.text(), i) != i)
        {
            return None;
        }
        Some(self.serialize_html(range, pictures))
    }

    fn serialize_html(&self, range: Range<usize>, images: HtmlImages<'_>) -> String {
        if range.is_empty() && self.paragraphs().is_empty() && self.anchors().is_empty() {
            return String::new();
        }
        // A cross-paragraph anchor is kept as one inline link. Do not
        // duplicate an unbounded URL for each newline in its label.
        let blocks = self
            .paragraphs()
            .iter()
            .any(|p| p.start <= range.end && p.end >= range.start)
            && !self.links().iter().any(|link| {
                link.start < range.end
                    && link.end > range.start
                    && self.text()[link.start..link.end].contains(['\r', '\n'])
            });
        if blocks {
            let mut out = String::new();
            self.write_blocks(range, 0, &mut out, images);
            return out;
        }
        let mut out = String::from("<span style=\"white-space:pre-wrap\">");
        self.write_inline(range, &mut out, images);
        out.push_str("</span>");
        out
    }

    fn write_blocks(
        &self,
        range: Range<usize>,
        depth: u8,
        out: &mut String,
        images: HtmlImages<'_>,
    ) {
        let mut lists = HtmlLists::default();
        let mut after_table = false;
        let mut through = None;
        let mut quotes = 0;
        for line in super::paragraph_ranges(&self.text()[range.clone()]) {
            let line = range.start + line.start..range.start + line.end;
            if through.is_some_and(|end| line.start <= end) {
                continue;
            }
            let style = self.paragraph_style_at(line.start);
            let complete = |at| {
                self.table_range_at(at)
                    .is_some_and(|grid| range.start <= grid.start && range.end >= grid.end)
            };
            // A full table supplies the empty leading and trailing
            // insertion points. Emit explicit paragraphs only for
            // authored text or extra blank lines at those edges.
            if depth == 0
                && line.is_empty()
                && style == crate::ParagraphStyle::default()
                && line.start == range.start
                && complete(line.end.saturating_add(1))
            {
                continue;
            }
            if style.cell.is_some_and(|c| c.depth >= depth)
                && complete(line.start)
                && let Some(cells) = self.table_at(line.start)
                && let Some(anchor) = cells.last()
            {
                lists.close(out, 0);
                for _ in 0..quotes {
                    out.push_str("</blockquote>");
                }
                quotes = 0;
                self.write_table_group(cells, out, images);
                through = Some(anchor.end);
                after_table = true;
                continue;
            }
            if std::mem::take(&mut after_table)
                && (crate::ParagraphStyle {
                    cell: style.cell,
                    ..Default::default()
                }) == style
            {
                if !line.is_empty() {
                    out.push_str("<span style=\"white-space:pre-wrap\">");
                    self.write_inline(line, out, images);
                    out.push_str("</span>");
                }
                continue;
            }
            if quotes != style.quote_depth {
                lists.close(out, 0);
                for _ in style.quote_depth..quotes {
                    out.push_str("</blockquote>");
                }
                for depth in quotes..style.quote_depth {
                    out.push_str(if depth == 0 {
                        "<blockquote style=\"margin-top:0px;margin-bottom:0px\">"
                    } else {
                        "<blockquote style=\"margin-top:0px;margin-bottom:0px;margin-right:0px\">"
                    });
                }
                quotes = style.quote_depth;
            }
            if style.rule && line.is_empty() {
                lists.close(out, 0);
                match style.rule_width {
                    crate::TableWidth::Auto => out.push_str("<hr>"),
                    crate::TableWidth::Pixels(n) => {
                        let _ = write!(out, "<hr width=\"{n}\">");
                    }
                    crate::TableWidth::Percent(n) => {
                        let _ = write!(out, "<hr width=\"{}%\">", f64::from(n) / 100.);
                    }
                }
                continue;
            }
            let tag = if let Some(item) = style.list {
                lists.item(out, item, style.list_style, self.list_marker_at(line.start));
                "li"
            } else {
                lists.close(out, 0);
                match style.heading.map(|level| level.number()) {
                    Some(1) => "h1",
                    Some(2) => "h2",
                    Some(3) => "h3",
                    Some(4) => "h4",
                    Some(5) => "h5",
                    Some(6) => "h6",
                    _ => "p",
                }
            };
            Self::open_tag(out, tag, style, None, line.is_empty());
            self.write_inline(line, out, images);
            if style.list.is_none() {
                let _ = write!(out, "</{tag}>");
            }
        }
        lists.close(out, 0);
        for _ in 0..quotes {
            out.push_str("</blockquote>");
        }
    }

    fn write_table_group(
        &self,
        cells: &[crate::StyledParagraph],
        out: &mut String,
        images: HtmlImages<'_>,
    ) {
        let mut current = 0;
        for p in cells {
            let Some(cell) = p.style.cell else { return };
            if cell.index() == 0 {
                write_table(out, cell.table);
                out.push_str("<tr>");
            }
            for _ in current..cell.row {
                out.push_str("</tr><tr>");
            }
            current = cell.row;
            let tag = if cell.header { "th" } else { "td" };
            let style = crate::ParagraphStyle {
                background: cell.format.background,
                ..Default::default()
            };
            Self::open_tag(out, tag, style, Some(cell), false);
            self.write_blocks(p.start..p.end, cell.depth + 1, out, images);
            let _ = write!(out, "</{tag}>");
            if cell.index() + 1 == cell.count() {
                out.push_str("</tr>");
                for _ in cell.row + 1..cell.rows {
                    out.push_str("<tr></tr>");
                }
                out.push_str("</table>");
            }
        }
    }

    fn open_tag(
        out: &mut String,
        tag: &str,
        style: crate::ParagraphStyle,
        cell: Option<crate::TableCell>,
        empty: bool,
    ) {
        let _ = write!(out, "<{tag}");
        if let Some(meta) = cell {
            table_width(out, meta.format.width);
            if meta.column_span > 1 {
                let _ = write!(out, " colspan=\"{}\"", meta.column_span);
            }
            if meta.row_span > 1 {
                let _ = write!(out, " rowspan=\"{}\"", meta.row_span);
            }
        }
        if let Some(direction) = style.direction {
            out.push_str(match direction {
                crate::LayoutDirection::LeftToRight => " dir=\"ltr\"",
                crate::LayoutDirection::RightToLeft => " dir=\"rtl\"",
            });
        }
        if let Some(crate::ListItem {
            kind: crate::ListKind::Task { checked },
            ..
        }) = style.list
        {
            out.push_str(if checked {
                " class=\"checked\""
            } else {
                " class=\"unchecked\""
            });
        }
        out.push_str(" style=\"margin:0;white-space:pre");
        if !style.no_wrap {
            out.push_str("-wrap");
        }
        page_policy(out, style.page_breaks);
        if empty {
            out.push_str(";-qt-paragraph-type:empty");
        }
        if let Some(meta) = cell {
            let f = meta.format;
            if f.vertical != crate::TextVerticalAlignment::Top {
                let _ = write!(out, ";vertical-align:{}", vertical(f.vertical));
            }
            if f.borders.iter().all(|edge| *edge == f.borders[0]) {
                border_style(out, "", f.borders[0]);
            } else {
                for (key, edge) in ["-top", "-right", "-bottom", "-left"]
                    .into_iter()
                    .zip(f.borders)
                {
                    border_style(out, key, edge);
                }
            }
            if let Some([t, r, b, l]) = f.padding {
                let _ = write!(
                    out,
                    ";padding:{}px {}px {}px {}px",
                    t.pixels(),
                    r.pixels(),
                    b.pixels(),
                    l.pixels()
                );
            }
        }
        for (side, space) in [
            ("top", style.space_before),
            ("bottom", style.space_after),
            ("left", style.margin_left),
            ("right", style.margin_right),
        ] {
            if space.pixels() > 0. {
                let _ = write!(out, ";margin-{side}:{}px", space.pixels());
            }
        }
        if style.first_line_indent.pixels() != 0. {
            let _ = write!(out, ";text-indent:{}px", style.first_line_indent.pixels());
        }
        match style.line_height {
            crate::ParagraphLineHeight::Natural => {}
            crate::ParagraphLineHeight::Fixed(height) => {
                let _ = write!(out, ";line-height:{}px", height.pixels());
            }
            crate::ParagraphLineHeight::Multiple(scale) => {
                let _ = write!(out, ";line-height:{}%", f64::from(scale.units()) / 10.);
            }
        }
        if let Some(background) = style.background {
            out.push_str(";background-color:");
            css_color(out, background);
        }
        if let Some(alignment) = style.alignment {
            use crate::TextHorizontalAlignment::*;
            let name = match alignment {
                Left => "left",
                Center => "center",
                Right => "right",
                Start => "start",
                End => "end",
                Justify => "justify",
            };
            if matches!(alignment, Start | End) {
                let _ = write!(out, ";text-align:{name}");
            } else {
                let _ = write!(out, "\" align=\"{name}");
            }
        }
        out.push_str("\">");
    }

    fn write_inline(&self, range: Range<usize>, out: &mut String, images: HtmlImages<'_>) {
        let mut active = None;
        let mut anchor = false;
        let start = self.anchors().partition_point(|a| a.start < range.start);
        let mut targets = self.anchors()[start..].iter().peekable();
        let end = range.end;
        for (part, style, link) in self.spans(range) {
            // A single link may span many changes of style. Keep it whole
            // so copying it cannot accidentally amplify a long destination.
            if active != link {
                if anchor {
                    out.push_str("</a>");
                }
                active = link;
                anchor = false;
                if let Some(link) = link.filter(|l| portable_href(&l.href)) {
                    out.push_str("<a href=\"");
                    escape(out, &link.href);
                    // Marks are explicit per run. Do not let the reader add
                    // an underline to every span of a mixed or plain link.
                    out.push_str("\" style=\"text-decoration:none\">");
                    anchor = true;
                }
            }
            while let Some(point) = targets.next_if(|point| point.start == part.start) {
                write_target(out, point, anchor);
            }
            write_span(out, style, |out| {
                if let Some(image) = self.inline_image_at(part.start) {
                    if let Ok(i) = images
                        .sources
                        .binary_search_by_key(&part.start, |entry| entry.0)
                    {
                        out.push_str("<img src=\"");
                        if images.png {
                            out.push_str("data:image/png;base64,");
                        }
                        escape(out, &images.sources[i].1);
                        out.push('"');
                        let natural = crate::ImageAsset::from(image.source().clone()).size();
                        if [image.width(), image.height()] != natural.map(|v| v as f32) {
                            let _ = write!(
                                out,
                                " width=\"{}\" height=\"{}\"",
                                image.width(),
                                image.height()
                            );
                        }
                        out.push_str(" alt=\"");
                        escape(out, image.alt());
                        if image.alignment().is_some() || image.float().is_some() {
                            out.push_str("\" style=\"");
                            if let Some(align) = image.alignment() {
                                let _ = write!(out, "vertical-align:{}", vertical(align));
                                if image.float().is_some() {
                                    out.push(';');
                                }
                            }
                            if let Some(side) = image.float() {
                                let _ = write!(out, "float:{}", side.css());
                            }
                        }
                        out.push_str("\" />");
                    } else {
                        escape(out, image.alt_or(images.missing_alt));
                    }
                } else {
                    let mut from = part.start;
                    while let Some(point) = targets.next_if(|point| point.start < part.end) {
                        escape(out, &self.text()[from..point.start]);
                        write_target(out, point, anchor);
                        from = point.start;
                    }
                    escape(out, &self.text()[from..part.end]);
                }
            });
        }
        if anchor {
            out.push_str("</a>");
        }
        if end == self.text().len() || self.text()[end..].starts_with(['\n', '\r', '\u{2029}']) {
            for point in targets.take_while(|point| point.start == end) {
                write_target(out, point, false);
            }
        }
    }
}

// A target inside a link must not nest an <a> or split its destination.
fn write_target(out: &mut String, point: &crate::StyledAnchor, in_link: bool) {
    out.push_str(if in_link { "<span id=\"" } else { "<a name=\"" });
    escape(out, &point.name);
    out.push_str(if in_link { "\"></span>" } else { "\"></a>" });
}

/// Keep the parent li open until its nested list is complete. A fragment
/// cut from the middle of a list begins at its current displayed number.
#[derive(Default)]
struct HtmlLists(Vec<(u8, bool, crate::ListStyle)>);
impl HtmlLists {
    fn close(&mut self, out: &mut String, depth: u8) {
        while self.0.last().is_some_and(|(level, ..)| *level > depth) {
            if let Some((_, ordered, _)) = self.0.pop() {
                out.push_str(if ordered { "</li></ol>" } else { "</li></ul>" });
            }
        }
    }

    fn item(
        &mut self,
        out: &mut String,
        item: crate::ListItem,
        style: crate::ListStyle,
        marker: Option<crate::ListMarker>,
    ) {
        let ordered = matches!(item.kind, crate::ListKind::Numbered { .. });
        self.close(out, item.depth);
        if let Some(&(depth, previous, old)) = self.0.last()
            && depth == item.depth
        {
            if previous == ordered
                && old == style
                && !matches!(item.kind, crate::ListKind::Numbered { start: Some(_) })
            {
                out.push_str("</li>");
                return;
            }
            self.close(out, depth.saturating_sub(1));
        }
        if ordered
            && let Some(crate::ListMarker::Numbered(number) | crate::ListMarker::Styled(_, number)) =
                marker
        {
            let _ = write!(out, "<ol start=\"{number}\"");
        } else {
            out.push_str("<ul");
        }
        if let Some(name) = style.html() {
            let _ = write!(out, " type=\"{name}\"");
        }
        let _ = write!(out, " style=\"margin:0;-qt-list-indent:{}\">", item.depth);
        self.0.push((item.depth, ordered, style));
    }
}

pub(super) fn portable_href(value: &str) -> bool {
    if value.trim() != value || value.contains(char::is_control) || value.contains('\\') {
        return false;
    }
    if value.starts_with('#') {
        return true;
    }
    url::Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https" | "mailto")
            && url.username().is_empty()
            && url.password().is_none()
    })
}

fn png_payload(data: &str) -> bool {
    !data.is_empty()
        && data
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
}
fn image_reference(source: &str) -> bool {
    if let Some(payload) = source.strip_prefix("data:image/png;base64,") {
        return png_payload(payload);
    }
    if source.is_empty()
        || source.trim() != source
        || source.contains(char::is_control)
        || source.starts_with('/')
        || source.contains('\\')
    {
        return false;
    }
    if let Ok(parsed) = url::Url::parse(source) {
        return matches!(parsed.scheme(), "https" | "asset")
            && parsed.username().is_empty()
            && parsed.password().is_none();
    }
    !source.contains(':') && !source.split('/').any(|part| part == "..")
}

fn escape(out: &mut String, value: &str) {
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push_str("<br>");
            }
            '\n' | '\u{2028}' => out.push_str("<br>"),
            '\0' => out.push('\u{fffd}'),
            _ => out.push(ch),
        }
    }
}

fn table_width(out: &mut String, width: crate::TableWidth) {
    match width {
        crate::TableWidth::Auto => {}
        crate::TableWidth::Pixels(px) => {
            let _ = write!(out, " width=\"{px}\"");
        }
        crate::TableWidth::Percent(v) => {
            let _ = write!(out, " width=\"{}%\"", f64::from(v) / 100.);
        }
    }
}

fn border_style(out: &mut String, side: &str, border: crate::TableBorder) {
    if let Some(width) = border.width {
        let _ = write!(out, ";border{side}-width:{}px", width.pixels());
    }
    if let Some(style) = border.style {
        let _ = write!(out, ";border{side}-style:{}", style.css());
    }
    if let Some(ink) = border.color {
        let _ = write!(out, ";border{side}-color:");
        css_color(out, ink);
    }
}

fn vertical(v: crate::TextVerticalAlignment) -> &'static str {
    match v {
        crate::TextVerticalAlignment::Top => "top",
        crate::TextVerticalAlignment::Center => "middle",
        crate::TextVerticalAlignment::Bottom => "bottom",
    }
}

fn page_policy(out: &mut String, policy: crate::PageBreaks) {
    if policy.before {
        out.push_str(";page-break-before:always");
    }
    if policy.after {
        out.push_str(";page-break-after:always");
    }
}

fn write_table(out: &mut String, table: crate::TableFormat) {
    let mode = if table.collapsed {
        "collapse"
    } else {
        "separate"
    };
    out.push_str("<table");
    // Rich text consumers read table dimensions from the HTML attributes.
    // The CSS alone is not sufficient, including for percentage widths.
    table_width(out, table.width);
    if table.spacing.pixels() > 0. || table.collapsed {
        let _ = write!(out, " cellspacing=\"{}\"", table.spacing.pixels());
    }
    if let Some(pad) = table.padding {
        let _ = write!(out, " cellpadding=\"{}\"", pad.pixels());
    }
    let _ = write!(out, " style=\"border-collapse:{mode}");
    if let Some(side) = table.float {
        let _ = write!(out, ";float:{}", side.css());
    }
    page_policy(out, table.page_breaks);
    border_style(out, "", table.border);
    if table.spacing.pixels() > 0. {
        let _ = write!(out, ";border-spacing:{}px", table.spacing.pixels());
    }
    if let Some(pad) = table.padding {
        let _ = write!(out, ";padding:{}px", pad.pixels());
    }
    out.push_str("\">");
}

fn css_color(out: &mut String, color: crate::Color) {
    if color.0 as u8 == 255 {
        let _ = write!(out, "#{:06x}", color.0 >> 8);
    } else {
        let _ = write!(out, "#{:08x}", color.0);
    }
}

fn write_span(out: &mut String, style: TextStyle, content: impl FnOnce(&mut String)) {
    let marks = [
        (style.bold && style.font_weight.is_none(), "<b>", "</b>"),
        (style.italic, "<i>", "</i>"),
        (style.underline, "<u>", "</u>"),
        (style.strikethrough, "<s>", "</s>"),
        (style.monospace, "<code>", "</code>"),
        (
            style.baseline == crate::TextBaseline::Subscript,
            "<sub>",
            "</sub>",
        ),
        (
            style.baseline == crate::TextBaseline::Superscript,
            "<sup>",
            "</sup>",
        ),
    ];
    for (on, start, _) in marks {
        if on {
            out.push_str(start);
        }
    }
    let has_css = style.color.is_some()
        || style.background.is_some()
        || style.font_family.is_some()
        || style.font_size.is_some()
        || style.word_spacing.is_some()
        || style.letter_spacing.is_some()
        || style.font_weight.is_some()
        || style.font_features.is_some()
        || style.font_variations.is_some()
        || style.font_scale.is_some()
        || style.overline
        || style.transform != crate::TextTransform::None;
    if has_css {
        out.push_str("<span style=\"");
        if let Some(color) = style.color {
            out.push_str("color:");
            css_color(out, color);
        }
        if let Some(background) = style.background {
            if style.color.is_some() {
                out.push(';');
            }
            out.push_str("background-color:");
            css_color(out, background);
        }
        if let Some(family) = &style.font_family {
            if style.color.is_some() || style.background.is_some() {
                out.push(';');
            }
            out.push_str("font-family:'");
            escape(out, family.as_str());
            out.push('\'');
        }
        if let Some(size) = style.font_size {
            if style.color.is_some() || style.background.is_some() || style.font_family.is_some() {
                out.push(';');
            }
            let _ = write!(out, "font-size:{}px", size.pixels());
        }
        let mut write_css = |name: &str, text: String| {
            if !out.ends_with('"') {
                out.push(';');
            }
            out.push_str(name);
            out.push(':');
            if text.is_empty() {
                out.push_str("normal");
            } else {
                escape(out, &text);
            }
        };
        if style.overline {
            let mut lines = String::from("overline");
            if style.underline {
                lines.push_str(" underline");
            }
            if style.strikethrough {
                lines.push_str(" line-through");
            }
            write_css("text-decoration", lines);
        }
        if style.transform != crate::TextTransform::None {
            write_css("text-transform", style.transform.css().into());
        }
        if let Some(v) = style.font_scale {
            // Preserve the relative size in consumers that understand named
            // steps but ignore a percentage font size.
            let size = match v.units() {
                833 => "small".into(),
                1000 => "medium".into(),
                1200 => "large".into(),
                1500 => "x-large".into(),
                2000 => "xx-large".into(),
                _ => format!("{}%", f64::from(v.units()) / 10.),
            };
            write_css("font-size", size);
        }
        if let Some(v) = style.font_weight {
            write_css("font-weight", v.value().to_string());
        }
        if let Some(v) = style.letter_spacing {
            write_css("letter-spacing", format!("{}px", v.pixels()));
        }
        if let Some(v) = style.word_spacing {
            write_css("word-spacing", format!("{}px", v.pixels()));
        }
        if let Some(settings) = style.font_features.as_ref() {
            for (key, flag) in settings.settings() {
                let enabled = *flag != 0;
                match key {
                    b"kern" => write_css(
                        "font-kerning",
                        if enabled { "normal" } else { "none" }.into(),
                    ),
                    b"smcp" => write_css(
                        "font-variant",
                        if enabled { "small-caps" } else { "normal" }.into(),
                    ),
                    _ => {}
                }
            }
            write_css("font-feature-settings", settings.to_string());
        }
        if let Some(axes) = style.font_variations.as_ref() {
            write_css("font-variation-settings", axes.to_string());
        }
        out.push_str("\">");
    }
    content(out);
    if has_css {
        out.push_str("</span>");
    }
    for (on, _, end) in marks.into_iter().rev() {
        if on {
            out.push_str(end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, StyledLink, StyledRun};
    use std::borrow::Cow;

    #[test]
    fn html_keeps_one_anchor_across_marks_whitespace_and_graphemes() {
        let value = "  北👩‍💻e\u{301}  阿\n\tcentre  ";
        let start = "  ".len();
        let split = "  北".len();
        let end = value.find("  阿").unwrap();
        let marks = TextStyle {
            bold: true,
            italic: true,
            underline: true,
            monospace: true,
            strikethrough: true,
            color: Some(Color(0x2317aaff)),
            background: Some(Color(0xfce6c3ff)),
            ..Default::default()
        };
        let source = StyledText::from_parts(
            value,
            vec![
                StyledRun {
                    start,
                    end: split,
                    style: marks,
                },
                StyledRun {
                    start: split,
                    end,
                    style: TextStyle {
                        bold: true,
                        ..Default::default()
                    },
                },
            ],
            vec![StyledLink {
                start,
                end,
                href: Cow::Borrowed("https://example.test/?a=1&b=2"),
            }],
        )
        .unwrap();
        let html = source.to_html();
        assert_eq!(html.matches("<a href=").count(), 1);
        assert!(html.contains("#2317aa") && html.contains("&amp;b=2"));
        assert_eq!(StyledText::from_html(&html).unwrap(), source);
        let sub = source.html_fragment(split..end).unwrap();
        assert_eq!(
            StyledText::from_html(&sub).unwrap(),
            source.clipped(split..end)
        );
        assert!(source.html_fragment(start..split + 1).is_none());
        assert!(source.html_fragment(split + "👩".len()..end).is_none());
        assert!(source.html_fragment(0..usize::MAX).is_none());
        assert_eq!(source.html_fragment(start..start).as_deref(), Some(""));
    }

    #[test]
    fn html_never_promotes_literal_markup_or_private_links_to_active_content() {
        let label = "<img src=x onerror=run()> \"quoted\" & '文字'";
        for href in [
            "javascript:hello()",
            "data:text/html,no",
            "file:///note",
            "internal:open",
            "//example.test/a",
            "../private",
            "https://admin:pw@example.test",
            "https://example.test\nmore",
            "\\bad",
        ] {
            let doc = StyledText::from_parts(
                label,
                vec![],
                vec![StyledLink {
                    start: 0,
                    end: label.len(),
                    href: href.to_owned().into(),
                }],
            )
            .unwrap();
            let html = doc.to_html();
            assert!(
                !html.contains("<img") && !html.contains("<a "),
                "unsafe export {html}"
            );
            let imported = StyledText::from_html(&html).unwrap();
            assert_eq!(imported.text(), label);
            assert!(imported.links().is_empty());
        }
        for href in [
            "#road",
            "mailto:hello@example.test",
            "https://example.test/\"onclick=\"bad",
        ] {
            let doc = StyledText::from_parts(
                label,
                vec![],
                vec![StyledLink {
                    start: 0,
                    end: label.len(),
                    href: href.to_owned().into(),
                }],
            )
            .unwrap();
            let html = doc.to_html();
            assert!(!html.contains("\"onclick="));
            assert_eq!(StyledText::from_html(&html).unwrap(), doc);
        }
    }
}
