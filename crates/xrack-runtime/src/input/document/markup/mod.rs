//! Import a deliberately small set of document semantics. HTML is tokenized
//! into text and style annotations. No browser, scripts or automatic resource
//! loading are involved. The application owns the image resolver.
mod resources;
use super::super::styled_text::Markdown;
use super::css;
use super::{DocumentBlockKind, DocumentError, ImageAsset, RichDocument, StyledText, TextStyle};
use html5gum::{StartTag, Token, Tokenizer};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
pub use resources::{
    DocumentImageRequest, DocumentImages, DocumentImport, DocumentMarkup, DocumentResources,
};
use std::collections::HashMap;

const DEPTH: usize = 128;
const CLIPBOARD_IMAGES: usize = 128;
type Result<T> = std::result::Result<T, DocumentError>;
use DocumentError::Markup;

impl RichDocument {
    /// Import Markdown, including safe HTML fragments and referenced images.
    /// Pictures are standalone blocks. Resolve distinct sources in first-use order
    /// only after all markup has been validated.
    pub fn from_markdown_with_images(
        source: &str,
        mut resolve: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Result<Self> {
        DocumentImport::parse(source, DocumentMarkup::Markdown, DocumentImages::Blocks)?
            .source_keys()?
            .document(|key| resolve(key))
    }
    /// Import an HTML document or fragment using the same block model and
    /// resource policy as Markdown. Unsupported markup fails explicitly.
    pub fn from_html_with_images(
        source: &str,
        mut resolve: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Result<Self> {
        DocumentImport::parse(source, DocumentMarkup::Html, DocumentImages::Blocks)?
            .source_keys()?
            .document(|key| resolve(key))
    }
}

impl Import {
    fn parse_markdown(source: &str, inline: bool, preview: bool) -> Result<Self> {
        let mut importer = Import {
            inline,
            preview,
            ..Default::default()
        };
        let mut events = Parser::new_ext(source, Markdown::options());
        while let Some(event) = events.next() {
            match event {
                Event::Start(Tag::Image { dest_url, .. }) => {
                    let mut alt = String::new();
                    for fragment in events.by_ref() {
                        match fragment {
                            Event::End(TagEnd::Image) => break,
                            Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                            Event::SoftBreak | Event::HardBreak => alt.push(' '),
                            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough)
                            | Event::End(
                                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough,
                            ) => {}
                            _ => return Err(Markup("unsupported image description")),
                        }
                    }
                    importer.image(dest_url.into_string(), alt, [None, None], None, None)?;
                }
                Event::Start(Tag::HtmlBlock) => {
                    // One raw tag can span several lines and parser events.
                    let mut html = String::new();
                    for event in events.by_ref() {
                        match event {
                            Event::End(TagEnd::HtmlBlock) => break,
                            Event::Html(text) => html.push_str(&text),
                            _ => return Err(Markup("invalid HTML block")),
                        }
                    }
                    importer.html(&html)?;
                }
                Event::Html(html) | Event::InlineHtml(html) => importer.html(&html)?,
                other => {
                    if let Event::Start(Tag::Link { dest_url, .. }) = &other {
                        importer.check_link(dest_url)?;
                    }
                    if matches!(other, Event::Start(_)) {
                        importer.check_depth()?;
                    }
                    if matches!(other, Event::End(_))
                        && importer
                            .tags
                            .last()
                            .is_some_and(|frame| frame.depth >= importer.text.stack.len())
                    {
                        return Err(Markup("HTML crosses a Markdown boundary"));
                    }
                    importer.text.push_event(other)?;
                }
            }
        }
        Ok(importer)
    }
}

impl StyledText {
    /// Resolve inline images only after the complete HTML input has passed
    /// validation. The host applies its own resource policy in the resolver.
    pub fn from_html_with_inline_images(
        source: &str,
        mut resolve: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Result<Self> {
        DocumentImport::parse(source, DocumentMarkup::Html, DocumentImages::Inline)?
            .source_keys()?
            .styled_text(|key| resolve(key))
    }
    /// Markdown with editable lists and application-resolved, in-flow images.
    pub fn from_markdown_with_inline_images(
        source: &str,
        mut resolve: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Result<Self> {
        DocumentImport::parse(source, DocumentMarkup::Markdown, DocumentImages::Inline)?
            .source_keys()?
            .styled_text(|key| resolve(key))
    }
    /// A binding may be evaluated while the user is still typing markup.
    /// Ignore unsupported decorations locally. Never open external resources.
    pub fn html_or_plain(source: &str) -> Self {
        let parse = |s: &str| {
            let mut importer = Import {
                preview: true,
                ..Default::default()
            };
            importer
                .html(s)
                .and_then(|_| importer.pending_text())
                .ok()
                .map(|v| v.text)
        };
        parse(source)
            .or_else(|| super::preview_blocks::recover(source, false, parse))
            .unwrap_or_else(|| Self::from_plain_text(source))
    }

    /// Runtime Markdown uses the document importer's link and nesting policy.
    /// Resolving image bytes always requires an explicit host decision.
    pub fn markdown_or_plain(source: &str) -> Self {
        let parse = |s: &str| {
            Import::parse_markdown(s, false, true)
                .and_then(Import::pending_text)
                .ok()
                .map(|v| v.text)
        };
        parse(source)
            .or_else(|| super::preview_blocks::recover(source, true, parse))
            .unwrap_or_else(|| Self::from_plain_text(source))
    }

    /// Import supported HTML formatting without resolving any image sources.
    pub fn from_html(source: &str) -> Result<Self> {
        Self::from_html_with_inline_images(source, reject_image)
    }

    /// Import only annotations from a matching plain/HTML clipboard pair.
    /// An unsupported fragment, image or non-portable link falls back to
    /// the host's plain text. No resource is resolved by this path.
    pub fn from_clipboard_html(plain: &str, html: &str) -> Option<Self> {
        Self::matching_clipboard_fragment(plain, html, false, false).map(|fragment| fragment.text)
    }

    /// Import an image-bearing selection using only assets the application
    /// has already supplied. The untrusted src is an exact lookup key.
    /// No filename, URL, style or alternate text initiates I/O.
    /// Each object must also be present as U+FFFC in the plain flavor.
    pub fn from_clipboard_html_with_inline_images(
        plain: &str,
        html: &str,
        assets: &HashMap<String, ImageAsset>,
    ) -> Option<Self> {
        let fragment = Self::matching_clipboard_fragment(plain, html, true, false)?;
        fragment
            .resolve(|key| {
                assets
                    .get(key)
                    .cloned()
                    .ok_or_else(|| "unknown clipboard image".into())
            })
            .ok()
    }

    /// Decode only embedded PNG payloads, after validating the entire
    /// fragment and its plain text. The callback never receives a URI.
    #[doc(hidden)]
    pub fn from_clipboard_html_with_png(
        plain: &str,
        html: &str,
        mut decode: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Option<Self> {
        const PNG: &str = "data:image/png;base64,";
        let fragment = Self::matching_clipboard_fragment(plain, html, true, true)?;
        if fragment
            .images
            .iter()
            .any(|image| !image.source.starts_with(PNG))
        {
            return None;
        }
        fragment.resolve(|src| decode(&src[PNG.len()..])).ok()
    }

    fn matching_clipboard_fragment(
        plain: &str,
        html: &str,
        inline: bool,
        alternatives: bool,
    ) -> Option<PendingText> {
        const LIMIT: usize = 1024 * 1024;
        if plain.is_empty() || plain.len() > LIMIT || html.len() > LIMIT {
            return None;
        }
        let plain = plain.replace("\r\n", "\n").replace('\r', "\n");
        if plain
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            return None;
        }
        // Whole Qt selections can begin or end inside a list item and
        // include tables between paragraphs. Keep only structural wrappers
        // outside the declared fragment, never extra content or resources.
        if let Some(body) = qt_selection_body(html)
            && let Some(fragment) = Import::fragment(
                body,
                HtmlMode::QtClipboard(&plain),
                Default::default(),
                inline,
            )
            .and_then(|v| v.matched_edges(&plain, alternatives))
            && fragment
                .text
                .links()
                .iter()
                .all(|l| super::export::portable_href(&l.href))
        {
            return Some(fragment);
        }
        let framed;
        let (html, initial) = match html.split_once("<!--StartFragment-->") {
            Some((prefix, body)) => {
                let body = body.split_once("<!--EndFragment-->")?.0;
                if let Some(list) = clipboard_list(prefix, body) {
                    framed = list;
                    (framed.as_str(), Default::default())
                } else {
                    (body, first_clipboard_paragraph(prefix).ok()?)
                }
            }
            None if html.contains("<!--EndFragment-->") => return None,
            None => (html, Default::default()),
        };
        // Keep spaces inside their original links and marks when the
        // clipboard places white-space rules outside the fragment.
        for mode in [HtmlMode::VerbatimClipboard, HtmlMode::Clipboard] {
            if let Some(value) = Import::fragment(html, mode, initial, inline)
                .and_then(|v| v.matched_edges(&plain, alternatives))
                && value
                    .text
                    .links()
                    .iter()
                    .all(|link| super::export::portable_href(&link.href))
            {
                return Some(value);
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HtmlMode<'a> {
    Document,
    Clipboard,
    VerbatimClipboard,
    QtClipboard(&'a str),
}

impl Import {
    fn fragment(
        html: &str,
        mode: HtmlMode<'_>,
        initial: crate::ParagraphStyle,
        inline: bool,
    ) -> Option<PendingText> {
        let mut importer = Self {
            inline,
            ..Default::default()
        };
        importer.text.paragraph = initial;
        importer.tokens(html, mode).ok()?;
        // A clipboard is a flat fragment. Avoid splitting a long link into
        // a separate copy of its destination for every line of text.
        importer.pending_text().ok()
    }
}

fn reject_image(_: &str) -> std::result::Result<ImageAsset, String> {
    Err("use RichDocument with an image resolver".into())
}

#[derive(Default)]
struct Import {
    text: Markdown,
    inline: bool,
    inline_images: Vec<PendingImage>,
    blocks: Vec<Pending>,
    tags: Vec<Frame>,
    pending_space: bool,
    compact_block: bool,
    preview: bool,
    sheet: css::StyleSheet,
}

struct PendingText {
    text: StyledText,
    images: Vec<PendingImage>,
}

impl PendingText {
    // Native clipboards disagree on whether the insertion points just
    // outside a table count as text. Remove only structural edge breaks
    // when doing so gives an exact match with the trusted plain flavor.
    fn matched_edges(mut self, plain: &str, alternatives: bool) -> Option<Self> {
        let text = self.text.text();
        if text == plain {
            return Some(self);
        }
        let first =
            text.starts_with('\n') && self.text.table_range_at(1).is_some_and(|r| r.start == 1);
        let last = text.ends_with('\n')
            && self
                .text
                .table_range_at(text.len() - 1)
                .is_some_and(|r| r.end == text.len() - 1);
        for start in 0..=usize::from(first) {
            for trim in 0..=usize::from(last) {
                let end = text.len() - trim;
                let Some(fragment) = text.get(start..end) else {
                    continue;
                };
                if !self.matches_plain(fragment, start, plain, alternatives) {
                    continue;
                }
                if start > 0 || trim > 0 {
                    self.text = self.text.clipped(start..end);
                    for image in &mut self.images {
                        image.at = image.at.checked_sub(start)?;
                    }
                }
                return Some(self);
            }
        }
        None
    }

    /// Native plain-text export flattens in-cell line and paragraph
    /// separators to LF. Do not treat other whitespace or object references
    /// as equivalent and never rebase rich offsets onto the shorter string.
    fn matches_plain(&self, fragment: &str, start: usize, plain: &str, alternatives: bool) -> bool {
        if fragment == plain {
            return true;
        }
        if !fragment.contains('\u{a0}')
            && !(alternatives && !self.images.is_empty())
            && (fragment.len() <= plain.len() || !fragment.contains(['\u{2028}', '\u{2029}']))
        {
            return false;
        }
        let mut chars = plain.chars();
        let mut images = self.images.iter().peekable();
        for (at, rich) in fragment.char_indices() {
            if alternatives
                && rich == '\u{fffc}'
                && let Some(image) = images.next_if(|i| i.at == start + at)
                && !chars.as_str().starts_with(rich)
            {
                let Some(tail) = chars
                    .as_str()
                    .strip_prefix(&image.alt)
                    .filter(|_| !image.alt.is_empty())
                else {
                    return false;
                };
                chars = tail.chars();
                continue;
            }
            match chars.next() {
                Some(c) if c == rich || (rich == '\u{a0}' && c == ' ') => {}
                Some('\n')
                    if matches!(rich, '\u{2028}' | '\u{2029}')
                        && self.text.table_cell_at(start + at).is_some() => {}
                _ => return false,
            }
        }
        chars.next().is_none()
    }

    fn resolve(
        self,
        mut resolve: impl FnMut(&str) -> std::result::Result<ImageAsset, String>,
    ) -> Result<StyledText> {
        let mut images = Vec::with_capacity(self.images.len());
        for item in self.images {
            let asset = resolve(&item.source).map_err(DocumentError::Image)?;
            images.push(item.resolved(asset)?);
        }
        Ok(self.text.with_inline_images(images)?)
    }
}

struct PendingImage {
    float: Option<crate::FloatSide>,
    alignment: Option<crate::TextVerticalAlignment>,
    at: usize,
    source: String,
    alt: String,
    size: [Option<f64>; 2],
}

fn image_dimension(input: &str) -> Result<f64> {
    let input = input.trim();
    let value = input
        .strip_suffix("px")
        .unwrap_or(input)
        .parse::<f64>()
        .ok()
        .filter(|v| (1.0..=4096.0).contains(v))
        .ok_or(Markup("unsupported inline image dimension"))?;
    Ok(value)
}

impl PendingImage {
    fn resolved(self, asset: ImageAsset) -> Result<crate::StyledImage> {
        let [w, h] = asset.size().map(f64::from);
        let (width, height) = match self.size {
            [Some(x), Some(y)] => (x, y),
            [Some(x), None] => (x, x * h / w),
            [None, Some(y)] => (y * w / h, y),
            [None, None] => (w, h),
        };
        Ok(crate::StyledImage {
            start: self.at,
            image: crate::InlineImage::new(asset.into(), self.alt, width, height)?
                .with_alignment(self.alignment)
                .with_float(self.float),
        })
    }
}

/// CSS margins on a list enclose the whole group. Only direct items at
/// the edges inherit them. A nested list must not claim the final margin.
struct BlockEdges {
    before: crate::ParagraphSpace,
    after: crate::ParagraphSpace,
    first: Option<usize>,
    last: Option<usize>,
}

impl BlockEdges {
    fn new(style: crate::ParagraphStyle) -> Self {
        Self {
            before: style.space_before,
            after: style.space_after,
            first: None,
            last: None,
        }
    }

    fn item(&mut self, offset: usize, declarations: &str) {
        let mut top = false;
        let mut bottom = false;
        for key in declarations
            .split(';')
            .filter_map(|s| s.split_once(':').map(|v| v.0.trim()))
        {
            top |= key.eq_ignore_ascii_case("margin") || key.eq_ignore_ascii_case("margin-top");
            bottom |=
                key.eq_ignore_ascii_case("margin") || key.eq_ignore_ascii_case("margin-bottom");
        }
        if self.first.is_none() {
            self.first = Some(offset);
            if top {
                self.before = Default::default();
            }
        }
        self.last = (!bottom).then_some(offset);
    }

    fn finish(self, text: &mut Markdown, pre: bool) {
        if let Some(at) = self.first {
            text.outer_margin(at, true, self.before);
        }
        if let Some(at) = self.last {
            let end = if pre {
                text.content()
                    .get(at..)
                    .and_then(|s| s.rfind(['\n', '\r']))
                    .map_or(at, |p| at + p + 1)
            } else {
                at
            };
            text.outer_margin(end, false, self.after);
        }
    }
}

struct Frame {
    name: String,
    edges: Option<BlockEdges>,
    tag: StartTag<()>,
    nowrap: bool,
    style: TextStyle,
    paragraph: crate::ParagraphStyle,
    preserve_spaces: bool,
    explicit_empty: bool,
    depth: usize,
}

enum Pending {
    Text(StyledText),
    Image {
        source: String,
        alt: String,
        size: [Option<f64>; 2],
    },
}

fn string(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| Markup("invalid UTF-8 in HTML"))
}

fn attr<'a>(tag: &'a StartTag<()>, key: &[u8]) -> Result<Option<&'a str>> {
    tag.attributes
        .get(key)
        .map(|s| string(&s.value))
        .transpose()
}

fn is_paragraph(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "center"
            | "dt"
            | "dd"
            | "dl"
            | "section"
            | "main"
            | "article"
            | "blockquote"
            | "figure"
            | "figcaption"
            | "pre"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

impl Import {
    fn check_depth(&self) -> Result<()> {
        if self.tags.len() + self.text.stack.len() >= DEPTH {
            return Err(Markup("nesting limit exceeded"));
        }
        Ok(())
    }

    fn check_link(&self, value: &str) -> Result<()> {
        let value = value.trim();
        if self.text.active_link.is_some() || value.contains(char::is_control) {
            return Err(Markup("invalid or nested link"));
        }
        if let Ok(url) = url::Url::parse(value)
            && !matches!(url.scheme(), "http" | "https" | "mailto")
        {
            return Err(Markup("unsupported link scheme"));
        }
        Ok(())
    }

    fn flush(&mut self) {
        if let Some(text) = self.text.take_text() {
            self.blocks.push(Pending::Text(text));
        }
        self.pending_space = false;
        self.compact_block = false;
    }

    fn image(
        &mut self,
        source: String,
        alt: String,
        size: [Option<f64>; 2],
        alignment: Option<crate::TextVerticalAlignment>,
        float: Option<crate::FloatSide>,
    ) -> Result<()> {
        if source.trim().is_empty() || source.contains(char::is_control) {
            return Err(Markup("invalid image source"));
        }
        if self.preview {
            if alt.trim().is_empty() || !crate::InlineImage::valid_alt(&alt) {
                return Err(Markup("invalid image description"));
            }
            self.space();
            self.text.append(&alt, self.text.style.clone());
            return Ok(());
        }
        if self.inline {
            if !crate::InlineImage::valid_alt(&alt) {
                return Err(Markup("invalid inline image description"));
            }
            self.space();
            let at = self.text.append_object();
            self.inline_images.push(PendingImage {
                float,
                alignment,
                at,
                source,
                alt,
                size,
            });
            return Ok(());
        }
        if self.text.in_table() {
            return Err(Markup("a table image requires an inline image resolver"));
        }
        if self.text.active_link.is_some() {
            return Err(Markup("linked images are not supported"));
        }
        self.flush();
        self.blocks.push(Pending::Image { source, alt, size });
        Ok(())
    }

    fn pending_text(mut self) -> Result<PendingText> {
        if !self.blocks.is_empty()
            || !self.tags.is_empty()
            || !self.text.stack.is_empty()
            || self.text.active_link.is_some()
        {
            return Err(Markup("unclosed element"));
        }
        let text = self.text.take_text().unwrap_or_default();
        super::tables::validate_paragraphs(text.text(), text.paragraphs())?;
        if !super::super::styled_text::valid_ranges(
            text.text(),
            self.inline_images
                .iter()
                .map(|item| (item.at, item.at + crate::INLINE_OBJECT.len())),
        ) {
            return Err(Markup("invalid inline image boundary"));
        }
        Ok(PendingText {
            text,
            images: self.inline_images,
        })
    }

    fn html(&mut self, markup: &str) -> Result<()> {
        self.tokens(markup, HtmlMode::Document)
    }

    fn tokens(&mut self, markup: &str, mode: HtmlMode<'_>) -> Result<()> {
        let mut paragraph_gap = false;
        let mut qt_edges = if let HtmlMode::QtClipboard(plain) = mode {
            Some((0usize, plain.chars().peekable()))
        } else {
            None
        };
        let mut declarations: Option<String> = None;
        let mut tokens = Tokenizer::new(markup).peekable();
        while let Some(token) = tokens.next() {
            match token.map_err(|_| Markup("HTML tokenizer failed"))? {
                Token::String(data) if declarations.is_some() => {
                    if let Some(body) = declarations.as_mut() {
                        if body.len().saturating_add(data.value.len()) > 65536 {
                            return Err(Markup("stylesheet too large"));
                        }
                        body.push_str(string(&data.value)?);
                    }
                }
                Token::EndTag(tag) if tag.name == b"style" && declarations.is_some() => {
                    self.sheet
                        .extend(&declarations.take().unwrap_or_default())?;
                }
                _ if declarations.is_some() => return Err(Markup("invalid stylesheet")),
                Token::StartTag(tag)
                    if tag.name == b"style"
                        && mode == HtmlMode::Document
                        && !tag.self_closing
                        && tag.attributes.is_empty()
                        && self.tags.last().is_none_or(|t| t.name == "head")
                        && self.blocks.is_empty()
                        && self.text.is_empty() =>
                {
                    declarations = Some(String::new());
                }
                // Qt's selection starts inside a paragraph and can end
                // inside another. Accept only a matched separator pair.
                Token::String(value)
                    if paragraph_gap && string(&value.value)?.trim().is_empty() => {}
                Token::StartTag(tag)
                    if paragraph_gap && tag.name == b"hr" && tag.attributes.is_empty() =>
                {
                    self.text.thematic_break()?;
                }
                Token::StartTag(tag) if paragraph_gap => {
                    let style = clipboard_paragraph(&tag)?;
                    self.text.compact_paragraph(style, true);
                    paragraph_gap = false;
                }
                _ if paragraph_gap => return Err(Markup("invalid paragraph boundary")),
                Token::EndTag(tag)
                    if mode != HtmlMode::Document
                        && self.tags.is_empty()
                        && paragraph_element(string(&tag.name)?) =>
                {
                    self.pending_space = false;
                    paragraph_gap = true;
                }
                Token::StartTag(tag)
                    if mode != HtmlMode::Document
                        && tag.name == b"img"
                        && (!self.inline || self.inline_images.len() >= CLIPBOARD_IMAGES) =>
                {
                    return Err(Markup("image in clipboard fragment"));
                }
                // A bare, empty p preceding another block is discarded by
                // TextEdit. An explicit empty block carries its own format.
                Token::StartTag(tag)
                    if tag.name == b"p"
                        && !tag.self_closing
                        && tag.attributes.is_empty()
                        && matches!(tokens.peek(),Some(Ok(Token::EndTag(end))) if end.name==b"p") =>
                {
                    tokens.next();
                    if !matches!(tokens.peek(),Some(Ok(Token::StartTag(next))) if paragraph_element(string(&next.name)?))
                    {
                        self.open(tag, mode)?;
                        self.close("p")?;
                    }
                }
                Token::StartTag(tag) => self.open(tag, mode)?,
                Token::EndTag(tag) => {
                    self.close(string(&tag.name)?)?;
                    if tag.name == b"table" {
                        // Qt exports both a continuation and a new paragraph
                        // as a p after a table. The paired plain flavor tells
                        // us whether the closing LF has a second LF after it.
                        // Visit every character at most once. Full text and
                        // link validation still follows this structural hint.
                        let keep = match &mut qt_edges {
                            None => true,
                            Some(_) if self.text.in_table() => false,
                            Some((seen, plain)) => {
                                let text = self.text.content();
                                let next =
                                    text.get(*seen..).ok_or(Markup("invalid table boundary"))?;
                                for _ in next.chars() {
                                    plain.next();
                                }
                                *seen = text.len();
                                plain.peek() == Some(&'\n')
                            }
                        };
                        if keep {
                            self.text.keep_table_break();
                        }
                    }
                }
                Token::String(value) if self.text.in_table() && !self.text.in_cell() => {
                    if !string(&value.value)?.trim().is_empty() {
                        return Err(Markup("text outside a table cell"));
                    }
                }
                Token::String(value) => {
                    let verbatim = mode == HtmlMode::VerbatimClipboard
                        || qt_edges.is_some()
                            && self.tags.iter().any(|f| paragraph_element(&f.name));
                    self.characters(string(&value.value)?, verbatim)
                }
                Token::Comment(_) => {}
                Token::Doctype(d)
                    if d.name == b"html"
                        && d.public_identifier.is_none()
                        && d.system_identifier.is_none() => {}
                _ => return Err(Markup("invalid HTML or unsupported declaration")),
            }
        }
        if declarations.is_some() {
            return Err(Markup("unclosed stylesheet"));
        }
        if paragraph_gap {
            return Err(Markup("incomplete paragraph boundary"));
        }
        Ok(())
    }

    fn space(&mut self) {
        if std::mem::take(&mut self.pending_space) && self.text.has_inline_text() {
            self.text.append(
                if self.tags.last().is_some_and(|f| f.nowrap) {
                    "\u{a0}"
                } else {
                    " "
                },
                self.text.style.clone(),
            );
        }
    }

    fn characters(&mut self, value: &str, verbatim: bool) {
        if self.text.in_cell()
            && value.trim().is_empty()
            && value.contains(['\r', '\n'])
            && self
                .tags
                .last()
                .is_some_and(|tag| matches!(tag.name.as_str(), "th" | "td") && !tag.preserve_spaces)
        {
            return;
        }
        if value.trim().is_empty()
            && self
                .tags
                .last()
                .is_some_and(|tag| matches!(tag.name.as_str(), "ol" | "ul"))
        {
            return;
        }
        if self
            .tags
            .iter()
            .any(|f| f.name == "head" || f.name == "title")
        {
            return;
        }
        if verbatim || self.tags.last().is_some_and(|f| f.preserve_spaces) {
            if self.tags.iter().any(|f| f.name == "pre") {
                self.text
                    .append_preformatted(value, self.text.style.clone());
            } else {
                self.text.append(value, self.text.style.clone());
            }
            return;
        }
        for word in value.split_inclusive([' ', '\r', '\n', '\t', '\u{c}']) {
            let text = word.trim_end_matches([' ', '\r', '\n', '\t', '\u{c}']);
            if !text.is_empty() {
                self.space();
                self.text.append(text, self.text.style.clone());
            }
            if text.len() != word.len() {
                self.pending_space = true;
            }
        }
    }

    fn open(&mut self, tag: StartTag<()>, mode: HtmlMode<'_>) -> Result<()> {
        let name = string(&tag.name)?;
        let parent = self
            .tags
            .last()
            .map(|f| f.name.as_str())
            .unwrap_or_default();
        if !table_element_allowed(parent, name, self.text.in_table(), self.text.in_cell()) {
            return Err(Markup("invalid or unsupported table structure"));
        }
        let header = parent == "thead";
        for key in tag.attributes.keys() {
            let key = string(key)?;
            let allowed = match key {
                "lang" | "dir" | "title" | "id" | "class" => true,
                "href" | "name" => name == "a",
                "width" => matches!(name, "img" | "td" | "th" | "table" | "hr"),
                "valign" => matches!(name, "td" | "th" | "tr"),
                "type" => matches!(name, "ul" | "ol" | "li"),
                "size" | "face" | "color" => name == "font",
                "bgcolor" => matches!(name, "td" | "th" | "table" | "tr" | "body"),
                "alt" | "src" | "height" => name == "img",
                "style" => {
                    matches!(
                        name,
                        "span"
                            | "tr"
                            | "img"
                            | "hr"
                            | "font"
                            | "body"
                            | "b"
                            | "i"
                            | "u"
                            | "strong"
                            | "em"
                            | "code"
                            | "a"
                            | "small"
                            | "big"
                            | "s"
                            | "q"
                            | "cite"
                            | "dfn"
                            | "var"
                            | "samp"
                            | "tt"
                            | "kbd"
                            | "sup"
                            | "sub"
                            | "nobr"
                            | "del"
                            | "strike"
                            | "ins"
                            | "abbr"
                            | "dl"
                    ) || name == "pre"
                        || name == "blockquote"
                        || paragraph_element(name)
                        || matches!(name, "table" | "td" | "th")
                        || matches!(name, "li" | "ul" | "ol")
                }
                "align" => {
                    paragraph_element(name)
                        || matches!(name, "td" | "th" | "img" | "tr" | "table")
                        || name == "li"
                }
                "border" | "cellpadding" | "cellspacing" => name == "table",
                "colspan" | "rowspan" => matches!(name, "td" | "th"),
                "start" => name == "ol",
                "charset" => name == "meta",
                _ => false,
            };
            if !allowed {
                return Err(Markup("unsupported HTML attribute"));
            }
        }
        if self.tags.iter().any(|f| f.name == "head") && !matches!(name, "title" | "meta") {
            return Err(Markup("unsupported document metadata"));
        }
        let declarations = self.sheet.resolve(
            &tag,
            attr(&tag, b"style")?.unwrap_or_default(),
            self.tags.iter().map(|f| &f.tag),
        )?;
        match name {
            "meta" if attr(&tag, b"charset")?.is_some_and(|c| c.eq_ignore_ascii_case("utf-8")) => {
                return Ok(());
            }
            "hr" => {
                self.pending_space = false;
                let mut width = attr(&tag, b"width")?
                    .map(css::width)
                    .transpose()?
                    .unwrap_or_default();
                for (key, value) in css::pairs(&declarations)? {
                    if key != "width" {
                        return Err(Markup("unsupported rule style"));
                    }
                    width = css::width(value)?;
                }
                self.text.rule(width)?;
                self.compact_block = true;
                return Ok(());
            }
            "br" => {
                self.pending_space = false;
                if self.tags.last().is_some_and(|tag| tag.explicit_empty) {
                    return Ok(());
                }
                let separator = if self.text.in_cell() {
                    "\u{2028}"
                } else {
                    "\n"
                };
                self.text.append(separator, self.text.style.clone());
                return Ok(());
            }
            "img" => {
                let mut dimensions = if self.inline {
                    [
                        attr(&tag, b"width")?.map(image_dimension).transpose()?,
                        attr(&tag, b"height")?.map(image_dimension).transpose()?,
                    ]
                } else {
                    [None, None]
                };
                let mut alignment = None;
                let mut float = None;
                if let Some(value) = attr(&tag, b"align")? {
                    if matches!(value.trim().to_ascii_lowercase().as_str(), "left" | "right") {
                        float = parse_float(value)?;
                    } else {
                        alignment = parse_vertical(value)?;
                    }
                }
                for (key, value) in css::pairs(&declarations)? {
                    match key {
                        "width" => dimensions[0] = Some(image_dimension(value)?),
                        "height" => dimensions[1] = Some(image_dimension(value)?),
                        "vertical-align" => alignment = parse_vertical(value)?,
                        "float" => float = parse_float(value)?,
                        _ => return Err(Markup("unsupported image style")),
                    }
                }
                return self.image(
                    attr(&tag, b"src")?
                        .ok_or(Markup("missing image source"))?
                        .to_owned(),
                    attr(&tag, b"alt")?.unwrap_or("").to_owned(),
                    dimensions,
                    alignment,
                    float,
                );
            }
            _ => {}
        }
        self.check_depth()?;
        if is_paragraph(name) && !self.text.in_table() {
            self.pending_space = false;
            self.text.paragraph_break = true;
        } else if matches!(name, "ul" | "ol" | "table" | "li") {
            self.pending_space = false;
        } else {
            self.space();
        }
        let mut nowrap = name == "nobr" || self.tags.last().is_some_and(|tag| tag.nowrap);
        for part in declarations.split(';') {
            if let Some((key, value)) = part.split_once(':')
                && key.trim().eq_ignore_ascii_case("white-space")
            {
                nowrap = value.trim().eq_ignore_ascii_case("nowrap");
            }
        }
        let mut edges = None;
        let previous = self.text.style.clone();
        let mut explicit_empty = false;
        let paragraph = self.text.paragraph;
        let mut preserve_spaces =
            name == "pre" || self.tags.last().is_some_and(|f| f.preserve_spaces);
        if paragraph_element(name) || matches!(name, "blockquote" | "dl") {
            let mut block = paragraph_tag(&tag, paragraph, &declarations, self.preview)?;
            if matches!(name, "pre" | "dl") {
                edges = Some(BlockEdges::new(block.style));
                block.style.space_before = Default::default();
                block.style.space_after = Default::default();
            }
            preserve_spaces |= block.preserve;
            explicit_empty = block.empty;
            if self.text.in_cell() {
                self.text.cell_paragraph(block.style)?;
                self.text.paragraph = block.style;
            } else if !matches!(name, "div" | "blockquote" | "dl")
                || (name == "div" && block.compact)
            {
                self.text
                    .compact_paragraph(block.style, self.compact_block || !self.text.is_empty());
            } else {
                self.text.paragraph = block.style;
            }
            if !self.text.in_cell() {
                self.compact_block = !matches!(name, "div" | "blockquote" | "dl")
                    || (name == "div" && block.compact);
            }
        }
        match name {
            "html" | "head" | "body" | "title" | "p" | "div" | "article" | "section" | "main"
            | "figure" | "figcaption" | "center" | "dl" | "dt" | "dd" | "abbr" | "nobr" | "qt" => {}
            "blockquote" => self.text.begin_quote()?,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {}
            "table" => {
                let block = paragraph_tag(&tag, paragraph, &declarations, self.preview)?;
                self.text.begin_table(Vec::new())?;
                self.text.set_table_format(block.grid)?;
                self.text.paragraph = block.style;
                self.pending_space = false;
                self.compact_block = false;
            }
            "thead" | "tbody" | "tfoot" => {}
            "tr" => {
                self.text.table_row(header)?;
                self.text.paragraph =
                    paragraph_tag(&tag, paragraph, &declarations, self.preview)?.style;
            }
            "th" | "td" => {
                let block = paragraph_tag(&tag, paragraph, &declarations, self.preview)?;
                let span = |key: &[u8]| {
                    attr(&tag, key)?
                        .unwrap_or("1")
                        .parse::<u16>()
                        .map_err(|_| Markup("invalid table span"))
                };
                self.text.table_cell(
                    block.style,
                    name == "th",
                    (span(b"rowspan")?, span(b"colspan")?),
                    block.cell,
                )?;
                self.text.paragraph = block.style;
                preserve_spaces |= block.preserve;
            }
            "b" | "strong" => {
                self.text.style.bold = true;
                self.text.style.font_weight = None;
            }
            "i" | "em" | "cite" | "dfn" | "var" => self.text.style.italic = true,
            "font" => {
                if let Some(v) = attr(&tag, b"color")? {
                    self.text.style.color = Some(css::color(v)?);
                }
                if let Some(v) = attr(&tag, b"face")? {
                    super::font_css::family(&mut self.text.style, v)?;
                }
                if let Some(v) = attr(&tag, b"size")? {
                    super::font_css::legacy_size(&mut self.text.style, v)?;
                }
            }
            "small" | "big" => super::font_css::scale(
                &mut self.text.style,
                if name == "small" { 1. / 1.2 } else { 1.2 },
                true,
            )?,
            "u" | "ins" => self.text.style.underline = true,
            "del" | "s" | "strike" => self.text.style.strikethrough = true,
            "sub" => self.text.style.baseline = crate::TextBaseline::Subscript,
            "sup" => self.text.style.baseline = crate::TextBaseline::Superscript,
            // Qt uses pre for non-wrapping paragraphs even with a proportional font.
            // In its clipboard format an explicit span carries a monospace face.
            "pre" if matches!(mode, HtmlMode::QtClipboard(_)) => {}
            "code" | "kbd" | "samp" | "tt" | "pre" => self.text.style.monospace = true,
            "span" | "a" => {
                // An anchor target has no extent. Keep it independent of
                // optional outgoing links and of the surrounding marks.
                let target = attr(&tag, b"name")?.or(attr(&tag, b"id")?);
                if let Some(target) = target {
                    if !crate::StyledAnchor::valid_name(target) {
                        return Err(Markup("invalid anchor name"));
                    }
                    self.text.anchors.push(crate::StyledAnchor {
                        start: self.text.content().len(),
                        name: target.to_owned().into(),
                    });
                }
                if name == "a" {
                    if self.tags.iter().any(|tag| tag.name == "a")
                        || self.text.active_link.is_some()
                    {
                        return Err(Markup("nested anchor"));
                    }
                    if let Some(href) = attr(&tag, b"href")? {
                        self.check_link(href)?;
                        self.text.begin_link(href.to_owned());
                        self.text.style.underline = true;
                    } else if target.is_none() {
                        return Err(Markup("missing link destination or name"));
                    }
                }
            }
            "ul" | "ol" => {
                let start = if name == "ol" {
                    Some(
                        attr(&tag, b"start")?
                            .unwrap_or("1")
                            .parse()
                            .map_err(|_| Markup("invalid ordered list start"))?,
                    )
                } else {
                    None
                };
                self.text.push_event(Event::Start(Tag::List(start)))?;
                let list = paragraph_tag(&tag, paragraph, &declarations, self.preview)?;
                if !self
                    .tags
                    .iter()
                    .any(|f| matches!(f.name.as_str(), "ul" | "ol"))
                {
                    edges = Some(BlockEdges::new(list.style));
                }
                self.text.paragraph.direction = list.style.direction;
                self.text.paragraph.alignment = list.style.alignment;
                self.text.paragraph.list_style = list.style.list_style;
                if !list.style.list_style.accepts(name == "ol") {
                    return Err(Markup("list style does not match list type"));
                }
                if let Some(depth) = list.list_depth {
                    self.text.set_list_depth(depth);
                }
            }
            "li" => {
                if !self
                    .tags
                    .last()
                    .is_some_and(|f| matches!(f.name.as_str(), "ul" | "ol"))
                {
                    return Err(Markup("list item outside a list"));
                }
                self.text.push_event(Event::Start(Tag::Item))?;
                let inherited = crate::ParagraphStyle {
                    direction: paragraph.direction,
                    list_style: paragraph.list_style,
                    alignment: paragraph.alignment,
                    ..self.text.paragraph
                };
                let block = paragraph_tag(&tag, inherited, &declarations, self.preview)?;
                preserve_spaces |= block.preserve;
                self.text.update_current_paragraph(block.style);
                if let Some(class) = attr(&tag, b"class")? {
                    match class {
                        "checked" => self.text.set_task(true)?,
                        "unchecked" => self.text.set_task(false)?,
                        _ => {}
                    }
                }
            }
            _ => return Err(Markup("unsupported HTML element")),
        }
        if !declarations.is_empty() {
            let block = is_paragraph(name)
                || matches!(
                    name,
                    "li" | "ol" | "ul" | "td" | "th" | "table" | "tr" | "body"
                );
            inline_style(
                &mut self.text.style,
                &declarations,
                &mut preserve_spaces,
                self.text.paragraph.heading,
                block,
                self.preview,
            )?;
        }
        if name == "pre"
            && let Some(group) = &mut edges
        {
            group.item(self.text.content().len(), "");
        }
        if matches!(name, "li" | "dd" | "dt")
            && let Some(group) = self.tags.last_mut().and_then(|p| p.edges.as_mut())
        {
            group.item(self.text.content().len(), &declarations);
        }
        let closing = tag.self_closing.then(|| name.to_owned());
        self.tags.push(Frame {
            name: name.to_owned(),
            edges,
            tag,
            nowrap,
            style: previous,
            paragraph,
            preserve_spaces,
            explicit_empty,
            depth: self.text.stack.len(),
        });
        if let Some(closing) = closing {
            self.close(&closing)?;
        }
        Ok(())
    }

    fn close(&mut self, name: &str) -> Result<()> {
        let frame = self.tags.pop().ok_or(Markup("unexpected closing tag"))?;
        if frame.name != name || frame.depth != self.text.stack.len() {
            return Err(Markup("mismatched closing tag"));
        }
        if let Some(edges) = frame.edges {
            edges.finish(&mut self.text, name == "pre");
        }
        match name {
            "a" => self.text.end_link(),
            "th" | "td" => {
                self.pending_space = false;
                self.text.end_cell()?;
            }
            "tr" => self.text.end_row()?,
            "table" => self.text.end_table()?,
            "ul" | "ol" => self
                .text
                .push_event(Event::End(TagEnd::List(name == "ol")))?,
            "li" => self.text.push_event(Event::End(TagEnd::Item))?,
            _ => {}
        }
        if is_paragraph(name) && !self.text.in_table() {
            self.pending_space = false;
            self.text.paragraph_break = true;
        }
        self.text.style = frame.style;
        self.text.paragraph = frame.paragraph;
        Ok(())
    }
}

fn table_element_allowed(parent: &str, name: &str, in_table: bool, in_cell: bool) -> bool {
    match name {
        "table" => !in_table || in_cell && matches!(parent, "td" | "th" | "div"),
        "thead" | "tbody" | "tfoot" => parent == "table",
        "tr" => matches!(parent, "table" | "thead" | "tbody" | "tfoot"),
        "th" | "td" => parent == "tr",
        _ if in_table && !in_cell => false,
        _ if in_cell => matches!(
            name,
            "p" | "center"
                | "abbr"
                | "cite"
                | "dfn"
                | "var"
                | "samp"
                | "tt"
                | "nobr"
                | "big"
                | "small"
                | "font"
                | "br"
                | "div"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "ol"
                | "ul"
                | "li"
                | "b"
                | "strong"
                | "i"
                | "em"
                | "u"
                | "ins"
                | "del"
                | "s"
                | "strike"
                | "sub"
                | "sup"
                | "code"
                | "kbd"
                | "span"
                | "a"
                | "img"
        ),
        _ => true,
    }
}

// A Qt selection may contain only a table and no fragment markers.
// Validate wrappers using the same tokenizer as the body. A stylesheet,
// event handler or object outside the selection cannot become content.
fn qt_selection_body(html: &str) -> Option<&str> {
    let (head, body) = html.trim().split_once("<body>")?;
    if !head.contains("<meta name=\"qrichtext\" content=\"1\"") {
        return None;
    }
    let body = body.strip_suffix("</body></html>")?.trim();
    // A table at either edge takes the place of that edge's marker.
    // All remaining wrappers must still contain no text or resources.
    let (prefix, rest) = match body.split_once("<!--StartFragment-->") {
        Some(pair) => pair,
        None if body.starts_with("<table") => ("", body),
        None => return None,
    };
    let (selected, suffix) = match rest.split_once("<!--EndFragment-->") {
        Some(pair) => pair,
        None if rest.ends_with("</table>") => (rest, ""),
        None => return None,
    };
    if selected.contains("<!--StartFragment-->") {
        return None;
    }
    let allowed = |name: &str| {
        paragraph_element(name)
            || matches!(
                name,
                "ul" | "ol" | "li" | "table" | "tr" | "th" | "td" | "tbody" | "thead" | "tfoot"
            )
    };
    for (wrapper, opening) in [(prefix, true), (suffix, false)] {
        for token in Tokenizer::new(wrapper) {
            match token.ok()? {
                Token::String(s) if string(&s.value).ok()?.trim().is_empty() => {}
                Token::StartTag(t)
                    if opening && !t.self_closing && allowed(string(&t.name).ok()?) => {}
                Token::EndTag(t) if !opening && allowed(string(&t.name).ok()?) => {}
                _ => return None,
            }
        }
    }
    Some(body)
}

fn paragraph_element(name: &str) -> bool {
    matches!(
        name,
        "p" | "div" | "center" | "dt" | "dd" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    )
}

fn parse_float(value: &str) -> Result<Option<crate::FloatSide>> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => Ok(None),
        "left" => Ok(Some(crate::FloatSide::Left)),
        "right" => Ok(Some(crate::FloatSide::Right)),
        _ => Err(Markup("unsupported float position")),
    }
}

fn parse_vertical(value: &str) -> Result<Option<crate::TextVerticalAlignment>> {
    use crate::TextVerticalAlignment::*;
    Ok(match value.trim().to_ascii_lowercase().as_str() {
        "baseline" => None,
        "top" => Some(Top),
        "middle" | "center" => Some(Center),
        "bottom" => Some(Bottom),
        _ => return Err(Markup("unsupported vertical alignment")),
    })
}

fn parse_alignment(value: &str) -> Result<crate::TextHorizontalAlignment> {
    use crate::TextHorizontalAlignment::*;
    Ok(match value.trim().to_ascii_lowercase().as_str() {
        "left" => Left,
        "center" => Center,
        "right" => Right,
        "start" => Start,
        "end" => End,
        "justify" => Justify,
        _ => return Err(Markup("unsupported paragraph alignment")),
    })
}

fn parse_direction(value: &str) -> Result<Option<crate::LayoutDirection>> {
    match value.trim().to_ascii_lowercase().as_str() {
        "rtl" => Ok(Some(crate::LayoutDirection::RightToLeft)),
        "ltr" => Ok(Some(crate::LayoutDirection::LeftToRight)),
        "auto" => Ok(None),
        _ => Err(Markup("unsupported paragraph direction")),
    }
}

#[derive(Default)]
struct ParagraphTag {
    empty: bool,
    style: crate::ParagraphStyle,
    compact: bool,
    preserve: bool,
    list_depth: Option<u8>,
    grid: crate::TableFormat,
    cell: crate::TableCellFormat,
}

/// Keep vertical margins in logical pixels and validate the other numeric
/// hints in a Qt clipboard without evaluating CSS.
fn paragraph_tag(
    tag: &StartTag<()>,
    inherited: crate::ParagraphStyle,
    style: &str,
    preview: bool,
) -> Result<ParagraphTag> {
    let name = string(&tag.name)?;
    let mut result = ParagraphTag {
        style: inherited,
        ..Default::default()
    };
    let grid = name == "table";
    let cell = matches!(name, "td" | "th");
    result.style.page_breaks = Default::default();
    if name == "pre" {
        result.style.no_wrap = true;
    }
    // Defaults affect paragraph spacing, never the stored string. A
    // declaration on the block can override each side, including with zero.
    if let Some((before, after)) = match name {
        "h1" => Some((18., 12.)),
        "h2" => Some((16., 12.)),
        "h3" => Some((14., 12.)),
        "p" | "h4" | "pre" | "ul" | "ol" => Some((12., 12.)),
        "dl" => Some((8., 8.)),
        "h5" => Some((12., 4.)),
        "h6" => Some((0., 0.)),
        _ => None,
    } {
        result.style.space_before = crate::ParagraphSpace::from_pixels(before).unwrap_or_default();
        result.style.space_after = crate::ParagraphSpace::from_pixels(after).unwrap_or_default();
    }
    if name == "center" {
        result.style.alignment = Some(crate::TextHorizontalAlignment::Center);
    }
    if name == "dd" {
        result.style.margin_left = css::margin("30px")?;
    }
    if matches!(name, "ul" | "ol" | "li") {
        if name != "li" {
            result.style.list_style = Default::default();
        }
        if let Some(v) = attr(tag, b"type")? {
            result.style.list_style =
                crate::ListStyle::parse(v).ok_or(Markup("unsupported list style"))?;
        }
    }
    if grid {
        result.grid.padding = attr(tag, b"cellpadding")?
            .map(css::table_distance)
            .transpose()?;
        result.grid.spacing = attr(tag, b"cellspacing")?
            .map(css::table_distance)
            .transpose()?
            .unwrap_or_default();
        result.grid.border.width = attr(tag, b"border")?.map(css::table_distance).transpose()?;
        result.grid.width = attr(tag, b"width")?
            .map(css::width)
            .transpose()?
            .unwrap_or_default();
    }
    if cell {
        result.cell.vertical = attr(tag, b"valign")?
            .map(parse_vertical)
            .transpose()?
            .flatten()
            .unwrap_or_default();
        result.cell.width = attr(tag, b"width")?
            .map(css::width)
            .transpose()?
            .unwrap_or_default();
    }
    if let Some(value) = attr(tag, b"bgcolor")? {
        result.style.background = Some(css::color(value)?);
    }
    if let Some(level) = name.strip_prefix('h').and_then(|v| v.parse().ok()) {
        result.style.heading = crate::HeadingLevel::new(level);
    }
    if let Some(align) = attr(tag, b"align")? {
        result.style.alignment = Some(parse_alignment(align)?);
    }
    if let Some(direction) = attr(tag, b"dir")? {
        result.style.direction = parse_direction(direction)?;
    }
    for part in style
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let (key, value) = part
            .split_once(':')
            .ok_or(Markup("invalid paragraph style"))?;
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "vertical-align" if cell || name == "tr" => {
                result.cell.vertical = parse_vertical(value)?.unwrap_or_default()
            }
            "list-style-type" if matches!(name, "ol" | "ul" | "li") => {
                result.style.list_style =
                    crate::ListStyle::parse(value).ok_or(Markup("invalid list style"))?
            }
            "white-space" => {
                let space = value.to_ascii_lowercase();
                let space = space.as_str();
                if !matches!(space, "pre" | "pre-wrap" | "normal" | "nowrap") {
                    if preview {
                        continue;
                    }
                    return Err(Markup("unsupported white space mode"));
                }
                result.preserve = matches!(space, "pre" | "pre-wrap");
                result.style.no_wrap = matches!(space, "pre" | "nowrap");
            }
            "float" if grid => result.grid.float = parse_float(value)?,
            key @ ("page-break-before" | "page-break-after") => {
                let always = match value.to_ascii_lowercase().as_str() {
                    "always" => true,
                    "auto" => false,
                    _ if preview => continue,
                    _ => return Err(Markup("unsupported page break policy")),
                };
                let policy = if grid {
                    &mut result.grid.page_breaks
                } else {
                    &mut result.style.page_breaks
                };
                if key == "page-break-before" {
                    policy.before = always;
                } else {
                    policy.after = always;
                }
            }
            "text-align" => result.style.alignment = Some(parse_alignment(value)?),
            "direction" => result.style.direction = parse_direction(value)?,
            "border-collapse" if grid && matches!(value, "collapse" | "separate") => {
                result.grid.collapsed = value == "collapse";
            }
            "margin" => {
                let [top, right, bottom, left] = css::margins(value)?;
                result.style.space_before = top;
                result.style.space_after = bottom;
                result.style.margin_left = left;
                result.style.margin_right = right;
                result.compact = true;
            }
            "margin-top" => {
                result.style.space_before = css::margin(value)?;
                result.compact = true;
            }
            "margin-bottom" => {
                result.style.space_after = css::margin(value)?;
                result.compact = true;
            }
            "margin-left" => result.style.margin_left = css::margin(value)?,
            "margin-right" => result.style.margin_right = css::margin(value)?,
            "text-indent" => result.style.first_line_indent = css::distance(value)?,
            "line-height" => result.style.line_height = css::line_height(value)?,
            "width" if grid => result.grid.width = css::width(value)?,
            "width" if cell => result.cell.width = css::width(value)?,
            "padding" if grid => result.grid.padding = Some(css::margin(value)?),
            "border-spacing" if grid => result.grid.spacing = css::margin(value)?,
            "padding" if cell => result.cell.padding = Some(css::margins(value)?),
            key @ ("padding-top" | "padding-right" | "padding-bottom" | "padding-left") if cell => {
                let i = match key {
                    "padding-top" => 0,
                    "padding-right" => 1,
                    "padding-bottom" => 2,
                    _ => 3,
                };
                result.cell.padding.get_or_insert([Default::default(); 4])[i] = css::margin(value)?;
            }
            k if cell && k.starts_with("border") => {
                css::border(k, value, &mut result.cell.borders)?;
            }
            k if grid && k.starts_with("border") => {
                css::border(k, value, std::slice::from_mut(&mut result.grid.border))?;
            }
            "background-color" | "background" => result.style.background = Some(css::color(value)?),
            key if css::inline_property(key) => {}
            "-qt-list-indent" if matches!(name, "ol" | "ul") => {
                let depth = value
                    .parse::<u8>()
                    .ok()
                    .filter(|n| (1..=crate::ListItem::MAX_DEPTH).contains(n))
                    .ok_or(Markup("unsupported list depth"))?;
                result.list_depth = Some(depth);
            }
            "-qt-paragraph-type" if value == "empty" => result.empty = true,
            "-qt-block-indent"
                if value
                    .strip_suffix("px")
                    .unwrap_or(value)
                    .parse::<f32>()
                    .is_ok_and(f32::is_finite) => {}
            _ if preview => {}
            _ => return Err(Markup("unsupported paragraph style")),
        }
    }
    if cell {
        result.cell.background = result.style.background.take();
    }
    Ok(result)
}

// Qt can put the list container and first item's opening tag outside
// StartFragment. Reparse those two adjacent tags through the same allowlist.
fn clipboard_list(prefix: &str, content: &str) -> Option<String> {
    let prefix = prefix.trim_end();
    let start = prefix.rfind('<')?;
    let item = &prefix[start..];
    if !item.starts_with("<li") || !item.ends_with('>') {
        return None;
    }
    let outer = prefix[..start].trim_end();
    let list = &outer[outer.rfind('<')?..];
    let closing = if list.starts_with("<ol") {
        "</ol>"
    } else if list.starts_with("<ul") {
        "</ul>"
    } else {
        return None;
    };
    Some(format!("{list}{item}{content}</li>{closing}"))
}

fn clipboard_paragraph(tag: &StartTag<()>) -> Result<crate::ParagraphStyle> {
    if !paragraph_element(string(&tag.name)?)
        || tag.self_closing
        || tag
            .attributes
            .keys()
            .any(|key| !matches!(key.as_ref(), b"style" | b"align" | b"dir"))
    {
        return Err(Markup("invalid clipboard paragraph"));
    }
    let declarations = attr(tag, b"style")?.unwrap_or_default();
    css::check_local(declarations)?;
    Ok(paragraph_tag(tag, Default::default(), declarations, false)?.style)
}

/// CF_HTML and Qt place the initial block's tag before StartFragment.
/// Only accept a single adjacent opening tag. Never import header text,
/// stylesheets or resources outside the fragment.
fn first_clipboard_paragraph(prefix: &str) -> Result<crate::ParagraphStyle> {
    let source = prefix.trim_end();
    if let Some(index) = source.rfind('<')
        && source.ends_with('>')
    {
        let mut tokens = Tokenizer::new(&source[index..]);
        if let Some(Ok(Token::StartTag(tag))) = tokens.next()
            && tokens.next().is_none()
            && paragraph_element(string(&tag.name)?)
        {
            return clipboard_paragraph(&tag);
        }
    }
    Ok(Default::default())
}

// This allowlist maps author formatting to TextStyle. It never evaluates CSS.
fn inline_style(
    style: &mut TextStyle,
    input: &str,
    preserve_spaces: &mut bool,
    heading: Option<crate::HeadingLevel>,
    block: bool,
    preview: bool,
) -> Result<()> {
    for declaration in input.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (name, value) = declaration
            .split_once(':')
            .ok_or(Markup("invalid span style"))?;
        let name = name.trim().to_ascii_lowercase();
        let original = value.trim();
        let value = original.to_ascii_lowercase();
        match (name.as_str(), value.as_str()) {
            (key, _) if block && !css::inline_property(key) => {}
            ("color" | "background-color" | "background", hex) => {
                let color = Some(css::color(hex)?);
                if name == "color" {
                    style.color = color;
                } else {
                    style.background = color;
                }
            }
            ("font-weight", "bold") => {
                style.bold = true;
                style.font_weight = None;
            }
            ("font-weight", "normal") => style.set_font_weight(crate::InlineFontWeight::new(400)),
            ("font-weight", n) => {
                let w = n
                    .parse()
                    .ok()
                    .and_then(crate::InlineFontWeight::new)
                    .ok_or(Markup("weight outside 1..1000"))?;
                style.set_font_weight(Some(w));
            }
            ("letter-spacing" | "word-spacing", v) => {
                let gap = if v == "normal" {
                    crate::TextDistance::default()
                } else {
                    css::distance(v)?
                };
                if name == "word-spacing" {
                    style.word_spacing = Some(gap)
                } else {
                    style.letter_spacing = Some(gap)
                }
            }
            ("font-kerning", v @ ("none" | "normal" | "auto")) => {
                super::font_css::flag(style, *b"kern", v != "none")?
            }
            ("font-variant", v @ ("normal" | "small-caps")) => {
                super::font_css::flag(style, *b"smcp", v == "small-caps")?
            }
            ("font-feature-settings", _) => {
                style.font_features = Some(
                    crate::OpenTypeFeatures::parse(original)
                        .ok_or(Markup("invalid OpenType features"))?,
                )
            }
            ("font-variation-settings", _) => {
                style.font_variations = Some(
                    crate::FontVariations::parse(original).ok_or(Markup("invalid font axes"))?,
                )
            }
            ("font", _) => super::font_css::shorthand(style, original)?,
            ("font-style", "italic" | "oblique") => style.italic = true,
            ("font-style", "normal") => style.italic = false,
            ("font-family", _) => super::font_css::family(style, original)?,
            ("text-transform", v) => {
                style.transform =
                    crate::TextTransform::from_css(v).ok_or(Markup("unknown text transform"))?
            }
            // Qt exports the heading's default size as an equivalent keyword.
            ("font-size", v)
                if block
                    && heading.is_some_and(|level| match level {
                        crate::HeadingLevel::H1 => v == "xx-large",
                        crate::HeadingLevel::H2 => v == "x-large",
                        crate::HeadingLevel::H3 => v == "large",
                        crate::HeadingLevel::H4 => v == "medium",
                        crate::HeadingLevel::H5 => v == "small",
                        crate::HeadingLevel::H6 => v == "x-small",
                    }) => {}
            ("font-size", v) => super::font_css::size(style, v)?,
            ("vertical-align", "sub") => style.baseline = crate::TextBaseline::Subscript,
            ("vertical-align", "super") => style.baseline = crate::TextBaseline::Superscript,
            ("vertical-align", "baseline") => style.baseline = crate::TextBaseline::Normal,
            ("white-space", "nowrap" | "normal") => *preserve_spaces = false,
            ("white-space", "pre-wrap" | "pre") => *preserve_spaces = true,
            ("text-decoration", v) if !v.is_empty() => {
                for flag in v.split_ascii_whitespace() {
                    match flag {
                        "none" => {
                            style.underline = false;
                            style.overline = false;
                            style.strikethrough = false;
                        }
                        "overline" => style.overline = true,
                        "underline" => style.underline = true,
                        "line-through" => style.strikethrough = true,
                        _ => return Err(Markup("unsupported text decoration")),
                    }
                }
            }
            _ if preview => {}
            _ => return Err(Markup("unsupported span style")),
        }
    }
    Ok(())
}
