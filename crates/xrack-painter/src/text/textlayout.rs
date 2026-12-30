use std::{
    hash::{Hash, Hasher},
    ops::Range,
};

use fnv::FnvHasher;
use lru::LruCache;

use crate::{Align, Baseline, ErrorKind, FontId, Paint, paint::TextSettings};

use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Copy, Clone, Debug)]
pub struct ShapedGlyph {
    pub x: f32,
    pub y: f32,
    pub c: char,
    pub byte_index: usize,
    pub font_id: FontId,
    pub glyph_id: u16,
    pub width: f32,
    pub height: f32,
    pub advance_x: f32,
    pub advance_y: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub bearing_y: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ShapedWord {
    glyphs: Vec<ShapedGlyph>,
    width: f32,
}

#[derive(Copy, Clone, Hash, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct ShapingId {
    size: u32,
    word_hash: u64,
    font_ids: [Option<FontId>; 8],
    variation_hash: u64,
    // The same word shapes differently right-to-left than left-to-right
    // (mirrored brackets, reversed cluster order), so the cached shaping is
    // only valid for the direction it was produced under. Direction-neutral
    // words (digits, punctuation) genuinely occur in both. `None` marks a
    // whole-run key, where the direction is derived from the text itself.
    rtl: Option<bool>,
    // Letter spacing is baked into the cached advances by `shape_word`, so
    // shapings at different spacings must not share an entry.
    letter_spacing_key: u32,
    word_spacing_key: u32,
    features: u64,
}

impl ShapingId {
    fn new(settings: &TextSettings, word: &str, max_width: Option<f32>, rtl: Option<bool>) -> Self {
        let features = settings.features.as_ref().map_or(0, |entries| {
            let mut h = FnvHasher::default();
            entries.hash(&mut h);
            h.finish()
        });
        let mut hasher = FnvHasher::default();
        word.hash(&mut hasher);
        if let Some(max_width) = max_width {
            max_width.to_bits().hash(&mut hasher);
        }

        Self {
            size: settings.font_size.to_bits(),
            word_hash: hasher.finish(),
            font_ids: settings.font_ids,
            variation_hash: settings.font_variations.hash(),
            rtl,
            letter_spacing_key: settings.letter_spacing.to_bits(),
            word_spacing_key: settings.word_spacing.to_bits(),
            features,
        }
    }
}

pub(super) type ShapedWordsCache<H> = LruCache<ShapingId, Result<ShapedWord, ErrorKind>, H>;
pub(super) type ShapingRunCache<H> = LruCache<ShapingId, TextMetrics, H>;
pub(super) type AdvanceCache<H> = LruCache<ShapingId, f32, H>;

impl super::TextContext {
    /// Probe the same unwrapped glyphs as measure_text. Line breaking needs
    /// widths and caret geometry needs advances, but neither needs the ink
    /// rectangles, vertical font metrics or positioned glyph copies.
    /// If requested, append (source byte, advance) in drawing order.
    #[doc(hidden)]
    pub fn horizontal_advance(
        &self,
        text: &str,
        paint: &Paint,
        glyphs: Option<&mut Vec<(usize, f32)>>,
    ) -> f32 {
        if text.is_empty() {
            return 0.;
        }
        let mut context = self.0.borrow_mut();
        let id = ShapingId::new(&paint.text, text, None, None);
        if let Some(measured) = context.shaping_run_cache.get(&id) {
            if let Some(out) = glyphs {
                out.extend(measured.glyphs.iter().map(|g| (g.byte_index, g.advance_x)));
            }
            return measured.width;
        }
        if glyphs.is_none()
            && let Some(width) = context
                .advance_cache
                .as_mut()
                .and_then(|cache| cache.get(&id))
        {
            return *width;
        }
        let width = shape_run(
            &mut context,
            &paint.text,
            text,
            None,
            RunOutput::Horizontal(glyphs),
        )
        .width;
        // A resize probes many prefixes that will never be painted.
        // Keep their scalar widths separately from complete shaping runs.
        let capacity = context.shaping_run_cache.cap();
        context
            .advance_cache
            .get_or_insert_with(|| LruCache::with_hasher(capacity, fnv::FnvBuildHasher::default()))
            .put(id, width);
        width
    }

