//! Bounded, local CSS for document imports. Match local selectors against the open HTML ancestors.
//! There is no external lookup, URL evaluation or script execution.
use super::DocumentError;
use super::DocumentError::Markup;
use crate::{Color, InlineFontSize, LineScale, ParagraphLineHeight, ParagraphSpace, TextDistance};
use std::borrow::Cow;

type Result<T> = std::result::Result<T, DocumentError>;
const CSS_LIMIT: usize = 64 * 1024;
const EXPANSION_LIMIT: usize = 4 * 1024 * 1024;
const RULE_LIMIT: usize = 256;

pub(super) fn color(input: &str) -> Result<Color> {
    if input.eq_ignore_ascii_case("transparent") {
        return Ok(Color(0));
    }
    let value = input
        .parse::<svgtypes::Color>()
        .map_err(|_| Markup("unsupported color"))?;
    Ok(Color(u32::from_be_bytes([
        value.red,
        value.green,
        value.blue,
        value.alpha,
    ])))
}

pub(super) fn pixels(value: &str) -> Result<f64> {
    if value == "0" {
        return Ok(0.);
    }
    let (number, scale) = if let Some(number) = value.strip_suffix("px") {
        (number, 1.)
    } else if let Some(number) = value.strip_suffix("pt") {
        (number, 96. / 72.)
    } else {
        return Err(Markup("expected an absolute size in px or pt"));
    };
    let n = number
        .trim()
        .parse::<f64>()
        .map_err(|_| Markup("invalid absolute size"))?
        * scale;
    n.is_finite()
        .then_some(n)
        .ok_or(Markup("invalid absolute size"))
}

pub(super) fn distance(value: &str) -> Result<TextDistance> {
    TextDistance::from_pixels(pixels(value)?)
        .ok_or(Markup("spacing outside -512..512 logical pixels"))
}

pub(super) fn margin(value: &str) -> Result<ParagraphSpace> {
    ParagraphSpace::from_pixels(pixels(value)?)
        .ok_or(Markup("margin outside 0..512 logical pixels"))
}

pub(super) fn margins(value: &str) -> Result<[ParagraphSpace; 4]> {
    let mut sides = value.split_ascii_whitespace().map(margin);
    let top = sides.next().ok_or(Markup("empty margin"))??;
    let right = sides.next().transpose()?.unwrap_or(top);
    let bottom = sides.next().transpose()?.unwrap_or(top);
    let left = sides.next().transpose()?.unwrap_or(right);
    if sides.next().is_some() {
        return Err(Markup("too many margin values"));
    }
    Ok([top, right, bottom, left])
}

pub(super) fn line_height(value: &str) -> Result<ParagraphLineHeight> {
    if value.eq_ignore_ascii_case("normal") {
        return Ok(ParagraphLineHeight::Natural);
    }
    if value.ends_with("px") || value.ends_with("pt") {
        return InlineFontSize::from_pixels(pixels(value)?)
            .map(ParagraphLineHeight::Fixed)
            .ok_or(Markup("line height outside 1..512 logical pixels"));
    }
    let (number, unit) = value.strip_suffix('%').map_or((value, 1.), |n| (n, 100.));
    let factor = number
        .parse::<f64>()
        .map_err(|_| Markup("invalid line height"))?
        / unit;
    LineScale::new(factor)
        .map(ParagraphLineHeight::Multiple)
        .ok_or(Markup("line height factor outside 0.1..10"))
}

pub(super) fn inline_property(name: &str) -> bool {
    matches!(
        name,
        "font"
            | "text-transform"
            | "font-variant"
            | "font-kerning"
            | "font-weight"
            | "font-style"
            | "font-family"
            | "font-size"
            | "color"
            | "text-decoration"
            | "word-spacing"
            | "letter-spacing"
            | "font-feature-settings"
            | "font-variation-settings"
    )
}

#[derive(Default)]
pub(super) struct StyleSheet {
    rules: Vec<Rule>,
    bytes: usize,
    expanded: usize,
}

struct Rule {
    terms: Vec<Selector>,
    specificity: (usize, usize, usize),
    declarations: std::sync::Arc<str>,
}

#[derive(Default)]
struct Selector {
    tag: String,
    classes: Vec<String>,
    id: Option<String>,
    direct: bool,
}

impl Selector {
    fn parse(input: &str, direct: bool) -> Result<Self> {
        let mut term = Self {
            direct,
            ..Default::default()
        };
        let mut tail = input;
        while !tail.is_empty() {
            let prefix = tail.as_bytes()[0];
            if matches!(prefix, b'.' | b'#') {
                tail = &tail[1..];
            }
            let end = tail.find(['.', '#']).unwrap_or(tail.len());
            let name = &tail[..end];
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            {
                if prefix == b'*' && name == "*" {
                    tail = &tail[end..];
                    continue;
                }
                return Err(Markup("unsupported stylesheet selector"));
            }
            match prefix {
                b'.' => term.classes.push(name.into()),
                b'#' if term.id.is_some() => return Err(Markup("duplicate selector id")),
                b'#' => term.id = Some(name.into()),
                _ => term.tag = name.to_ascii_lowercase(),
            }
            tail = &tail[end..];
        }
        Ok(term)
    }
    fn matches(&self, (name, class, id): (&str, &str, &str)) -> bool {
        (self.tag.is_empty() || self.tag == name)
            && self.id.as_ref().is_none_or(|v| v == id)
            && self
                .classes
                .iter()
                .all(|v| class.split_ascii_whitespace().any(|s| s == v))
    }
}

