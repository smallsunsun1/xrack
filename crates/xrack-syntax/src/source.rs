//! Shared source coordinates for editor and offline diagnostics.
use crate::ast::Span;

/// Translate a one-based parser location using the byte starts of all lines (including 0).
pub fn byte_offset(text: &str, lines: &[usize], span: Span) -> usize {
    let line = span.line.saturating_sub(1).min(lines.len() - 1);
    let mut start = lines[line];
    let end = lines.get(line + 1).copied().unwrap_or(text.len());
    if line == 0 && text.starts_with('\u{feff}') {
        start += '\u{feff}'.len_utf8(); // The parser strips the initial BOM.
    }
    let text = text[start..end].trim_end_matches(['\r', '\n']);
    // ANTLR columns count Unicode scalar values. Convert to bytes first.
    start
        + text
            .char_indices()
            .nth(span.column.saturating_sub(1))
            .map_or(text.len(), |(i, _)| i)
}

/// Byte width to highlight at the diagnostic's starting position.
pub fn diagnostic_width(rest: &str, semantic: bool) -> usize {
    // The compiler supplies a start point. Highlight the identifier or one character.
    let intrinsic_prefix = usize::from(rest.starts_with('@'));
    let word = rest[intrinsic_prefix..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        .count();
    let mut width = if word > 0 {
        intrinsic_prefix + word
    } else {
        rest.chars()
            .next()
            .filter(|c| !matches!(c, '\r' | '\n'))
            .map_or(0, char::len_utf8)
    };
    if semantic
        && crate::builtins::NAMESPACES.contains(&&rest[..width])
        && let Some(member) = rest[width..].strip_prefix('.')
    {
        width += 1 + member
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            .count();
    }
    width
}
