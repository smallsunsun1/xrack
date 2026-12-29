use fnv::FnvHashMap;
use std::cell::{Ref, RefCell};
use std::collections::hash_map::Entry;
use std::fmt;
use ttf_parser::{Face as TtfFont, GlyphId};

use crate::{ErrorKind, Path, paint::FontVariations};

/// Abstraction over the parsed font face, so callers don't need cfg blocks.
/// With `textlayout`, this wraps a `ttf_parser::Face`.
/// Otherwise, this is a zero-sized type.
pub(crate) struct FontFaceRef<'a>(pub(crate) ttf_parser::Face<'a>);

/// Information about a font variation axis (e.g. weight, width, optical size).
///
/// Returned by [`Canvas::font_variation_axes`](crate::Canvas::font_variation_axes)
/// in the order they appear in the font's OpenType `fvar` table. The position
/// of each axis in that vector determines the index of the corresponding
/// normalized coordinate (`i16` in F2DOT14 format) when calling
/// [`Canvas::fill_glyph_run`](crate::Canvas::fill_glyph_run) or
/// [`Canvas::stroke_glyph_run`](crate::Canvas::stroke_glyph_run).
#[derive(Clone, Debug)]
pub struct VariationAxisInfo {
    /// Four-byte axis tag (e.g. `*b"wght"` for weight).
    pub tag: [u8; 4],
    /// Minimum value for this axis.
    pub min_value: f32,
    /// Default value for this axis.
    pub def_value: f32,
    /// Maximum value for this axis.
    pub max_value: f32,
    /// Name table ID for this axis's name.
    pub name_id: u16,
    /// Whether this axis is hidden from the user.
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct GlyphMetrics {
    pub width: f32,
    pub height: f32,
    pub bearing_x: f32,
    pub bearing_y: f32,
}

#[derive(Debug)]
pub struct Glyph {
    pub path: Option<Path>, // None means render as image
    pub metrics: GlyphMetrics,
}

#[derive(Copy, Clone, Default, Debug)]
struct FontFlags(u8);

impl FontFlags {
    fn new(regular: bool, italic: bool, bold: bool, oblique: bool, variable: bool) -> Self {
        let mut flags = 0;
        if regular {
            flags |= 0x1;
        }
        if italic {
            flags |= 0x2;
        }
        if bold {
            flags |= 0x4;
        }
        if oblique {
            flags |= 0x8;
        }
        if variable {
            flags |= 0x10;
        }
        Self(flags)
    }

    #[inline]
    fn regular(&self) -> bool {
        self.0 & 0x1 > 0
    }

    #[inline]
    fn italic(&self) -> bool {
        self.0 & 0x2 > 0
    }

    #[inline]
    fn bold(&self) -> bool {
        self.0 & 0x4 > 0
    }

    #[inline]
    fn oblique(&self) -> bool {
        self.0 & 0x8 > 0
    }

    #[inline]
    fn variable(&self) -> bool {
        self.0 & 0x10 > 0
    }
}

/// Conventional typographic approximations used when a font does not provide
/// the corresponding OS/2 value. Expressed as fractions of the em size and
/// shared by both font-parsing backends so they agree on fallbacks.
mod fallback {
    /// Recommended sub/superscript glyph size: 65% of the em.
    pub const SCRIPT_SIZE: f32 = 0.65;
    /// Subscript baseline drop below the text baseline: 14% of the em.
    pub const SUBSCRIPT_DROP: f32 = 0.14;
    /// Superscript baseline rise above the text baseline: 48% of the em.
    pub const SUPERSCRIPT_RISE: f32 = 0.48;
    /// Height of a lowercase "x" above the baseline: half the em.
    pub const X_HEIGHT: f32 = 0.5;
    /// Height of an uppercase letter above the baseline: 70% of the em.
    pub const CAP_HEIGHT: f32 = 0.7;
}

/// Information about a font.
#[derive(Copy, Clone, Default, Debug)]
pub struct FontMetrics {
    ascender: f32,
    descender: f32,
    height: f32,
    underline_position: f32,
    underline_thickness: f32,
    strikeout_position: f32,
    strikeout_thickness: f32,
    subscript_size: (f32, f32),
    subscript_offset: (f32, f32),
    superscript_size: (f32, f32),
    superscript_offset: (f32, f32),
    x_height: f32,
    cap_height: f32,
    line_gap: f32,
    flags: FontFlags,
    weight: u16,
    width: u16,
}

impl FontMetrics {
    fn scale(&mut self, scale: f32) {
        self.ascender *= scale;
        self.descender *= scale;
        self.height *= scale;
        self.underline_position *= scale;
        self.underline_thickness *= scale;
        self.strikeout_position *= scale;
        self.strikeout_thickness *= scale;
        self.subscript_size.0 *= scale;
        self.subscript_size.1 *= scale;
        self.subscript_offset.0 *= scale;
        self.subscript_offset.1 *= scale;
        self.superscript_size.0 *= scale;
        self.superscript_size.1 *= scale;
        self.superscript_offset.0 *= scale;
        self.superscript_offset.1 *= scale;
        self.x_height *= scale;
        self.cap_height *= scale;
        self.line_gap *= scale;
    }