    /// Returns information on how the provided text will be drawn with the specified paint.
    pub fn measure_text<S: AsRef<str>>(
        &self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        self.0.borrow_mut().measure_text(x, y, text, &paint.text)
    }

    /// Returns the maximum index-th byte of text that will fit inside `max_width`.
    ///
    /// The retuned index will always lie at the start and/or end of a UTF-8 code point sequence or at the start or end of the text
    pub fn break_text<S: AsRef<str>>(
        &self,
        max_width: f32,
        text: S,
        paint: &Paint,
    ) -> Result<usize, ErrorKind> {
        self.0.borrow_mut().break_text(max_width, text, &paint.text)
    }

    /// Returnes a list of ranges representing each line of text that will fit inside `max_width`
    pub fn break_text_vec<S: AsRef<str>>(
        &self,
        max_width: f32,
        text: S,
        paint: &Paint,
    ) -> Result<Vec<Range<usize>>, ErrorKind> {
        self.0
            .borrow_mut()
            .break_text_vec(max_width, text, &paint.text)
    }

    /// Adjusts the capacity of the shaping run cache. This is a cache for measurements of whole
    /// strings.
    pub fn resize_shaping_run_cache(&self, capacity: std::num::NonZeroUsize) {
        self.0.borrow_mut().resize_shaping_run_cache(capacity)
    }

    /// Adjusts the capacity of the shaped words cache. This is a cache for measurements of
    /// individual words. Words are separated by
    /// [UAX#29 word boundaries](http://www.unicode.org/reports/tr29/#Word_Boundaries).
    pub fn resize_shaped_words_cache(&self, capacity: std::num::NonZeroUsize) {
        self.0.borrow_mut().resize_shaped_words_cache(capacity)
    }
}

impl super::TextContextImpl {
    pub fn resize_shaping_run_cache(&mut self, capacity: std::num::NonZeroUsize) {
        self.shaping_run_cache.resize(capacity);
        if let Some(widths) = self.advance_cache.as_mut() {
            widths.resize(capacity);
        }
    }

    pub fn resize_shaped_words_cache(&mut self, capacity: std::num::NonZeroUsize) {
        self.shaped_words_cache.resize(capacity);
    }

    pub fn measure_text<S: AsRef<str>>(
        &mut self,
        x: f32,
        y: f32,
        text: S,
        text_settings: &TextSettings,
    ) -> Result<TextMetrics, ErrorKind> {
        shape(x, y, self, text_settings, text.as_ref(), None)
    }

    pub fn break_text<S: AsRef<str>>(
        &mut self,
        max_width: f32,
        text: S,
        text_settings: &TextSettings,
    ) -> Result<usize, ErrorKind> {
        let layout = shape(
            0.0,
            0.0,
            self,
            text_settings,
            text.as_ref(),
            Some(max_width),
        )?;

        Ok(layout.final_byte_index)
    }

    pub fn break_text_vec<S: AsRef<str>>(
        &mut self,
        max_width: f32,
        text: S,
        text_settings: &TextSettings,
    ) -> Result<Vec<Range<usize>>, ErrorKind> {
        let text = text.as_ref();

        let mut res = Vec::new();
        let mut start = 0;

        while start < text.len() {
            let Ok(index) = self.break_text(max_width, &text[start..], text_settings) else {
                break;
            };

            if index == 0 {
                break;
            }

            let index = start + index;
            res.push(start..index);
            start += &text[start..index].len();
        }

        Ok(res)
    }
}

/// Represents the result of a text shaping run.
#[derive(Clone, Default, Debug)]
pub struct TextMetrics {
    /// X-coordinate of the starting position for the shaped text.
    pub x: f32,
    /// Y-coordinate of the starting position for the shaped text.
    pub y: f32,
    width: f32,
    height: f32,
    baseline: f32,
    /// Vector of shaped glyphs resulting from the text shaping run.
    pub glyphs: Vec<ShapedGlyph>,
    pub(crate) final_byte_index: usize,
}