impl Rule {
    fn parse(input: &str, declarations: std::sync::Arc<str>) -> Result<Self> {
        if input.len() > 160 {
            return Err(Markup("selector too long"));
        }
        let mut terms = Vec::new();
        let mut direct = false;
        let mut specificity = (0, 0, 0);
        for part in input.replace('>', " > ").split_ascii_whitespace() {
            if part == ">" {
                if direct || terms.is_empty() {
                    return Err(Markup("invalid child selector"));
                }
                direct = true;
                continue;
            }
            if terms.len() >= 8 {
                return Err(Markup("selector depth exceeded"));
            }
            let term = Selector::parse(part, direct)?;
            specificity.0 += usize::from(term.id.is_some());
            specificity.1 += term.classes.len();
            specificity.2 += usize::from(!term.tag.is_empty());
            terms.push(term);
            direct = false;
        }
        if direct || terms.is_empty() {
            return Err(Markup("incomplete selector"));
        }
        Ok(Self {
            terms,
            specificity,
            declarations,
        })
    }

    fn matches<'a>(
        &self,
        node: (&str, &str, &str),
        parents: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> bool {
        let last = self.terms.len() - 1;
        if !self.terms[last].matches(node) {
            return false;
        }
        if last == 0 {
            return true;
        }
        // Keep all candidates when a descendant selector can start at
        // several ancestors. No recursion or backtracking over the tree.
        let mut matched = 1u16 << last;
        for parent in parents {
            let mut next = 0;
            for i in 1..=last {
                if matched & (1 << i) == 0 {
                    continue;
                }
                if !self.terms[i].direct {
                    next |= 1 << i;
                }
                if self.terms[i - 1].matches(parent) {
                    next |= 1 << (i - 1);
                }
            }
            if next & 1 != 0 {
                return true;
            }
            if next == 0 {
                return false;
            }
            matched = next;
        }
        false
    }
}

// Parse only local declarations. Disallow resource-bearing syntax even in an
// unused selector. A malformed sheet cannot trigger an asset resolver.
pub(super) fn check_local(input: &str) -> Result<()> {
    if input.len() > CSS_LIMIT || input.contains(['@', '\\', '{', '}']) || input.contains("/*") {
        return Err(Markup("unsupported stylesheet syntax"));
    }
    for (i, _) in input.match_indices('(') {
        let word = input[..i]
            .trim_end()
            .rsplit(|c: char| !c.is_ascii_alphabetic())
            .next()
            .unwrap_or("");
        if !["rgb", "rgba", "hsl", "hsla"]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(word))
        {
            return Err(Markup("unsupported stylesheet function"));
        }
    }
    Ok(())
}

impl StyleSheet {
    pub(super) fn extend(&mut self, mut input: &str) -> Result<()> {
        self.bytes = self.bytes.saturating_add(input.len());
        if self.bytes > CSS_LIMIT {
            return Err(Markup("stylesheet size limit exceeded"));
        }
        while !input.trim().is_empty() {
            let (selectors, rest) = input
                .split_once('{')
                .ok_or(Markup("expected stylesheet rule"))?;
            let (css, tail) = rest
                .split_once('}')
                .ok_or(Markup("unclosed stylesheet rule"))?;
            check_local(css)?;
            let declarations: std::sync::Arc<str> = css.trim().into();
            for selector in selectors.split(',') {
                if self.rules.len() >= RULE_LIMIT {
                    return Err(Markup("too many stylesheet selectors"));
                }
                self.rules
                    .push(Rule::parse(selector.trim(), declarations.clone())?);
            }
            input = tail;
        }
        // Stable ordering preserves the last declaration at equal specificity.
        self.rules.sort_by_key(|r| r.specificity);
        Ok(())
    }

    pub(super) fn resolve<'a, 'p>(
        &mut self,
        name: &str,
        class: &str,
        id: &str,
        inline: &'a str,
        parents: impl Iterator<Item = (&'p str, &'p str, &'p str)> + Clone,
    ) -> Result<Cow<'a, str>> {
        check_local(inline)?;
        if self.rules.is_empty() {
            return Ok(Cow::Borrowed(inline));
        }
        if class.len() > 1024 || id.len() > 256 {
            return Err(Markup("stylesheet identifier limit exceeded"));
        }
        let mut css = String::new();
        for rule in &self.rules {
            if !rule.matches((name, class, id), parents.clone()) {
                continue;
            }
            self.expanded = self.expanded.saturating_add(1 + rule.declarations.len());
            if self.expanded > EXPANSION_LIMIT
                || css.len() + rule.declarations.len() + inline.len() >= CSS_LIMIT
            {
                return Err(Markup("stylesheet expansion limit exceeded"));
            }
            css.push_str(&rule.declarations);
            css.push(';');
        }
        if css.is_empty() {
            return Ok(Cow::Borrowed(inline));
        }
        css.push_str(inline);
        Ok(Cow::Owned(css))
    }
}

