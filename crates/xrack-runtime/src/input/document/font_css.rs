//! Bounded inline font declarations. Families are local names only.
use super::{DocumentError, InlineFontSize, InlineFontWeight, LineScale, TextStyle, css};
use DocumentError::Markup;
type Result<T> = std::result::Result<T, DocumentError>;

pub(super) fn family(style: &mut TextStyle, input: &str) -> Result<()> {
    let mut first = None;
    for entry in input.split(',') {
        let entry = entry.trim();
        let name = entry
            .strip_prefix('\'')
            .and_then(|n| n.strip_suffix('\''))
            .or_else(|| entry.strip_prefix('"').and_then(|n| n.strip_suffix('"')))
            .unwrap_or(entry);
        let named = crate::FontFamilyName::new(name).ok_or(Markup("invalid local font name"))?;
        first.get_or_insert(named);
    }
    style.monospace = first
        .as_ref()
        .is_some_and(|s| s.as_str().eq_ignore_ascii_case("monospace"));
    style.font_family = if style.monospace { None } else { first };
    Ok(())
}

pub(super) fn scale(style: &mut TextStyle, factor: f64, inherit: bool) -> Result<()> {
    if inherit && let Some(base) = style.font_size {
        style.font_size = Some(
            InlineFontSize::from_pixels(f64::from(base.pixels()) * factor)
                .ok_or(Markup("relative font size is out of range"))?,
        );
        return Ok(());
    }
    let base = if inherit {
        style.font_scale.map_or(1., |n| f64::from(n.factor()))
    } else {
        1.
    };
    style.font_scale =
        Some(LineScale::new(base * factor).ok_or(Markup("font scale outside 0.1..10"))?);
    style.font_size = None;
    Ok(())
}

pub(super) fn size(style: &mut TextStyle, input: &str) -> Result<()> {
    let factor = match input {
        "xx-small" => 0.6,
        "x-small" => 0.75,
        "small" => 0.833,
        "medium" => 1.0,
        "large" => 1.2,
        "x-large" => 1.5,
        "xx-large" => 2.0,
        "smaller" => return scale(style, 1. / 1.2, true),
        "larger" => return scale(style, 1.2, true),
        value if value.ends_with('%') || value.ends_with("em") => {
            let (n, unit) = if let Some(percent) = value.strip_suffix('%') {
                (percent, 100.)
            } else {
                (value.trim_end_matches("em"), 1.)
            };
            let n = n
                .parse::<f64>()
                .map_err(|_| Markup("invalid relative font size"))?;
            return scale(style, n / unit, true);
        }
        _ => {
            style.font_size = Some(
                InlineFontSize::from_pixels(css::pixels(input)?)
                    .ok_or(Markup("font size outside 1..512 logical pixels"))?,
            );
            style.font_scale = None;
            return Ok(());
        }
    };
    scale(style, factor, false)
}

pub(super) fn legacy_size(style: &mut TextStyle, input: &str) -> Result<()> {
    let n = input
        .trim()
        .parse::<i32>()
        .map_err(|_| Markup("invalid HTML font size"))?;
    let index = if input.trim().starts_with(['+', '-']) {
        n.saturating_add(3)
    } else {
        n
    };
    let keyword = [
        "x-small", "small", "medium", "large", "x-large", "xx-large", "xx-large",
    ][(index.clamp(1, 7) - 1) as usize];
    size(style, keyword)
}

pub(super) fn flag(style: &mut TextStyle, tag: [u8; 4], enabled: bool) -> Result<()> {
    if style
        .font_features
        .get_or_insert_with(Default::default)
        .set_flag(tag, enabled)
    {
        Ok(())
    } else {
        Err(Markup("too many OpenType features"))
    }
}

pub(super) fn shorthand(style: &mut TextStyle, mut input: &str) -> Result<()> {
    style.bold = false;
    style.font_weight = None;
    style.italic = false;
    loop {
        let token = input
            .split_ascii_whitespace()
            .next()
            .ok_or(Markup("missing font size"))?;
        input = input[token.len()..].trim_start();
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "italic" | "oblique" => style.italic = true,
            "small-caps" => flag(style, *b"smcp", true)?,
            "normal" => {}
            "bold" => style.bold = true,
            n if n.as_bytes().iter().all(u8::is_ascii_digit) => {
                let weight = n
                    .parse()
                    .ok()
                    .and_then(InlineFontWeight::new)
                    .ok_or(Markup("invalid font weight"))?;
                style.set_font_weight(Some(weight));
            }
            v => {
                size(style, v)?;
                return family(style, input);
            }
        }
    }
}