impl TextMetrics {
    pub(crate) fn scale(&mut self, scale: f32) {
        self.x *= scale;
        self.y *= scale;
        self.width *= scale;
        self.height *= scale;
        self.baseline *= scale;

        for glyph in &mut self.glyphs {
            glyph.x *= scale;
            glyph.y *= scale;
            glyph.width *= scale;
            glyph.height *= scale;
            glyph.bearing_y *= scale;
        }
    }

    /// width of the glyphs as drawn
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Y-coordinate of the run's alphabetic baseline, in the same space as the
    /// glyph positions: the requested `y` adjusted for the paint's
    /// [`Baseline`](crate::Baseline) setting. Glyphs and text decorations are
    /// positioned relative to this line.
    pub fn baseline(&self) -> f32 {
        self.baseline
    }

    /// height of the glyphs as drawn
    pub fn height(&self) -> f32 {
        self.height
    }
}

// Shaper

pub fn shape(
    x: f32,
    y: f32,
    context: &mut super::TextContextImpl,
    text_settings: &TextSettings,
    text: &str,
    max_width: Option<f32>,
) -> Result<TextMetrics, ErrorKind> {
    let id = ShapingId::new(text_settings, text, max_width, None);
    if !context.shaping_run_cache.contains(&id) {
        let metrics = shape_run(context, text_settings, text, max_width, RunOutput::Full);
        context.shaping_run_cache.put(id, metrics);
    }

    if let Some(mut metrics) = context.shaping_run_cache.get(&id).cloned() {
        layout(x, y, context, &mut metrics, text_settings)?;

        return Ok(metrics);
    }

    Err(ErrorKind::UnknownError)
}

enum RunOutput<'a> {
    Full,
    Horizontal(Option<&'a mut Vec<(usize, f32)>>),
}

impl RunOutput<'_> {
    fn append(&mut self, result: &mut TextMetrics, glyphs: &[ShapedGlyph], base: usize) {
        match self {
            Self::Full => result.glyphs.extend(glyphs.iter().map(|g| ShapedGlyph {
                byte_index: g.byte_index + base,
                ..*g
            })),
            Self::Horizontal(Some(to)) => {
                to.extend(glyphs.iter().map(|g| (g.byte_index + base, g.advance_x)))
            }
            Self::Horizontal(None) => {}
        }
    }
}

