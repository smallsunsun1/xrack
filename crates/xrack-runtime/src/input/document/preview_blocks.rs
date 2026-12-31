//! Fault isolation for a live markup binding. A strict file import remains
//! atomic. Preview can keep independent neighbors while a user types markup.
use super::{ParagraphBuilder, StyledParagraph, StyledText};
use html5gum::{DefaultEmitter, Token, Tokenizer};
use pulldown_cmark::{Event, Parser};
use std::ops::Range;

const MAX_BLOCKS: usize = 4096;
const MAX_INPUT: usize = 1 << 20;

pub(super) fn recover(
    source: &str,
    markdown: bool,
    parse: impl Fn(&str) -> Option<StyledText>,
) -> Option<StyledText> {
    if source.len() > MAX_INPUT {
        return None;
    }
    let blocks = if markdown {
        markdown_blocks(source)
    } else {
        html_blocks(source)
    }?;
    if blocks.len() < 2 {
        return None;
    }
    let mut out = ParagraphBuilder::default();
    let mut paragraphs = Vec::new();
    let mut end = 0;
    let mut parsed = false;
    let mut after_grid = false;
    for (i, range) in blocks.into_iter().enumerate() {
        if !source.get(end..range.start)?.trim().is_empty() {
            return None;
        }
        end = range.end;
        let src = source.get(range)?.trim_end_matches(['\r', '\n']);
        let fragment = match parse(src) {
            Some(value) => {
                parsed = true;
                value
            }
            None => StyledText::from_plain_text(src),
        };
        let starts_grid = fragment.text().starts_with('\n') && fragment.table_cell_at(1).is_some();
        if i > 0 && !after_grid && !starts_grid {
            out.text.push('\n');
        }
        after_grid = fragment.text().ends_with('\n')
            && fragment.table_cell_at(fragment.text().len() - 1).is_some();
        let start = out.text.len();
        out.append_through(&fragment, 0..fragment.text().len());
        paragraphs.extend(fragment.paragraphs().iter().map(|p| StyledParagraph {
            start: start + p.start,
            end: start + p.end,
            style: p.style,
        }));
    }
    if !parsed || !source.get(end..)?.trim().is_empty() {
        return None;
    }
    out.finish().ok()?.with_paragraphs(paragraphs).ok()
}

fn markdown_blocks(input: &str) -> Option<Vec<Range<usize>>> {
    let mut ranges = Vec::new();
    let mut depth = 0usize;
    for (event, span) in
        Parser::new_ext(input, super::super::styled_text::Markdown::options()).into_offset_iter()
    {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    ranges.push(span);
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.checked_sub(1)?,
            Event::Rule if depth == 0 => ranges.push(span),
            _ => {}
        }
        if ranges.len() > MAX_BLOCKS {
            return None;
        }
    }
    (depth == 0).then_some(ranges)
}

fn html_blocks(input: &str) -> Option<Vec<Range<usize>>> {
    let mut ranges = Vec::new();
    let mut stack = Vec::new();
    let mut start = 0;
    let emitter = DefaultEmitter::<usize>::new_with_span();
    for item in Tokenizer::new_with_emitter(input, emitter) {
        match item.ok()? {
            Token::StartTag(tag) => {
                let name = std::str::from_utf8(&tag.name).ok()?;
                if stack.is_empty() {
                    if !matches!(
                        name,
                        "p" | "pre"
                            | "div"
                            | "section"
                            | "blockquote"
                            | "ol"
                            | "ul"
                            | "hr"
                            | "table"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                    ) {
                        return None;
                    }
                    start = tag.span.start;
                }
                if tag.self_closing || matches!(name, "img" | "br" | "hr") {
                    if stack.is_empty() {
                        ranges.push(start..tag.span.end);
                    }
                } else {
                    if stack.len() >= 128 {
                        return None;
                    }
                    stack.push(tag.name);
                }
            }
            Token::EndTag(tag) => {
                if stack.pop()? != tag.name {
                    return None;
                }
                if stack.is_empty() {
                    ranges.push(start..tag.span.end);
                }
            }
            Token::String(_) | Token::Comment(_) => {}
            _ => return None,
        }
        if ranges.len() > MAX_BLOCKS {
            return None;
        }
    }
    if !stack.is_empty() {
        ranges.push(start..input.len());
    }
    Some(ranges)
}