    /// Returns the distance from the baseline to the top of the highest glyph.
    pub fn ascender(&self) -> f32 {
        self.ascender
    }

    /// Returns the distance from the baseline to the bottom of the lowest descenders on the glyphs.
    pub fn descender(&self) -> f32 {
        self.descender
    }

    /// Returns the height of the font.
    pub fn height(&self) -> f32 {
        self.height.round()
    }

    /// Returns the position of the underline relative to the baseline.
    ///
    /// Follows the OpenType `post` table convention: the value is measured from
    /// the baseline with the positive y-axis pointing up, so it is typically
    /// negative (the underline sits below the baseline). Sourced from the font's
    /// `post` table when present, otherwise derived from the descender.
    pub fn underline_position(&self) -> f32 {
        self.underline_position
    }

    /// Returns the thickness of the underline.
    ///
    /// Sourced from the font's `post` table when present, otherwise derived from
    /// the font height.
    pub fn underline_thickness(&self) -> f32 {
        self.underline_thickness
    }

    /// Returns the position of the strikeout line relative to the baseline.
    ///
    /// Follows the OpenType OS/2 table convention: the value is measured from the
    /// baseline with the positive y-axis pointing up, so it is typically positive
    /// (the strikeout sits above the baseline, through the middle of the text).
    /// Sourced from the font's OS/2 table when present, otherwise derived from the
    /// ascender.
    pub fn strikeout_position(&self) -> f32 {
        self.strikeout_position
    }

    /// Returns the thickness of the strikeout line.
    ///
    /// Sourced from the font's OS/2 table when present, otherwise derived from the
    /// font height.
    pub fn strikeout_thickness(&self) -> f32 {
        self.strikeout_thickness
    }

    /// Returns the recommended horizontal and vertical size for subscript text,
    /// as an `(x, y)` pair.
    ///
    /// Sourced from the font's OS/2 table (`ySubscriptXSize`/`ySubscriptYSize`)
    /// when present, otherwise both components fall back to 0.65 × the em size,
    /// a conventional typographic approximation. Text layout engines can use
    /// this as the font size for `vertical-align: sub` runs.
    pub fn subscript_size(&self) -> (f32, f32) {
        self.subscript_size
    }

    /// Returns the recommended offset from the text origin to the subscript
    /// origin, as an `(x, y)` pair.
    ///
    /// Sourced from the font's OS/2 table (`ySubscriptXOffset`/`ySubscriptYOffset`)
    /// when present, otherwise falls back to `(0, 0.14 × em)`, a conventional
    /// typographic approximation. The y component follows the canvas convention
    /// (+y points down): it is typically positive, dropping the subscript
    /// baseline below the text baseline. This matches the raw OS/2 value, which
    /// is also expressed positive-down, but note it differs from
    /// [`Self::underline_position`], which keeps the +y-up `post` table
    /// convention.
    pub fn subscript_offset(&self) -> (f32, f32) {
        self.subscript_offset
    }