fn shape_run(
    context: &mut super::TextContextImpl,
    settings: &TextSettings,
    text: &str,
    max_width: Option<f32>,
    mut output: RunOutput<'_>,
) -> TextMetrics {
    let mut result = TextMetrics {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
        baseline: 0.0,
        glyphs: if matches!(output, RunOutput::Full) {
            Vec::with_capacity(text.len())
        } else {
            Vec::new()
        },
        final_byte_index: 0,
    };

    // Printable ASCII has one LTR run and no paragraph breaks. Keep
    // normal word segmentation, shaping and fallback on both paths.
    let bidi;
    let runs = if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
        itertools::Either::Left(std::iter::once((0..text.len(), false)))
    } else {
        bidi = BidiInfo::new(text, None);
        let Some(paragraph) = bidi.paragraphs.first() else {
            return result;
        };
        let (levels, mut runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
        // Line breaking returns a logical prefix, drawing uses visual order.
        if max_width.is_some() && runs.len() > 1 {
            runs.sort_unstable_by_key(|run| run.start);
        }
        itertools::Either::Right(runs.into_iter().map(move |run| {
            let rtl = levels[run.start].is_rtl();
            (run, rtl)
        }))
    };
    let mut first_word_in_paragraph = true;
    for (run, is_rtl_run) in runs {
        let sub_text = &text[run.clone()];

        if sub_text.is_empty() {
            continue;
        }

        let hb_direction = if is_rtl_run {
            rustybuzz::Direction::RightToLeft
        } else {
            rustybuzz::Direction::LeftToRight
        };

        let mut words = Vec::new();
        let mut word_break_reached = false;
        let mut byte_index = run.start;

        for mut word_txt in sub_text.split_word_bounds() {
            let id = ShapingId::new(settings, word_txt, None, Some(is_rtl_run));

            if !context.shaped_words_cache.contains(&id) {
                let word = shape_word(word_txt, hb_direction, context, settings);
                context.shaped_words_cache.put(id, word);
            }

            if let Some(Ok(word)) = context.shaped_words_cache.get(&id) {
                // Unbroken LTR text can append straight from the cache.
                // RTL needs reversed word order and wrapping can edit a word.
                if max_width.is_none()
                    && (!is_rtl_run || matches!(output, RunOutput::Horizontal(None)))
                {
                    result.width += word.width;
                    output.append(&mut result, &word.glyphs, byte_index);
                    byte_index += word_txt.len();
                    first_word_in_paragraph = false;
                    continue;
                }
                let mut word = word.clone();

                if let Some(max_width) = max_width {
                    if result.width + word.width >= max_width {
                        word_break_reached = true;
                        if first_word_in_paragraph {
                            // Measure whole shaping clusters in logical order.
                            // Always consume the first cluster, even in a very
                            // narrow box, so the next line makes progress.
                            if is_rtl_run {
                                word.glyphs.reverse();
                            }
                            let mut bytes_included = word_txt.len();
                            let mut subword_width = 0.;
                            let target_width = max_width - result.width;
                            for cluster in word.glyphs.chunk_by(|a, b| a.byte_index == b.byte_index)
                            {
                                for glyph in cluster {
                                    subword_width += glyph.advance_x;
                                }
                                let start = cluster[0].byte_index;
                                if start != 0 && subword_width >= target_width {
                                    bytes_included = start;
                                    break;
                                }
                            }

                            let subword_txt = &word_txt[..bytes_included];
                            let id = ShapingId::new(settings, subword_txt, None, Some(is_rtl_run));
                            if !context.shaped_words_cache.contains(&id) {
                                let subword =
                                    shape_word(subword_txt, hb_direction, context, settings);
                                context.shaped_words_cache.put(id, subword);
                            }

                            if let Some(Ok(subword)) = context.shaped_words_cache.get(&id) {
                                // replace the outer variables so we can continue normally
                                word = subword.clone();
                                word_txt = subword_txt;
                            } else {
                                break;
                            }
                        } else if word.glyphs.iter().all(|g| g.c.is_whitespace()) {
                            // the last word we've broken in the middle of is whitespace.
                            // include this word for now, but we will discard its metrics in a moment.
                        } else {
                            // we are not breaking up words - discard this word
                            break;
                        }
                    }
                }

                // if we have broken in the middle of whitespace, do not include this word in metrics
                if !word_break_reached || !word.glyphs.iter().all(|g| g.c.is_whitespace()) {
                    result.width += word.width;
                }

                for glyph in &mut word.glyphs {
                    glyph.byte_index += byte_index;
                    debug_assert!(text.get(glyph.byte_index..).is_some());
                }
                words.push(word);
                first_word_in_paragraph = false;
            }

            byte_index += word_txt.len();

            if word_break_reached {
                break;
            }
        }

        if is_rtl_run {
            words.reverse();
        }

        for word in words {
            output.append(&mut result, &word.glyphs, 0);
        }

        result.final_byte_index = byte_index;

        if word_break_reached {
            break;
        }
    }

    result
}

