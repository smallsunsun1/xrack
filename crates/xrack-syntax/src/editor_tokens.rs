//! Token locations shared by the LSP and saved-source semantic queries.
use std::ops::Range;

pub struct Token<'a> {
    pub text: &'a str,
    pub range: Range<usize>,
    // A cursor immediately after an unterminated string or comment is still inside it.
    opaque: Option<bool>,
}

impl Token<'_> {
    pub fn blocks_completion(&self, cursor: usize) -> bool {
        self.opaque.is_some_and(|closed| {
            self.range.start < cursor
                && (cursor < self.range.end || !closed && cursor == self.range.end)
        })
    }

    pub fn code(&self) -> bool {
        self.opaque.is_none()
    }

    pub fn quoted(&self) -> bool {
        self.opaque == Some(true) && self.text.starts_with('"')
    }
}

pub fn name(text: &str) -> bool {
    text.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
}

/// A tolerant token scan for locating the cursor in incomplete source. Parsing and
/// diagnostics still go through ANTLR.
pub fn scan(mut text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start = 0;
    while let Some(c) = text.chars().next() {
        let mut opaque = None;
        let len = if let Some(rest) = text.strip_prefix("//") {
            opaque = Some(false);
            2 + rest.find(['\r', '\n']).unwrap_or(rest.len())
        } else if let Some(rest) = text.strip_prefix("/*") {
            let end = rest.find("*/");
            opaque = Some(end.is_some());
            end.map_or(text.len(), |end| end + 4)
        } else if c == '"' {
            let (len, closed) = quoted(text);
            opaque = Some(closed);
            len
        } else if c.is_ascii_digit() {
            number(text)
        } else if c == '#' {
            1 + text
                .bytes()
                .skip(1)
                .take_while(u8::is_ascii_hexdigit)
                .count()
        } else if name(text) || c == '@' {
            text.bytes()
                .skip(1)
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                .count()
                + 1
        } else {
            [
                "<->", "<-", "::", ":=", "=>", "->", "+=", "-=", "==", "!=", "<=", ">=", "&&",
                "||", "..",
            ]
            .into_iter()
            .find(|operator| text.starts_with(operator))
            .map_or(c.len_utf8(), str::len)
        };
        if !c.is_whitespace() && c != '\u{feff}' {
            tokens.push(Token {
                text: &text[..len],
                range: start..start + len,
                opaque,
            });
        }
        start += len;
        text = &text[len..];
    }
    tokens
}

fn quoted(text: &str) -> (usize, bool) {
    let mut escaped = false;
    for (offset, c) in text.char_indices().skip(1) {
        match c {
            '\r' | '\n' => return (offset, false),
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return (offset + 1, true),
            _ => {}
        }
    }
    (text.len(), false)
}

fn number(text: &str) -> usize {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    if let Some(fraction) = text[end..].strip_prefix('.') {
        let count = digits(fraction);
        if count != 0 {
            end += 1 + count;
        }
    }
    if let Some(exponent) = text[end..].strip_prefix(['e', 'E']) {
        let sign = usize::from(exponent.starts_with(['+', '-']));
        let count = digits(&exponent[sign..]);
        if count != 0 {
            end += 1 + sign + count;
        }
    }
    if let Some(unit) = ["px", "ms", "deg", "%"].into_iter().find(|unit| {
        text[end..]
            .strip_prefix(unit)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    }) {
        end += unit.len();
    }
    end
}

pub fn declaration_range(tokens: &[Token<'_>], offset: usize, name: &str) -> Option<Range<usize>> {
    let start = tokens.partition_point(|token| token.range.start < offset);
    let mut code = tokens[start..].iter().filter(|token| token.code());
    let first = code.next()?;
    let token = match first.text {
        "export" => {
            code.next()?;
            code.next()?
        }
        "component" | "struct" | "callback" | "signal" | "function" => code.next()?,
        "pure" | "public" | "private" => {
            let mut kind = code.next()?;
            if kind.text == "pure" {
                kind = code.next()?;
            }
            match kind.text {
                "callback" | "function" => code.next()?,
                "property" => {
                    code.by_ref().find(|token| token.text == ">")?;
                    code.next()?
                }
                _ => return None,
            }
        }
        "property" | "in" | "out" | "in-out" => {
            code.by_ref().find(|token| token.text == ">")?;
            code.next()?
        }
        "if" | "for" => {
            // Element declarations with a guard or repeat prefix use :=.
            let mut previous = first;
            loop {
                let next = code.next()?;
                if next.text == ":=" {
                    break previous;
                }
                if matches!(next.text, "{" | ";" | "}") {
                    return None;
                }
                previous = next;
            }
        }
        _ => first,
    };
    (token.text == name
        || name
            .strip_prefix("XrImport")
            .and_then(|suffix| suffix.split_once('-'))
            .is_some_and(|(number, original)| {
                !number.is_empty()
                    && number.bytes().all(|byte| byte.is_ascii_digit())
                    && original == token.text
            }))
    .then(|| token.range.clone())
}

/// Locate the identifier selected by the semantic resolver in a dotted expression.
pub fn usage_range(
    tokens: &[Token<'_>],
    offset: usize,
    spelling: &str,
    segment: usize,
) -> Option<Range<usize>> {
    let index = tokens.partition_point(|token| token.range.start < offset);
    let mut code = tokens[index..].iter().filter(|token| token.code());
    let mut token = code.next().filter(|token| token.range.start == offset)?;
    if !spelling.is_empty() {
        for (part, name) in spelling.split('.').take(segment + 1).enumerate() {
            if part != 0 {
                code.next().filter(|token| token.text == ".")?;
                token = code.next()?;
            }
            if token.text != name {
                return None;
            }
        }
    }
    Some(token.range.clone())
}