    /// Returns the recommended horizontal and vertical size for superscript
    /// text, as an `(x, y)` pair.
    ///
    /// Sourced from the font's OS/2 table (`ySuperscriptXSize`/`ySuperscriptYSize`)
    /// when present, otherwise both components fall back to 0.65 × the em size,
    /// a conventional typographic approximation. Text layout engines can use
    /// this as the font size for `vertical-align: super` runs.
    pub fn superscript_size(&self) -> (f32, f32) {
        self.superscript_size
    }

    /// Returns the recommended offset from the text origin to the superscript
    /// origin, as an `(x, y)` pair.
    ///
    /// Sourced from the font's OS/2 table (`ySuperscriptXOffset`/`ySuperscriptYOffset`)
    /// when present, otherwise falls back to `(0, -0.48 × em)`, a conventional
    /// typographic approximation. The y component follows the canvas convention
    /// (+y points down): it is typically negative, raising the superscript
    /// baseline above the text baseline. The raw OS/2 `ySuperscriptYOffset` is
    /// expressed positive-up; it is negated here so both script offsets share
    /// the same +y-down convention.
    pub fn superscript_offset(&self) -> (f32, f32) {
        self.superscript_offset
    }

    /// Returns the height of lowercase letters without ascenders or descenders
    /// (the height of a lowercase "x") above the baseline.
    ///
    /// Sourced from the font's OS/2 table (`sxHeight`, version 2 and up) when
    /// present, otherwise falls back to 0.5 × the em size, a conventional
    /// typographic approximation. Useful for implementing the CSS `ex` unit.
    pub fn x_height(&self) -> f32 {
        self.x_height
    }

    /// Returns the height of uppercase letters (the height of a capital "H")
    /// above the baseline.
    ///
    /// Sourced from the font's OS/2 table (`sCapHeight`, version 2 and up) when
    /// present, otherwise falls back to 0.7 × the em size, a conventional
    /// typographic approximation. Useful for implementing the CSS `cap` unit
    /// and for small-caps synthesis.
    pub fn cap_height(&self) -> f32 {
        self.cap_height
    }

    /// Returns the recommended additional space between lines of text, beyond
    /// ascender + descender.
    ///
    /// Sourced from the font's `hhea` table (or the OS/2 typographic line gap
    /// when the font opts into typographic metrics via `USE_TYPO_METRICS`).
    /// Many fonts legitimately report 0 here.
    pub fn line_gap(&self) -> f32 {
        self.line_gap
    }

    /// Returns if the font is regular.
    pub fn regular(&self) -> bool {
        self.flags.regular()
    }

    /// Returns if the font is italic.
    pub fn italic(&self) -> bool {
        self.flags.italic()
    }

    /// Returns if the font is bold.
    pub fn bold(&self) -> bool {
        self.flags.bold()
    }

    /// Returns if the font is oblique.
    pub fn oblique(&self) -> bool {
        self.flags.oblique()
    }

    /// Returns if the font is a variable font.
    pub fn variable(&self) -> bool {
        self.flags.variable()
    }

    /// Returns the weight of the font.
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Returns the width of the font.
    pub fn width(&self) -> u16 {
        self.width
    }
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("data", &format_args!(".."))
            .field("face_index", &self.face_index)
            .field("units_per_em", &self.units_per_em)
            .field("metrics", &self.metrics)
            .field("glyphs", &self.glyphs)
            .finish()
    }
}

/// Key for the glyph cache: (glyph_id, normalized_coords_hash).
/// The hash covers all normalized variation coordinates, or 0 for defaults.
type GlyphCacheKey = (u16, u64);

// A shaping plan belongs to a single font face. The default variation
// coordinates, language and features are fixed on this path. Script and
// direction are inferred for every word, including punctuation in RTL runs.
struct WordPlan {
    script: Option<rustybuzz::Script>,
    direction: rustybuzz::Direction,
    plan: rustybuzz::ShapePlan,
}

// Keep the font tables tied to the bytes that back them. The default
// face is immutable. A request with custom axes always works on a copy.
type DefaultFace<'a> = rustybuzz::Face<'a>;
self_cell::self_cell!(
    struct ParsedFont {
        owner: Box<dyn AsRef<[u8]>>,
        #[covariant]
        dependent: DefaultFace,
    }
);