#[expect(
    clippy::expect_used,
    reason = "Rustybuzz glyph IDs fit in u16 by contract."
)]
fn shape_word(
    word: &str,
    hb_direction: rustybuzz::Direction,
    context: &mut super::TextContextImpl,
    settings: &TextSettings,
) -> Result<ShapedWord, ErrorKind> {
    let font_size = settings.font_size;
    let font_ids = &settings.font_ids;
    let variations = &settings.font_variations;
    // find_font will call the closure with each font matching the provided style
    // until a font capable of shaping the word is found
    context.find_font(font_ids, |(font_id, font)| {
        let font_face = font.face_ref_with_variations(variations);
        let normalized_coords = font_face.normalized_coords();
        let default_axes = variations.is_empty() || !font_face.0.is_variable();
        let adjusted;
        let face = if default_axes {
            font.default_face()
        } else {
            adjusted = rustybuzz::Face::from_face(font_face.0.clone());
            &adjusted
        };
        let output = font.shape_word(
            face,
            word,
            hb_direction,
            default_axes,
            settings.features.as_deref().unwrap_or_default(),
        );

        let positions = output.glyph_positions();
        let infos = output.glyph_infos();

        let mut shaped_word = ShapedWord {
            glyphs: Vec::with_capacity(positions.len()),
            width: 0.0,
        };

        let mut has_missing = false;

        for (index, (position, info)) in positions.iter().zip(infos).enumerate() {
            // Single source characters can expand to several glyphs and
            // ligatures collapse several characters into a single cluster.
            let c = word
                .get(info.cluster as usize..)
                .and_then(|s| s.chars().next())
                .unwrap_or_default();
            if info.glyph_id == 0 {
                has_missing = true;
            }

            let scale = font.scale(font_size);

            let mut g = ShapedGlyph {
                x: 0.0,
                y: 0.0,
                c,
                byte_index: info.cluster as usize,
                font_id,
                glyph_id: info
                    .glyph_id
                    .try_into()
                    .expect("rustybuzz guarantees the output glyph id is u16"),
                width: 0.0,
                height: 0.0,
                advance_x: position.x_advance as f32 * scale,
                advance_y: position.y_advance as f32 * scale,
                offset_x: position.x_offset as f32 * scale,
                offset_y: position.y_offset as f32 * scale,
                bearing_y: 0.0,
            };

            if let Some(glyph) = font.glyph(&font_face, g.glyph_id, &normalized_coords) {
                g.width = glyph.metrics.width * scale;
                g.height = glyph.metrics.height * scale;
                g.bearing_y = glyph.metrics.bearing_y * scale;
            }

            if infos
                .get(index + 1)
                .is_none_or(|next| next.cluster != info.cluster)
            {
                let word_gap = if matches!(c, ' ' | '\u{00a0}' | '\u{3000}') {
                    settings.word_spacing
                } else {
                    0.
                };
                let spacing = settings.letter_spacing + word_gap;
                if spacing != 0. {
                    g.advance_x = (g.advance_x + spacing).max(0.);
                }
            }
            shaped_word.width += g.advance_x;
            shaped_word.glyphs.push(g);
        }

        if word.len() <= 512 {
            font.recycle_word(output);
        }
        (has_missing, shaped_word)
    })
}

// Calculates the x,y coordinates for each glyph based on their advances. Calculates total width and height of the shaped text run
fn layout(
    x: f32,
    y: f32,
    context: &mut super::TextContextImpl,
    res: &mut TextMetrics,
    text_settings: &TextSettings,
) -> Result<(), ErrorKind> {
    let mut cursor_x = x;
    let mut cursor_y = y;

    // Horizontal alignment
    match text_settings.text_align {
        Align::Center => cursor_x -= res.width / 2.0,
        Align::Right => cursor_x -= res.width,
        Align::Left => (),
    }

    res.x = cursor_x;

    let mut min_y = cursor_y;
    let mut max_y = cursor_y;

    let mut ascender: f32 = 0.;
    let mut descender: f32 = 0.;

    let mut last_font = None;
    for glyph in &res.glyphs {
        if last_font == Some(glyph.font_id) {
            continue;
        }
        last_font = Some(glyph.font_id);
        let font = context.font(glyph.font_id).ok_or(ErrorKind::NoFontFound)?;
        let metrics =
            font.metrics_with_variations(text_settings.font_size, &text_settings.font_variations);
        ascender = ascender.max(metrics.ascender());
        descender = descender.min(metrics.descender());
    }

    let primary_metrics = context.find_font(&text_settings.font_ids, |(_, font)| {
        (
            false,
            font.metrics_with_variations(text_settings.font_size, &text_settings.font_variations),
        )
    })?;
    if ascender.abs() < f32::EPSILON {
        ascender = primary_metrics.ascender();
    }
    if descender.abs() < f32::EPSILON {
        descender = primary_metrics.descender();
    }

    // Baseline alignment
    let alignment_offset_y = match text_settings.text_baseline {
        Baseline::Top => ascender,
        Baseline::Middle => ascender.midpoint(descender),
        Baseline::Alphabetic => 0.0,
        Baseline::Bottom => descender,
    };

    // Record where the alphabetic baseline lands so consumers (glyph drawing,
    // text decorations) need not re-derive it from glyph positions, which
    // would be skewed by per-glyph y-offsets such as combining marks.
    res.baseline = cursor_y + alignment_offset_y;

    for glyph in &mut res.glyphs {
        glyph.x = cursor_x + glyph.offset_x;
        glyph.y = cursor_y + alignment_offset_y + glyph.offset_y;

        // `glyph.y` is the baseline, so the ink box starts `bearing_y` above it.
        let ink_top = glyph.y - glyph.bearing_y;
        min_y = min_y.min(ink_top);
        max_y = max_y.max(ink_top + glyph.height);

        cursor_x += glyph.advance_x;
        cursor_y += glyph.advance_y;
    }

    res.y = min_y;
    res.height = max_y - min_y;

    Ok(())
}