pub(super) fn width(value: &str) -> Result<crate::TableWidth> {
    use crate::TableWidth;
    let value = value.trim();
    if value.eq_ignore_ascii_case("auto") {
        return Ok(TableWidth::Auto);
    }
    let width = if let Some(percent) = value.strip_suffix('%') {
        let n = percent
            .parse::<f64>()
            .map_err(|_| Markup("invalid percentage width"))?;
        if !(0.01..=100.).contains(&n) {
            return Err(Markup("table width outside 0.01..100%"));
        }
        TableWidth::Percent((n * 100.).round() as u16)
    } else {
        let px = value
            .parse::<f64>()
            .ok()
            .map_or_else(|| pixels(value), Ok)?;
        if !(1.0..=16384.).contains(&px) {
            return Err(Markup("table width outside 1..16384px"));
        }
        TableWidth::Pixels(px.round() as u16)
    };
    Ok(width)
}

pub(super) fn table_distance(value: &str) -> Result<ParagraphSpace> {
    if let Ok(px) = value.parse::<f64>() {
        ParagraphSpace::from_pixels(px).ok_or(Markup("invalid table dimension"))
    } else {
        margin(value)
    }
}

/// Split border shorthand on whitespace outside color functions. CSS
/// functions are parsed by the color reader and never evaluated as URLs.
fn border_values(value: &str) -> Result<Vec<&str>> {
    let mut level = 0u8;
    let mut words = Vec::new();
    let mut start = None;
    for (at, ch) in value.char_indices() {
        if ch.is_ascii_whitespace() && level == 0 {
            if let Some(from) = start.take() {
                words.push(&value[from..at]);
                if words.len() > 4 {
                    return Err(Markup("too many border values"));
                }
            }
            continue;
        }
        start.get_or_insert(at);
        match ch {
            '(' if level == 0 => level = 1,
            ')' if level == 1 => level = 0,
            '(' | ')' => return Err(Markup("invalid border color")),
            _ => {}
        }
    }
    if let Some(from) = start {
        words.push(&value[from..]);
    }
    if level != 0 || words.is_empty() || words.len() > 4 {
        return Err(Markup("invalid border declaration"));
    }
    Ok(words)
}

fn border_width(value: &str) -> Result<ParagraphSpace> {
    margin(match value {
        "thin" => "1px",
        "medium" => "3px",
        "thick" => "5px",
        v => v,
    })
}

fn border_shorthand(words: &[&str]) -> Result<crate::TableBorder> {
    let mut edge = crate::TableBorder::default();
    for word in words {
        if let Some(style) = crate::TableBorderStyle::parse(word) {
            if edge.style.replace(style).is_some() {
                return Err(Markup("duplicate border style"));
            }
        } else if let Ok(width) = border_width(word) {
            if edge.width.replace(width).is_some() {
                return Err(Markup("duplicate border width"));
            }
        } else if edge.color.replace(color(word)?).is_some() {
            return Err(Markup("duplicate border color"));
        }
    }
    Ok(edge)
}

pub(super) fn border(key: &str, value: &str, all: &mut [crate::TableBorder]) -> Result<()> {
    let mut property = key
        .strip_prefix("border")
        .ok_or(Markup("invalid border key"))?;
    let mut selected = &mut *all;
    if selected.len() == 4 {
        for (i, side) in ["-top", "-right", "-bottom", "-left"].iter().enumerate() {
            if let Some(key) = property.strip_prefix(side) {
                selected = &mut selected[i..=i];
                property = key;
                break;
            }
        }
    }
    let words = border_values(value)?;
    if property.is_empty() {
        selected.fill(border_shorthand(&words)?);
        return Ok(());
    }
    if words.len() > selected.len() {
        return Err(Markup("too many values for one border"));
    }
    let indices = match words.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        _ => [0, 1, 2, 3],
    };
    for (edge, i) in selected.iter_mut().zip(indices) {
        let part = words[i];
        match property {
            "-color" => edge.color = Some(color(part)?),
            "-width" => edge.width = Some(border_width(part)?),
            "-style" => {
                edge.style = Some(
                    crate::TableBorderStyle::parse(part)
                        .ok_or(Markup("unsupported border style"))?,
                )
            }
            _ => return Err(Markup("unsupported border property")),
        }
    }
    Ok(())
}

pub(super) fn pairs(input: &str) -> Result<Vec<(&str, &str)>> {
    input
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|entry| {
            entry
                .split_once(':')
                .map(|(k, v)| (k.trim(), v.trim()))
                .ok_or(Markup("invalid style attribute"))
        })
        .collect()
}
