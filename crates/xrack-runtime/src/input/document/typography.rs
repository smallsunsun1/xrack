//! Inline font choices are immutable document data. No font files, system font
//! IDs or renderer objects cross the runtime boundary.
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Authored logical pixels in 1/64 px units. The same finite bounds apply
/// to CSS input, editor commands and persisted run data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InlineFontSize(u16);

impl InlineFontSize {
    pub fn from_pixels(pixels: f64) -> Option<Self> {
        (1.0..=512.0)
            .contains(&pixels)
            .then(|| Self((pixels * 64.0).round() as u16))
    }
    pub fn pixels(self) -> f32 {
        f32::from(self.0) / 64.0
    }
    #[doc(hidden)]
    pub const fn from_units(units: u16) -> Option<Self> {
        if units >= 64 && units <= 512 * 64 {
            Some(Self(units))
        } else {
            None
        }
    }
    #[doc(hidden)]
    pub const fn units(self) -> u16 {
        self.0
    }
}

/// Baseline position within a line. Superscript and subscript are exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextBaseline {
    #[default]
    Normal,
    Superscript,
    Subscript,
}

#[derive(Debug, Clone)]
enum FamilyStorage {
    Compiled(&'static str),
    Named(Arc<str>),
}

/// A single local family name. Quoting and CSS lists are handled at the
/// markup boundary. Keep runtime names shared and owned by the document.
#[derive(Clone, Debug)]
pub struct FontFamilyName(FamilyStorage);

impl FontFamilyName {
    pub fn new(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.is_empty()
            || value.len() > 256
            || value
                .chars()
                .any(|ch| !(ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-' | '.')))
        {
            return None;
        }
        Some(Self(FamilyStorage::Named(value.into())))
    }
    #[doc(hidden)]
    pub const fn from_compiled(value: &'static str) -> Self {
        Self(FamilyStorage::Compiled(value))
    }
    pub fn as_str(&self) -> &str {
        match &self.0 {
            FamilyStorage::Compiled(value) => value,
            FamilyStorage::Named(value) => value,
        }
    }
}
impl PartialEq for FontFamilyName {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for FontFamilyName {}
impl Hash for FontFamilyName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

/// Case affects the painted glyphs, with all cursor and clipboard offsets
/// referencing the original UTF-8. A scalar may expand to several glyphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

impl TextTransform {
    pub fn css(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Uppercase => "uppercase",
            Self::Lowercase => "lowercase",
            Self::Capitalize => "capitalize",
        }
    }
    pub fn from_css(value: &str) -> Option<Self> {
        Some(match value {
            "none" => Self::None,
            "uppercase" => Self::Uppercase,
            "lowercase" => Self::Lowercase,
            "capitalize" => Self::Capitalize,
            _ => return None,
        })
    }
    pub fn display(self, text: &str) -> std::borrow::Cow<'_, str> {
        if self == Self::None {
            return std::borrow::Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        self.map(text, |_, ch| out.push(ch));
        std::borrow::Cow::Owned(out)
    }

    /// The mapping is used only by the shaper. Selection, links and
    /// accessibility do not need an additional copy of the visible text.
    #[doc(hidden)]
    pub fn shape_text(self, text: &str) -> (std::borrow::Cow<'_, str>, Vec<usize>) {
        if self == Self::None || text.is_ascii() {
            return (self.display(text), Vec::new());
        }
        let mut out = String::with_capacity(text.len());
        let mut offsets = Vec::with_capacity(text.len());
        self.map(text, |source, ch| {
            out.push(ch);
            offsets.resize(out.len(), source);
        });
        (std::borrow::Cow::Owned(out), offsets)
    }
    fn map(self, text: &str, mut emit: impl FnMut(usize, char)) {
        use unicode_segmentation::UnicodeSegmentation;
        let mut starts = text.unicode_word_indices().map(|(i, _)| i).peekable();
        for (i, ch) in text.char_indices() {
            if self == Self::Uppercase
                || self == Self::Capitalize && starts.next_if_eq(&i).is_some()
            {
                for mapped in ch.to_uppercase() {
                    emit(i, mapped);
                }
            } else if self == Self::Lowercase {
                for mapped in ch.to_lowercase() {
                    emit(i, mapped);
                }
            } else {
                emit(i, ch);
            }
        }
    }
}
