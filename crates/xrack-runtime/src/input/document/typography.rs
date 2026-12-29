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
