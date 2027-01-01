//! Import into live documents, preview incomplete text and paste clipboard data.
use super::super::{export, preview_blocks};
use super::*;
use std::collections::HashMap;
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
            .or_else(|| preview_blocks::recover(source, false, parse))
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
            .or_else(|| preview_blocks::recover(source, true, parse))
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
                .all(|l| export::portable_href(&l.href))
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
                    .all(|link| export::portable_href(&link.href))
            {
                return Some(value);
            }
        }
        None
    }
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
}
