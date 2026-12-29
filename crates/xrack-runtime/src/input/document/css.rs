//! Bounded, local CSS for document imports. Only simple selectors participate.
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
        "font-weight"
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
    element: String,
    class: Option<String>,
    id: Option<String>,
    declarations: std::sync::Arc<str>,
}

impl Rule {
    fn parse(selector: &str, declarations: std::sync::Arc<str>) -> Result<Self> {
        fn valid(name: &str) -> bool {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        }
        let (head, id) = selector
            .split_once('#')
            .map_or((selector, None), |(h, id)| (h, Some(id)));
        let (element, class) = head
            .split_once('.')
            .map_or((head, None), |(e, c)| (e, Some(c)));
        if selector.is_empty()
            || selector.len() > 160
            || (!element.is_empty() && !valid(element))
            || id.is_some_and(|s| !valid(s))
            || class.is_some_and(|s| !valid(s))
        {
            return Err(Markup("unsupported stylesheet selector"));
        }
        Ok(Self {
            element: element.to_ascii_lowercase(),
            class: class.map(Into::into),
            id: id.map(Into::into),
            declarations,
        })
    }
    fn matches(&self, tag: &str, classes: &str, id: &str) -> bool {
        (self.element.is_empty() || self.element == tag)
            && self.id.as_ref().is_none_or(|v| v == id)
            && self
                .class
                .as_ref()
                .is_none_or(|v| classes.split_ascii_whitespace().any(|s| s == v))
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
        self.rules
            .sort_by_key(|r| (r.id.is_some(), r.class.is_some(), !r.element.is_empty()));
        Ok(())
    }

    pub(super) fn resolve<'a>(
        &mut self,
        name: &str,
        class: &str,
        id: &str,
        inline: &'a str,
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
            if !rule.matches(name, class, id) {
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

pub(super) fn border(
    value: &str,
    thickness: &mut Option<ParagraphSpace>,
    ink: &mut Option<Color>,
) -> Result<()> {
    let mut parts = value.split_ascii_whitespace();
    let first = parts.next().ok_or(Markup("empty border"))?;
    if first == "none" || first == "0" {
        *thickness = Some(ParagraphSpace::default());
    } else {
        *thickness = Some(margin(first)?);
        if let Some(style) = parts.next() {
            if style != "solid" {
                return Err(Markup("expected solid border"));
            }
            if let Some(tint) = parts.next() {
                *ink = Some(color(tint)?);
            }
        }
    }
    if parts.next().is_some() {
        return Err(Markup("invalid border"));
    }
    Ok(())
}
