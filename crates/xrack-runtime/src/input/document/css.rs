//! Bounded, local CSS for document imports. Match local selectors against the open HTML ancestors.
//! There is no external lookup, URL evaluation or script execution.
use super::DocumentError;
use super::DocumentError::Markup;
use super::selectors::{self, Matches, Rule};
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
    } else if let Some(number) = value.strip_suffix("cm") {
        (number, 96. / 2.54)
    } else if let Some(number) = value.strip_suffix("pt") {
        (number, 96. / 72.)
    } else {
        return Err(Markup("expected an absolute size in px, pt or cm"));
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
    if value.ends_with("px") || value.ends_with("pt") || value.ends_with("cm") {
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
    levels: Vec<Vec<Matches>>,
    probes: usize,
    bytes: usize,
    expanded: usize,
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
            for selector in selectors::groups(selectors) {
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
        self.levels.clear();
        Ok(())
    }

    fn advance(&mut self, tag: &html5gum::StartTag<()>, depth: usize) -> Result<()> {
        for (key, limit) in [("class", 1024), ("id", 256)] {
            if tag
                .attributes
                .get(key.as_bytes())
                .is_some_and(|v| v.value.len() > limit)
            {
                return Err(Markup("stylesheet identifier limit exceeded"));
            }
        }
        // Successful declarations and unsuccessful selector probes both
        // consume a bounded budget when parsing clipboard data.
        self.probes = self.probes.saturating_add(self.rules.len());
        if self.probes > 16 * 1024 * 1024 {
            return Err(Markup("stylesheet match limit exceeded"));
        }
        self.levels.truncate(depth + 1);
        if self.levels.len() == depth {
            self.levels.push(vec![Matches::default(); self.rules.len()]);
        }
        let (above, current) = self.levels.split_at_mut(depth);
        for (index, (rule, state)) in self.rules.iter().zip(current[0].iter_mut()).enumerate() {
            let parent = above.last().map_or_else(Default::default, |v| v[index]);
            rule.advance(tag, parent, state);
        }
        Ok(())
    }

    pub(super) fn resolve<'a, 'p>(
        &mut self,
        tag: &html5gum::StartTag<()>,
        inline: &'a str,
        parents: impl ExactSizeIterator<Item = &'p html5gum::StartTag<()>>,
    ) -> Result<Cow<'a, str>> {
        check_local(inline)?;
        if self.rules.is_empty() {
            return Ok(Cow::Borrowed(inline));
        }
        let depth = parents.len();
        // A style block in <head> can mention the already open <html>.
        for (i, p) in parents.enumerate().skip(self.levels.len()) {
            self.advance(p, i)?;
        }
        self.advance(tag, depth)?;
        let mut css = String::new();
        for (rule, state) in self.rules.iter().zip(&self.levels[depth]) {
            if !rule.selected(*state) {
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
