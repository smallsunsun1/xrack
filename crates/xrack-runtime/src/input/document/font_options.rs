//! Validated font settings. Tags are kept in canonical order so equivalent
//! settings share shaping and layout cache entries, regardless of CSS order.
use std::{
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct InlineFontWeight(u16);
impl InlineFontWeight {
    pub const fn new(value: u16) -> Option<Self> {
        if value >= 1 && value <= 1000 {
            Some(Self(value))
        } else {
            None
        }
    }
    pub const fn value(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Debug)]
enum Tags<T: 'static> {
    Static(&'static [([u8; 4], T)]),
    Owned(Arc<[([u8; 4], T)]>),
}

impl<T> Default for Tags<T> {
    fn default() -> Self {
        Self::Static(&[])
    }
}

impl<T> Tags<T> {
    fn pairs(&self) -> &[([u8; 4], T)] {
        match self {
            Self::Static(s) => s,
            Self::Owned(s) => s,
        }
    }

    fn parse(input: &str, limit: usize, value: impl Fn(&str) -> Option<T>) -> Option<Self> {
        let input = input.trim();
        if input.is_empty() || input.eq_ignore_ascii_case("normal") {
            return Some(Self::default());
        }
        if input.len() > 2048 {
            return None;
        }
        let mut entries = std::collections::BTreeMap::new();
        for setting in input.split(',') {
            let setting = setting.trim();
            let (name, suffix) =
                if let Some(quote) = setting.chars().next().filter(|c| matches!(c, '\'' | '"')) {
                    setting[1..].split_once(quote)?
                } else {
                    let end = setting
                        .find(['=', ' ', '\t', '\r', '\n'])
                        .unwrap_or(setting.len());
                    setting.split_at(end)
                };
            let tag: [u8; 4] = name.as_bytes().try_into().ok()?;
            if !tag.iter().all(u8::is_ascii_alphanumeric) {
                return None;
            }
            let suffix = suffix.trim();
            let operand = if let Some(s) = suffix.strip_prefix('=') {
                let s = s.trim();
                if s.is_empty() {
                    return None;
                }
                s
            } else {
                suffix
            };
            entries.insert(tag, value(operand)?);
            if entries.len() > limit {
                return None;
            }
        }
        Some(Self::Owned(entries.into_iter().collect::<Vec<_>>().into()))
    }
}
impl<T: PartialEq> PartialEq for Tags<T> {
    fn eq(&self, other: &Self) -> bool {
        self.pairs() == other.pairs()
    }
}
impl<T: Eq> Eq for Tags<T> {}
impl<T: Hash> Hash for Tags<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.pairs().hash(h);
    }
}

/// OpenType feature tags and nonnegative alternate indices, for example
/// 'liga' off, 'tnum' on or ss01=1. Disabled toggles remain explicit.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct OpenTypeFeatures(Tags<u16>);

impl OpenTypeFeatures {
    pub const MAX_TAGS: usize = 32;
    pub fn parse(input: &str) -> Option<Self> {
        Tags::parse(input, Self::MAX_TAGS, |value| match value {
            "" | "on" => Some(1),
            "off" => Some(0),
            _ => value.parse::<u16>().ok(),
        })
        .map(Self)
    }
    pub(super) fn set_flag(&mut self, tag: [u8; 4], enabled: bool) -> bool {
        let mut settings = self.settings().to_vec();
        match settings.binary_search_by_key(&tag, |(name, _)| *name) {
            Ok(i) => settings[i].1 = u16::from(enabled),
            Err(i) if settings.len() < Self::MAX_TAGS => {
                settings.insert(i, (tag, u16::from(enabled)))
            }
            _ => return false,
        }
        self.0 = Tags::Owned(settings.into());
        true
    }

    pub fn settings(&self) -> &[([u8; 4], u16)] {
        self.0.pairs()
    }
    #[doc(hidden)]
    pub const fn from_compiled(settings: &'static [([u8; 4], u16)]) -> Self {
        Self(Tags::Static(settings))
    }
}

/// Variable font axes in user design coordinates. Conversion to signed
/// OpenType 16.16 units makes equality, storage and undo deterministic.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct FontVariations(Tags<i32>);

impl FontVariations {
    pub const MAX_TAGS: usize = 8;
    pub fn parse(input: &str) -> Option<Self> {
        Tags::parse(input, Self::MAX_TAGS, |value| {
            let fixed = (value.parse::<f64>().ok()? * 65536.).round();
            (f64::from(i32::MIN)..=f64::from(i32::MAX))
                .contains(&fixed)
                .then_some(fixed as i32)
        })
        .map(Self)
    }
    pub fn settings(&self) -> impl Iterator<Item = ([u8; 4], f64)> + '_ {
        self.0
            .pairs()
            .iter()
            .map(|(k, v)| (*k, f64::from(*v) / 65536.))
    }
    pub fn value(&self, tag: &[u8; 4]) -> Option<f64> {
        self.settings().find_map(|(t, v)| (t == *tag).then_some(v))
    }
    #[doc(hidden)]
    pub fn fixed(&self) -> &[([u8; 4], i32)] {
        self.0.pairs()
    }
    #[doc(hidden)]
    pub const fn from_compiled(settings: &'static [([u8; 4], i32)]) -> Self {
        Self(Tags::Static(settings))
    }
}

fn write_settings<T: fmt::Display>(
    f: &mut fmt::Formatter<'_>,
    values: impl Iterator<Item = ([u8; 4], T)>,
) -> fmt::Result {
    for (index, (tag, value)) in values.enumerate() {
        if index != 0 {
            f.write_str(", ")?;
        }
        // Generated literals use the same grammar as parsed settings.
        if !tag.iter().all(u8::is_ascii_alphanumeric) {
            continue;
        }
        let name = std::str::from_utf8(&tag).map_err(|_| fmt::Error)?;
        write!(f, "'{name}' {value}")?;
    }
    Ok(())
}
impl fmt::Display for OpenTypeFeatures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_settings(f, self.settings().iter().copied())
    }
}
impl fmt::Display for FontVariations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_settings(f, self.settings())
    }
}
