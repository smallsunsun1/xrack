//! Emit ordinary Markdown for native structures. A verified HTML block
//! handles styles, layouts and ambiguous delimiter combinations that plain
//! Markdown cannot represent. No original source HTML is copied through.
use super::{ListKind, ListMarker, ParagraphStyle, StyledText, TextStyle, paragraph_ranges};
use crate::TextHorizontalAlignment;
use std::{fmt::Write, ops::Range};

impl StyledText {
    /// Portable Markdown, preserving visible descriptions for images.
    /// Asset-bearing exports can use html_fragment_with_png instead.
    pub fn to_markdown(&self) -> String {
        if self.text().is_empty() && self.paragraphs().is_empty() && self.anchors().is_empty() {
            return String::new();
        }
        if self.inline_images().is_empty()
            && let Some(text) = self.native_markdown(&[])
            && Self::from_markdown(&text).is_ok_and(|doc| doc == *self)
        {
            return text;
        }
        // Keeping the full fragment inside a block also prevents literal
        // asterisks or brackets in a styled span becoming active markup.
        format!("<div>{}</div>", self.to_html())
    }

    /// Use a native representation only when the importer can reproduce
    /// the whole document. The caller validates the resulting markup.
    pub(super) fn native_markdown(&self, pictures: &[(usize, String)]) -> Option<String> {
        if self.paragraphs().iter().any(|p| p.style.cell.is_some()) {
            self.pipe_table(pictures)
        } else {
            self.markdown_blocks(pictures)
        }
    }
    fn markdown_blocks(&self, pictures: &[(usize, String)]) -> Option<String> {
        let mut result = String::with_capacity(self.text().len());
        let mut previous = None;
        let mut widths = [0usize; super::ListItem::MAX_DEPTH as usize];
        for line in paragraph_ranges(self.text()) {
            let p = self.paragraph_style_at(line.start);
            if p != (ParagraphStyle {
                list: p.list,
                heading: p.heading,
                quote_depth: p.quote_depth,
                rule: p.rule,
                ..Default::default()
            }) {
                return None;
            }
            if let Some(before) = previous {
                if before && p.list.is_some() {
                    result.push('\n');
                } else {
                    result.push_str("\n\n");
                }
            }
            previous = Some(p.list.is_some());
            for _ in 0..p.quote_depth {
                result.push_str("> ");
            }
            if p.rule {
                result.push_str("---");
                continue;
            }
            if line.is_empty() {
                return None;
            }
            if let Some(level) = p.heading {
                for _ in 0..level.number() {
                    result.push('#');
                }
                result.push(' ');
            }
            if let Some(item) = p.list {
                let level = usize::from(item.depth.checked_sub(1)?);
                let indent = widths.get(..level)?.iter().sum();
                result.extend(std::iter::repeat_n(' ', indent));
                let start = result.len();
                match item.kind {
                    ListKind::Bullet => result.push_str("- "),
                    ListKind::Task { checked } => {
                        result.push_str(if checked { "- [x] " } else { "- [ ] " })
                    }
                    ListKind::Numbered { .. } => {
                        let ListMarker::Numbered(n) = self.list_marker_at(line.start)? else {
                            return None;
                        };
                        write!(result, "{n}. ").ok()?;
                    }
                }
                *widths.get_mut(level)? = if matches!(item.kind, ListKind::Task { .. }) {
                    2
                } else {
                    result.len() - start
                };
            }
            self.markdown_inline(line, &mut result, pictures)?;
        }
        Some(result)
    }

    fn pipe_table(&self, pictures: &[(usize, String)]) -> Option<String> {
        let table = self.table_at(1)?;
        if table.first()?.start != 1 || table.last()?.end + 1 != self.text().len() {
            return None;
        }
        let columns = usize::from(table.first()?.style.cell?.columns);
        let mut result = String::new();
        for (row, cells) in table.chunks(columns).enumerate() {
            result.push('|');
            for p in cells {
                let cell = p.style.cell?;
                if cell.row_span != 1
                    || cell.column_span != 1
                    || cell.header != (row == 0)
                    || self.text()[p.start..p.end].contains(['\u{2028}', '\u{2029}', '|'])
                {
                    return None;
                }
                result.push(' ');
                self.markdown_inline(p.start..p.end, &mut result, pictures)?;
                result.push_str(" |");
            }
            result.push('\n');
            if row == 0 {
                result.push('|');
                for p in cells {
                    result.push_str(match p.style.alignment {
                        None => " --- |",
                        Some(TextHorizontalAlignment::Left) => " :--- |",
                        Some(TextHorizontalAlignment::Right) => " ---: |",
                        Some(TextHorizontalAlignment::Center) => " :---: |",
                        _ => return None,
                    });
                }
                result.push('\n');
            }
        }
        result.pop();
        Some(result)
    }