#[cfg(test)]
mod opentype_tests {
    use super::*;
    #[test]
    fn opentype_axes_extend_without_an_inline_limit_or_order_dependent_identity() {
        let mut a = Paint::default();
        let mut b = Paint::default();
        for i in 0..10u32 {
            let tag = |i: u32| [b't', b's', b't', b'0' + i as u8];
            a.set_font_variation(&tag(i), i as f32);
            b.set_font_variation(&tag(9 - i), (9 - i) as f32);
        }
        let key = |p: &Paint| ShapingId::new(&p.text, "AV", None, None);
        assert!(key(&a) == key(&b));
        let original = b.clone();
        b.set_font_variation(b"tst3", 4.);
        assert!(key(&a) != key(&b));
        assert_eq!(original.font_variation(b"tst3"), Some(3.));
        b.clear_font_variation(b"tst3");
        assert_eq!(b.font_variation(b"tst3"), None);
        b = original.clone();
        b.set_font_features(&[(*b"kern", 0)]);
        assert!(key(&a) != key(&b));
        b.set_font_features(&[]);
        assert!(key(&a) == key(&b));
        b.set_word_spacing(5.);
        assert!(key(&a) != key(&b));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn opentype_fallback_rasterizes_the_axes_of_the_face_that_shaped_the_run() {
        let Some(windows) = std::env::var_os("WINDIR") else {
            return;
        };
        let fonts = std::path::PathBuf::from(windows).join("Fonts");
        let icons = fonts.join("segmdl2.ttf");
        let variable = fonts.join("SegUIVar.ttf");
        if !icons.is_file() || !variable.is_file() {
            return;
        }
        let render = |fallback, weight, size| {
            let mut canvas = crate::Canvas::new(crate::renderer::Void).unwrap();
            canvas.set_size(512, 224, 1.);
            let first = canvas.add_font(&icons).unwrap();
            let second = canvas.add_font(&variable).unwrap();
            let mut paint = Paint::default().with_font_size(size).with_anti_alias(false);
            if fallback {
                paint.set_font(&[first, second]);
            } else {
                paint.set_font(&[second]);
            }
            paint.set_font_variation(b"wght", weight);
            let m = canvas.fill_text(16., 155., "W", &paint).unwrap();
            assert_eq!(m.glyphs[0].font_id, second);
            assert!(!canvas.verts.is_empty());
            canvas.verts.clone()
        };
        for size in [115., 56.] {
            let heavy = render(false, 850., size);
            assert!(
                render(true, 850., size) == heavy,
                "fallback lost wght at {size}px"
            );
            assert!(
                render(false, 200., size) != heavy,
                "identical weights at {size}px"
            );
        }
    }

    #[test]
    fn opentype_editor_advances_share_fallback_bidi_and_word_spacing_with_full_layout() {
        let context = crate::TextContext::default();
        let mut paint = Paint::default();
        assert_eq!(context.horizontal_advance("Cache", &paint, None), 0.);
        let paths = [
            std::env::var_os("WINDIR")
                .map(|root| std::path::PathBuf::from(root).join("Fonts/segoeui.ttf")),
            Some("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into()),
            Some("/System/Library/Fonts/Supplemental/Arial.ttf".into()),
        ];
        let Some(path) = paths.into_iter().flatten().find(|p| p.is_file()) else {
            return;
        };
        let id = context.add_font_file(path).unwrap();
        assert!(context.0.borrow().advance_cache.is_none());
        paint.set_font(&[id]);
        paint.set_font_size(16.);
        let mut offsets = Vec::new();
        for space in [0., 1.25, -0.75] {
            paint.set_letter_spacing(space);
            paint.set_word_spacing(space * 2.);
            for source in [
                "",
                "Cache",
                "AV ffi",
                "two  words",
                "e\u{301}x",
                "אבג 12 / xyz",
                "مرحبا · north",
                "北👩‍💻",
                "abc\nnext",
            ] {
                let probe = context.horizontal_advance(source, &paint, None);
                assert_eq!(context.horizontal_advance(source, &paint, None), probe);
                let start = offsets.len();
                assert_eq!(
                    context.horizontal_advance(source, &paint, Some(&mut offsets)),
                    probe
                );
                let metrics = context.measure_text(10., 82., source, &paint).unwrap();
                assert_eq!(probe, metrics.width(), "{source:?}");
                let full = metrics
                    .glyphs
                    .iter()
                    .map(|g| (g.byte_index, g.advance_x))
                    .collect::<Vec<_>>();
                assert_eq!(&offsets[start..], full);
                let start = offsets.len();
                context.horizontal_advance(source, &paint, Some(&mut offsets));
                assert_eq!(&offsets[start..], full);
            }
        }
        context.resize_shaping_run_cache(std::num::NonZeroUsize::new(1).unwrap());
        assert!(context.0.borrow().advance_cache.as_ref().unwrap().len() <= 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn opentype_windows_typefaces_shape_kern_gaps_and_weight_on_the_same_context() {
        let Some(windows) = std::env::var_os("WINDIR") else {
            return;
        };
        let path = std::path::PathBuf::from(windows)
            .join("Fonts")
            .join("SegUIVar.ttf");
        if !path.is_file() {
            return;
        }
        let context = crate::TextContext::default();
        let id = context.add_font_file(path).unwrap();
        let mut paint = Paint::default();
        paint.set_font(&[id]);
        paint.set_font_size(56.);
        let width = |p: &Paint, text: &str| {
            let probe = context.horizontal_advance(text, p, None);
            let m = context.measure_text(0., 0., text, p).unwrap();
            assert_eq!(probe, m.width());
            let sum = m.glyphs.iter().map(|g| g.advance_x).sum::<f32>();
            assert!((m.width() - sum).abs() < 0.005, "{sum} != {}", m.width());
            m.width()
        };
        let first = width(&paint, "AVATAR");
        paint.set_font_features(&[(*b"kern", 0)]);
        let unkerned = width(&paint, "AVATAR");
        assert!((unkerned - first).abs() > 0.2, "{first} == {unkerned}");
        paint.set_font_features(&[]);
        assert_eq!(width(&paint, "AVATAR"), first);
        let normal = width(&paint, "a b");
        paint.set_word_spacing(7.);
        paint.set_letter_spacing(1.);
        assert!((width(&paint, "a b") - normal - 10.).abs() < 0.01);
        paint.set_font_variation(b"wght", 200.);
        let thin = width(&paint, "Width AV");
        paint.set_font_variation(b"wght", 850.);
        let thick = width(&paint, "Width AV");
        assert!((thin - thick).abs() > 0.2, "{thin} == {thick}");
        paint.set_font_variation(b"wght", 200.);
        assert_eq!(width(&paint, "Width AV"), thin);
    }
}
