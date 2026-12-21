//! Shaped outline text converted to the same triangle meshes as other geometry.

mod fonts;
mod outline;

use fonts::FontSources;
pub use fonts::SceneTextFonts;
use outline::Outlines;

use super::{
    extrusion::FilledOutline,
    geometry::{GeometryRecipe, OutlineSource},
};
use crate::Font;

const MAX_TEXT_BYTES: usize = 4096;
const MAX_GLYPHS: usize = 256;

#[derive(Clone, Copy)]
pub(super) struct TextGeometry<'a> {
    pub text: &'a str,
    pub font: Option<&'a Font>,
    pub scale: f64,
    pub depth: f64,
    pub fonts: SceneTextFonts<'a>,
}

#[derive(Clone, PartialEq)]
pub(super) struct TextOutline {
    text: String,
    font: Font,
    fonts: FontSources,
}

impl TextOutline {
    pub(super) fn fill(&self) -> Option<FilledOutline> {
        let mut outline = Outlines::new();
        let tolerance = (0.25 / self.font.size.0 as f32).clamp(0.0003, 0.025);
        let embedded = self.fonts.embedded();
        fonts::shape(
            &self.text,
            &self.font,
            embedded.as_deref(),
            |face, glyph, origin, scale| outline.add_glyph(face, glyph, origin, scale, tolerance),
        )?;
        outline.fill()
    }
}

impl TextGeometry<'_> {
    pub(super) fn recipe(self) -> Result<Option<GeometryRecipe>, &'static str> {
        if self.text.len() > MAX_TEXT_BYTES
            || !(0.001..=200.0).contains(&self.scale)
            || !(0.0..=200.0).contains(&self.depth)
            || self
                .font
                .is_some_and(|font| !(1.0..=4096.0).contains(&font.size.0))
        {
            return Err("Invalid text, font size, scale or depth");
        }
        if self.text.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(GeometryRecipe {
            source: OutlineSource::Text(TextOutline {
                text: self.text.into(),
                font: self.font.cloned().unwrap_or_default(),
                fonts: self.fonts.owned(),
            }),
            scale: self.scale as f32,
            depth: self.depth as f32,
        }))
    }
}