    fn markdown_inline(
        &self,
        range: Range<usize>,
        out: &mut String,
        pictures: &[(usize, String)],
    ) -> Option<()> {
        for (span, s, link) in self.spans(range) {
            let mut native = TextStyle {
                bold: s.bold,
                italic: s.italic,
                strikethrough: s.strikethrough,
                ..Default::default()
            };
            if s.monospace {
                native.markdown_code();
            }
            if s != native {
                return None;
            }
            let picture = self.inline_image_at(span.start);
            let at = span.start;
            let content = &self.text()[span];
            if let Some(link) = link {
                // A cross-run link is emitted just once by the HTML writer.
                if !super::export::portable_href(&link.href)
                    || link.href.contains(['<', '>'])
                    || link.end - link.start != content.len()
                {
                    return None;
                }
                out.push('[');
            }
            let marks = [(s.bold, "**"), (s.italic, "*"), (s.strikethrough, "~~")];
            for (on, mark) in marks {
                if on {
                    out.push_str(mark);
                }
            }
            if let Some(image) = picture {
                let i = pictures.binary_search_by_key(&at, |pair| pair.0).ok()?;
                let key = &pictures[i].1;
                if key.contains(['<', '>', '|', '"']) || s.monospace {
                    return None;
                }
                out.push_str("![");
                for ch in image.alt().chars() {
                    if ch.is_ascii_punctuation() {
                        out.push('\\');
                    }
                    out.push(ch);
                }
                write!(out, "](<{key}>)").ok()?;
            } else if s.monospace {
                let ticks = 1 + content
                    .split(|c| c != '\x60')
                    .map(str::len)
                    .max()
                    .unwrap_or_default();
                let fence = "\x60".repeat(ticks);
                out.push_str(&fence);
                let pad = content.starts_with([' ', '\x60']) || content.ends_with([' ', '\x60']);
                if pad {
                    out.push(' ');
                }
                out.push_str(content);
                if pad {
                    out.push(' ');
                }
                out.push_str(&fence);
            } else {
                for ch in content.chars() {
                    if matches!(
                        ch,
                        '\\' | '['
                            | ']'
                            | '<'
                            | '>'
                            | '!'
                            | '_'
                            | '*'
                            | '~'
                            | '#'
                            | '|'
                            | '\x60'
                            | '&'
                    ) {
                        out.push('\\');
                    }
                    out.push(ch);
                }
            }
            for (on, mark) in marks.into_iter().rev() {
                if on {
                    out.push_str(mark);
                }
            }
            if let Some(link) = link {
                write!(out, "](<{}>)", link.href).ok()?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exports_native_blocks_when_unambiguous_and_preserves_rich_fallbacks() {
        for source in [
            "# Title\n\n**bold** and *light* with [x](#x)",
            "- [x] walk\n- [ ] run",
            "3. three\n4. four",
            "> Quoted\n\nNext",
            "~~old~~ \x60code\x60",
            "| Day | Count |\n|---|---:|\n| Sun | 4 |",
        ] {
            let doc = StyledText::from_markdown(source).unwrap();
            let output = doc.to_markdown();
            assert!(!output.contains("<div>"), "{output}");
            assert_eq!(StyledText::from_markdown(&output).unwrap(), doc, "{output}");
        }
        for html in [
            "<p align='center'>**literal** <u>line</u></p>",
            "<table><tr><td>abc<table><tr><td>def</td></tr></table></td></tr></table>",
            "<p><span style='color:blue;font-size:200%'>[link](#hello)</span></p>",
        ] {
            let doc = StyledText::from_html(html).unwrap();
            let output = doc.to_markdown();
            assert_eq!(StyledText::from_markdown(&output).unwrap(), doc, "{output}");
            assert_eq!(StyledText::markdown_or_plain(&output), doc);
        }
    }
    #[test]
    fn does_not_emit_link_injection_or_image_sources() {
        let content = StyledText::from_plain_text("[x](file:///secret) <img src='x'>");
        let output = content.to_markdown();
        let read = StyledText::from_markdown(&output).unwrap();
        assert_eq!(read, content);
        assert!(read.links().is_empty());
        let styled = StyledText::from_markdown("one <u>two</u> *three*").unwrap();
        assert!(styled.runs()[0].style.underline);
        let mut live = crate::MarkdownStream::default();
        assert_eq!(live.update("one <u>two</u> *three*").unwrap(), styled);
        assert!(live.update("one <script>x</script>").is_err());
    }
}