pub struct Font {
    word_plans: RefCell<Vec<WordPlan>>,
    word_buffer: RefCell<rustybuzz::UnicodeBuffer>,
    parsed: ParsedFont,
    face_index: u32,
    // swash's table-directory offset and cache key; `None` if swash can't parse the face.
    swash_identity: Option<(u32, swash::CacheKey)>,
    units_per_em: u16,
    metrics: FontMetrics,
    glyphs: RefCell<FnvHashMap<GlyphCacheKey, Glyph>>,
}

impl Font {
    pub fn new_with_data<T: AsRef<[u8]> + 'static>(
        data: T,
        face_index: u32,
        _text_context: &super::TextContextImpl,
    ) -> Result<Self, ErrorKind> {
        let parsed = ParsedFont::try_new(Box::new(data), |data| {
            TtfFont::parse(data.as_ref().as_ref(), face_index)
                .map(rustybuzz::Face::from_face)
                .map_err(|_| ErrorKind::FontParseError)
        })?;
        let ttf_font = parsed.borrow_dependent().as_ref();

        let units_per_em = ttf_font.units_per_em();

        let ascender = ttf_font.ascender() as f32;
        let descender = ttf_font.descender() as f32;
        // The `post`/OS-2 tables are optional. When absent, fall back to values
        // derived from the ascender/descender so decorations still land sensibly:
        //   * underline a little below the baseline (descender follows +y up, so
        //     it is negative), at roughly 1/14 of the em as thickness.
        //   * strikeout through the middle of the lowercase x-height region,
        //     approximated as ~40% of the ascender above the baseline.
        // The typesetting metrics below fall back to the conventional fractions
        // of the em size documented in the `fallback` module.
        // A table that is present but holds a zero is treated like a missing
        // table, matching the swash backend's `!= 0` checks: a zero position
        // would draw the line on the baseline, a zero thickness would make it
        // invisible, and a zero script size would typeset invisible sub- or
        // superscript text, none of which a font can mean.
        let em = units_per_em as f32;
        let default_thickness = em / 14.0;
        let underline = ttf_font.underline_metrics();
        let strikeout = ttf_font.strikeout_metrics();
        let subscript = ttf_font
            .subscript_metrics()
            .filter(|m| m.x_size != 0 && m.y_size != 0);
        let superscript = ttf_font
            .superscript_metrics()
            .filter(|m| m.x_size != 0 && m.y_size != 0);
        let fallback_script_size = (em * fallback::SCRIPT_SIZE, em * fallback::SCRIPT_SIZE);

        let metrics = FontMetrics {
            ascender,
            descender,
            height: ttf_font.height() as f32,
            underline_position: underline
                .map(|m| m.position)
                .filter(|&v| v != 0)
                .map_or(descender * 0.5, |v| v as f32),
            underline_thickness: underline
                .map(|m| m.thickness)
                .filter(|&v| v != 0)
                .map_or(default_thickness, |v| v as f32),
            strikeout_position: strikeout
                .map(|m| m.position)
                .filter(|&v| v != 0)
                .map_or(ascender * 0.4, |v| v as f32),
            strikeout_thickness: strikeout
                .map(|m| m.thickness)
                .filter(|&v| v != 0)
                .map_or(default_thickness, |v| v as f32),
            // The OS/2 script offsets are normalized to canvas +y-down
            // semantics: `ySubscriptYOffset` is defined positive-down and
            // passes through unchanged, while `ySuperscriptYOffset` is defined
            // positive-up and is negated.
            subscript_size: subscript
                .map_or(fallback_script_size, |m| (m.x_size as f32, m.y_size as f32)),
            subscript_offset: subscript.map_or((0.0, em * fallback::SUBSCRIPT_DROP), |m| {
                (m.x_offset as f32, m.y_offset as f32)
            }),
            superscript_size: superscript
                .map_or(fallback_script_size, |m| (m.x_size as f32, m.y_size as f32)),
            superscript_offset: superscript
                .map_or((0.0, -(em * fallback::SUPERSCRIPT_RISE)), |m| {
                    (m.x_offset as f32, -(m.y_offset as f32))
                }),
            x_height: ttf_font
                .x_height()
                .filter(|&v| v != 0)
                .map_or(em * fallback::X_HEIGHT, |v| v as f32),
            cap_height: ttf_font
                .capital_height()
                .filter(|&v| v != 0)
                .map_or(em * fallback::CAP_HEIGHT, |v| v as f32),
            line_gap: ttf_font.line_gap() as f32,
            flags: FontFlags::new(
                ttf_font.is_regular(),
                ttf_font.is_italic(),
                ttf_font.is_bold(),
                ttf_font.is_oblique(),
                ttf_font.is_variable(),
            ),
            width: ttf_font.width().to_number(),
            weight: ttf_font.weight().to_number(),
        };

        Ok(Self {
            swash_identity: swash::FontRef::from_index(
                parsed.borrow_owner().as_ref().as_ref(),
                face_index as usize,
            )
            .map(|font_ref| (font_ref.offset, font_ref.key)),
            word_plans: RefCell::default(),
            word_buffer: RefCell::default(),
            parsed,
            face_index,
            units_per_em,
            metrics,
            glyphs: RefCell::default(),
        })
    }

    pub(crate) fn face_ref(&self) -> FontFaceRef<'_> {
        FontFaceRef(self.default_face().as_ref().clone())
    }

    pub(super) fn default_face(&self) -> &rustybuzz::Face<'_> {
        self.parsed.borrow_dependent()
    }

    pub(super) fn shape_word(
        &self,
        face: &rustybuzz::Face<'_>,
        word: &str,
        direction: rustybuzz::Direction,
        default_axes: bool,
        features: &[rustybuzz::Feature],
    ) -> rustybuzz::GlyphBuffer {
        let mut buffer = self.word_buffer.take();
        buffer.push_str(word);
        buffer.set_direction(direction);
        if !default_axes || !features.is_empty() {
            return rustybuzz::shape(face, features, buffer);
        }
        buffer.guess_segment_properties();
        let script = (buffer.script() != rustybuzz::script::UNKNOWN).then(|| buffer.script());
        let mut plans = self.word_plans.borrow_mut();
        if let Some(hit) = plans
            .iter()
            .find(|p| p.direction == direction && p.script == script)
        {
            return rustybuzz::shape_with_plan(face, &hit.plan, buffer);
        }
        let plan = rustybuzz::ShapePlan::new(face, direction, script, None, &[]);
        let result = rustybuzz::shape_with_plan(face, &plan, buffer);
        if plans.len() == 8 {
            plans.remove(0);
        }
        plans.push(WordPlan {
            script,
            direction,
            plan,
        });
        result
    }

    pub(super) fn recycle_word(&self, output: rustybuzz::GlyphBuffer) {
        if output.len() <= 512 {
            self.word_buffer.replace(output.clear());
        }
    }

    pub(crate) fn swash_font_ref(&self) -> Option<swash::FontRef<'_>> {
        // swash caches per-font scaler data and hinting instances by key, and every
        // `FontRef` constructor mints a new key, so reuse the one minted at load.
        let (offset, key) = self.swash_identity?;
        Some(swash::FontRef {
            data: self.parsed.borrow_owner().as_ref().as_ref(),
            offset,
            key,
        })
    }

    pub(crate) fn face_ref_with_variations(&self, variations: &FontVariations) -> FontFaceRef<'_> {
        let mut face = self.face_ref();
        for (tag, value) in variations.iter() {
            face.0.set_variation(ttf_parser::Tag(tag), value);
        }
        face
    }

    pub(crate) fn face_ref_with_normalized_coords(&self, coords: &[i16]) -> FontFaceRef<'_> {
        let mut face = self.face_ref();
        // Round-trip: convert normalized coords back to design-space values
        // so ttf-parser can re-normalize them (including avar remapping).
        // Coords are zipped with axes in order — the i-th coord maps to the i-th axis.
        for (axis, coord) in face.0.variation_axes().into_iter().zip(coords.iter()) {
            let value = *coord as f32 / 16384.0;
            let design_value = if value >= 0.0 {
                axis.def_value + value * (axis.max_value - axis.def_value)
            } else {
                axis.def_value + value * (axis.def_value - axis.min_value)
            };
            face.0.set_variation(axis.tag, design_value);
        }
        face
    }

    pub fn metrics(&self, size: f32) -> FontMetrics {
        let mut metrics = self.metrics;

        metrics.scale(self.scale(size));

        metrics
    }

    pub fn metrics_with_variations(&self, size: f32, variations: &FontVariations) -> FontMetrics {
        if variations.is_empty() || !self.default_face().is_variable() {
            return self.metrics(size);
        }

        let face = self.face_ref_with_variations(variations);
        let mut metrics = FontMetrics {
            ascender: face.0.ascender() as f32,
            descender: face.0.descender() as f32,
            height: face.0.height() as f32,
            ..self.metrics
        };
        metrics.scale(self.scale(size));
        metrics
    }

    pub fn scale(&self, size: f32) -> f32 {
        size / self.units_per_em as f32
    }

    pub fn variation_axes(&self) -> Vec<VariationAxisInfo> {
        let face = self.face_ref();
        let mut axes = Vec::new();
        if let Some(table) = face.0.tables().fvar {
            for axis in table.axes {
                axes.push(VariationAxisInfo {
                    tag: axis.tag.to_bytes(),
                    min_value: axis.min_value,
                    def_value: axis.def_value,
                    max_value: axis.max_value,
                    name_id: axis.name_id,
                    hidden: axis.hidden,
                });
            }
        }
        axes
    }

    pub(crate) fn normalize_variations(&self, variations: &FontVariations) -> Vec<i16> {
        let face = self.face_ref_with_variations(variations);
        face.0
            .variation_coordinates()
            .iter()
            .map(|c| c.get())
            .collect()
    }

    fn hash_normalized_coords(coords: &[i16]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = fnv::FnvHasher::default();
        coords.hash(&mut hasher);
        hasher.finish()
    }

    pub(crate) fn glyph(
        &self,
        face: &FontFaceRef<'_>,
        codepoint: u16,
        normalized_coords: &[i16],
    ) -> Option<Ref<'_, Glyph>> {
        let cache_key: GlyphCacheKey = (codepoint, Self::hash_normalized_coords(normalized_coords));

        if let Entry::Vacant(entry) = self.glyphs.borrow_mut().entry(cache_key) {
            let mut path = Path::new();

            let id = GlyphId(codepoint);

            let maybe_glyph = if let Some(image) = face
                .0
                .glyph_raster_image(id, u16::MAX)
                .filter(|img| img.format == ttf_parser::RasterImageFormat::PNG)
            {
                let scale = if image.pixels_per_em != 0 {
                    self.units_per_em as f32 / image.pixels_per_em as f32
                } else {
                    1.0
                };
                Some(Glyph {
                    path: None,
                    metrics: GlyphMetrics {
                        width: image.width as f32 * scale,
                        height: image.height as f32 * scale,
                        bearing_x: image.x as f32 * scale,
                        bearing_y: (image.y as f32 + image.height as f32) * scale,
                    },
                })
            } else {
                face.0.outline_glyph(id, &mut path).map(|bbox| Glyph {
                    path: Some(path),
                    metrics: GlyphMetrics {
                        width: bbox.width() as f32,
                        height: bbox.height() as f32,
                        bearing_x: bbox.x_min as f32,
                        bearing_y: bbox.y_max as f32,
                    },
                })
            };

            if let Some(glyph) = maybe_glyph {
                entry.insert(glyph);
            }
        }

        Ref::filter_map(self.glyphs.borrow(), |glyphs| glyphs.get(&cache_key)).ok()
    }

    /// Returns true if the glyph has no path, so that the atlas draws it as an image (e.g., a PNG color emoji).
    pub(crate) fn is_bitmap_glyph(
        &self,
        face: &FontFaceRef<'_>,
        codepoint: u16,
        normalized_coords: &[i16],
    ) -> bool {
        self.glyph(face, codepoint, normalized_coords)
            .is_some_and(|glyph| glyph.path.is_none())
    }

    pub(crate) fn glyph_path(
        &self,
        face: &FontFaceRef<'_>,
        codepoint: u16,
        normalized_coords: &[i16],
    ) -> Option<Ref<'_, Path>> {
        let glyph = self.glyph(face, codepoint, normalized_coords)?;
        Ref::filter_map(glyph, |glyph| glyph.path.as_ref()).ok()
    }
}
