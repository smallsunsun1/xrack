use super::{
    CellPaint, FontContext, FontRequest, OutlineFace, Style, StyledFace, TextStyle, TextSystem,
    weight,
};
use std::{borrow::Cow, fmt::Write, rc::Rc};
use ttf_parser::{GlyphId, OutlineBuilder, Tag};
use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;
use xrack_layout::FontScale;
use xrack_painter::{
    Align, Baseline, Canvas, Color, FontId, Paint, Path, PositionedGlyph, TextMetrics,
    renderer::WGPURenderer,
};
use xrack_runtime::{
    CanvasTextProvider, CanvasTextScope, Font, Length, Node, canvas_text_single_line,
};

pub(super) const OBLIQUE_DEGREES: f32 = -12.0;

struct PositionedOutline<'a, T> {
    target: &'a mut T,
    x: f32,
    y: f32,
    scale: f32,
    shear: f32,
    baseline: f32,
}

impl<T> PositionedOutline<'_, T> {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let y = self.y - y * self.scale;
        (self.x + x * self.scale + y * self.shear, self.baseline + y)
    }
}

impl<T: OutlineBuilder> OutlineBuilder for PositionedOutline<'_, T> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.target.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.target.line_to(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (cx, cy) = self.point(cx, cy);
        let (x, y) = self.point(x, y);
        self.target.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (ax, ay) = self.point(ax, ay);
        let (bx, by) = self.point(bx, by);
        let (x, y) = self.point(x, y);
        self.target.curve_to(ax, ay, bx, by, x, y);
    }

    fn close(&mut self) {
        self.target.close();
    }
}

struct SvgOutline {
    path: String,
    scale: f64,
}

impl SvgOutline {
    fn point(&mut self, x: f32, y: f32) {
        if self.scale == 1.0 {
            let _ = write!(self.path, " {x} {y}");
        } else {
            let [x, y] = [x, y].map(|coordinate| f64::from(coordinate) * self.scale);
            let _ = write!(self.path, " {x} {y}");
        }
    }
}

impl OutlineBuilder for SvgOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.push_str(" M");
        self.point(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.push_str(" L");
        self.point(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.path.push_str(" Q");
        self.point(cx, cy);
        self.point(x, y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.path.push_str(" C");
        self.point(ax, ay);
        self.point(bx, by);
        self.point(x, y);
    }
    fn close(&mut self) {
        self.path.push_str(" Z");
    }
}

pub(crate) struct CanvasTextPaint {
    pub(crate) paint: Paint,
    pub(crate) geometry_scale: f64,
    tab_width: f64,
    families: Vec<FontId>,
    style: Style,
    fallback: [Option<FontId>; 8],
}

pub(crate) struct CanvasTextLine<'a> {
    pub(crate) width: f32,
    pub(crate) runs: Vec<CanvasTextRun<'a>>,
}

pub(crate) struct CanvasTextRun<'a> {
    pub(crate) text: Cow<'a, str>,
    pub(crate) offset: f32,
    size: f32,
    font: Option<FontId>,
    pub(crate) shear_angle: f32,
    metrics: TextMetrics,
}

struct RasterTextRun {
    font: FontId,
    size: f32,
    origin: [f32; 2],
    glyphs: Vec<PositionedGlyph>,
}

struct CanvasTabStops {
    positions: Vec<usize>,
    advances: Vec<f32>,
}

impl CanvasTabStops {
    fn new(text: &str) -> Self {
        let positions: Vec<_> = text
            .match_indices('\t')
            .map(|(position, _)| position)
            .collect();
        let advances = vec![0.0; positions.len() + 1];
        Self {
            positions,
            advances,
        }
    }

    fn add_advance(&mut self, start: usize, advance: f32) {
        let index = self.positions.partition_point(|&tab| tab < start);
        self.advances[index] += advance;
    }

    fn width(self, tab: f64) -> f32 {
        self.advances
            .into_iter()
            .map(f64::from)
            .reduce(|width, advance| ((width / tab).floor() + 1.0) * tab + advance)
            .unwrap_or_default() as f32
    }
}

fn split_families(family: &str) -> impl Iterator<Item = &str> {
    let mut quote = None;
    let mut at_start = true;
    family
        .split(move |character: char| {
            if let Some(active) = quote {
                if character == active {
                    quote = None;
                }
                return false;
            }
            if character == ',' {
                at_start = true;
                return true;
            }
            if at_start && !character.is_whitespace() {
                at_start = false;
                if matches!(character, '\'' | '"') {
                    quote = Some(character);
                }
            }
            false
        })
        .map(str::trim)
        .map(|name| {
            for quote in ['\'', '"'] {
                if let Some(unquoted) = name.strip_prefix(quote).and_then(|s| s.strip_suffix(quote))
                {
                    return unquoted;
                }
            }
            name
        })
        .filter(|name| !name.is_empty())
}

fn has_font_list(family: &str) -> bool {
    family.contains(',') || family.trim_start().starts_with(['\'', '"'])
}

impl FontContext {
    fn apply_canvas_paint(
        &self,
        request: Option<FontRequest>,
        logical_size: f64,
        device_scale: f32,
        paint: Paint,
        bold: bool,
    ) -> CanvasTextPaint {
        let logical_size = if logical_size.is_finite() && logical_size > 0.0 {
            logical_size
        } else {
            1.0
        };
        // Shape at a bounded size and keep the logical scale separately so
        // glyph geometry and metrics still use the requested font size.
        let (size, geometry_scale) = if (1.0..=512.0).contains(&logical_size) {
            (logical_size as f32, 1.0)
        } else {
            let size = (logical_size * f64::from(device_scale)).clamp(1.0, 512.0) as f32;
            (size, logical_size / f64::from(size))
        };
        let style = request
            .as_ref()
            .map_or(Style::Normal, |request| request.style);
        let mut families = Vec::new();
        let face = request.map(|request| {
            if has_font_list(&request.family) {
                for family in split_families(&request.family) {
                    let name = FontRequest {
                        family: family.into(),
                        weight: request.weight,
                        style: request.style,
                    };
                    let resolved = self
                        .bundled
                        .as_ref()
                        .and_then(|catalog| {
                            catalog.borrow_mut().resolve(&self.context, &name, false)
                        })
                        .or_else(|| {
                            self.catalog
                                .borrow_mut()
                                .resolve(&self.context, &name, false)
                        });
                    if let Some(id) = resolved
                        && !families.contains(&id)
                    {
                        families.push(id);
                    }
                }
            }
            if let Some(&id) = families.first() {
                StyledFace {
                    id: Some(id),
                    weight: request.weight,
                    style: request.style,
                }
            } else {
                self.resolve(request)
            }
        });
        let CellPaint {
            paint,
            fonts: fallback,
        } = self.apply_paint(face, size, paint, false, bold);
        CanvasTextPaint {
            paint,
            geometry_scale,
            tab_width: 80.0,
            families,
            style,
            fallback,
        }
    }

    pub(super) fn needs_synthetic_slant(&self, font: FontId, style: Style) -> bool {
        let needs_slant = |face: &OutlineFace<'_>| {
            !face.is_italic()
                && !face.is_oblique()
                && !face.variation_axes().into_iter().any(|axis| {
                    // Paint requests both the ital and fallback slnt axes
                    // for italic text. Oblique requests only slnt.
                    (style == Style::Italic
                        && axis.tag == Tag::from_bytes(b"ital")
                        && axis.max_value >= 1.0)
                        || (style != Style::Normal
                            && axis.tag == Tag::from_bytes(b"slnt")
                            && axis.min_value < 0.0)
                })
        };
        self.bundled
            .as_ref()
            .and_then(|catalog| catalog.borrow().with_outline_face(font, needs_slant))
            .or_else(|| self.catalog.borrow().with_outline_face(font, needs_slant))
            .unwrap_or(false)
    }

    fn canvas_grapheme_font(
        &self,
        families: impl Iterator<Item = FontId>,
        grapheme: &str,
        small: bool,
    ) -> Option<FontId> {
        let supported = |face: &OutlineFace<'_>| {
            let mapped = |character| {
                matches!(character,
                    '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
                    | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}')
                    || face
                        .glyph_index(character)
                        .is_some_and(|glyph| glyph.0 != 0)
            };
            grapheme.chars().all(|character| {
                if small {
                    character.to_uppercase().all(mapped)
                } else {
                    mapped(character)
                }
            })
        };
        families.into_iter().find(|&font| {
            self.bundled
                .as_ref()
                .and_then(|catalog| catalog.borrow().with_outline_face(font, supported))
                .or_else(|| self.catalog.borrow().with_outline_face(font, supported))
                .unwrap_or(false)
        })
    }
}

impl CanvasTextPaint {
    pub(crate) fn apply_run(&self, paint: &mut Paint, run: &CanvasTextRun<'_>) {
        self.apply_run_style(paint, run.font, run.size);
    }

    fn apply_run_style(&self, paint: &mut Paint, font: Option<FontId>, size: f32) {
        paint.set_font_size(size);
        if self.style != Style::Normal || !self.families.is_empty() {
            let mut order = Vec::with_capacity(self.fallback.len());
            for id in font
                .into_iter()
                .chain(self.families.iter().copied())
                .chain(self.fallback.iter().flatten().copied())
            {
                if !order.contains(&id) {
                    order.push(id);
                }
                if order.len() == self.fallback.len() {
                    break;
                }
            }
            paint.set_font(&order);
        }
    }

    fn shape<'a>(
        &self,
        fonts: &FontContext,
        text: &'a str,
        small_caps: bool,
    ) -> Result<Option<CanvasTextLine<'a>>, String> {
        let has_tabs = text.contains('\t');
        if self.style == Style::Normal
            && self.families.is_empty()
            && !has_tabs
            && !(small_caps && text.chars().any(char::is_lowercase))
        {
            return Ok(None);
        }
        let mut line = CanvasTextLine {
            width: 0.0,
            runs: Vec::new(),
        };
        let mut tabs = has_tabs.then(|| CanvasTabStops::new(text));
        let bidi = BidiInfo::new(text, None);
        let visual_runs = bidi.paragraphs.iter().flat_map(|paragraph| {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            runs.into_iter()
                .filter(|range| !range.is_empty())
                .map(move |range| (levels[range.start].is_rtl(), range))
        });
        let base_size = self.paint.font_size();
        let base_paint = self
            .paint
            .clone()
            .with_text_align(Align::Left)
            .with_text_baseline(Baseline::Alphabetic);
        for (rtl, visual_run) in visual_runs {
            let fragment = &text[visual_run.clone()];
            let mut spans = Vec::new();
            let mut start = 0;
            let mut previous = None;
            // Keep combining marks with their base letter when selecting a
            // family. Preserve kerning and joining across consecutive matches.
            for (offset, grapheme) in fragment.grapheme_indices(true) {
                if grapheme == "\t" {
                    if let Some(style) = previous.take() {
                        spans.push((start..offset, style));
                    }
                    start = offset + 1;
                    continue;
                }
                let small = small_caps && grapheme.chars().next().is_some_and(char::is_lowercase);
                let font = if self.families.is_empty() && self.style == Style::Normal {
                    None
                } else {
                    let order = self
                        .families
                        .iter()
                        .copied()
                        .chain(self.fallback.iter().flatten().copied());
                    fonts.canvas_grapheme_font(order, grapheme, small)
                };
                let style = (small, font);
                if let Some(old) = previous.replace(style)
                    && old != style
                {
                    spans.push((start..offset, old));
                    start = offset;
                }
            }
            if let Some(style) = previous {
                spans.push((start..fragment.len(), style));
            }
            if rtl {
                spans.reverse();
            }
            for (span, (small, font)) in spans {
                let span_start = visual_run.start + span.start;
                let span = &fragment[span];
                let (text, size) = if small {
                    (Cow::Owned(span.to_uppercase()), (base_size * 0.7).max(1.0))
                } else {
                    (Cow::Borrowed(span), base_size)
                };
                let mut paint = base_paint.clone();
                self.apply_run_style(&mut paint, font, size);
                let metrics = fonts
                    .context
                    .measure_text(0.0, 0.0, text.as_ref(), &paint)
                    .map_err(|error| format!("cannot shape Canvas text: {error}"))?;
                let shear_angle = if self.style != Style::Normal
                    && !metrics.glyphs.is_empty()
                    && metrics
                        .glyphs
                        .iter()
                        .all(|glyph| fonts.needs_synthetic_slant(glyph.font_id, self.style))
                {
                    OBLIQUE_DEGREES.to_radians()
                } else {
                    0.0
                };
                let offset = line.width;
                let advance = metrics.width();
                line.width += advance;
                if let Some(tabs) = &mut tabs {
                    tabs.add_advance(span_start, advance);
                }
                line.runs.push(CanvasTextRun {
                    text,
                    offset,
                    size,
                    font,
                    shear_angle,
                    metrics,
                });
            }
        }
        // Qt supplies tab advancement to measurement and alignment while its
        // outline drawing advances only through the shaped glyph runs.
        if let Some(tabs) = tabs {
            line.width = tabs.width(self.tab_width / self.geometry_scale);
        }
        Ok(Some(line))
    }
}

struct CanvasTextFonts {
    context: Rc<FontContext>,
    default_family: String,
    default_weight: u16,
    default_size: Option<f32>,
    font_scale: FontScale,
    system_bold_text: bool,
}

impl TextSystem {
    fn canvas_text_fonts(&self) -> CanvasTextFonts {
        CanvasTextFonts {
            context: self.font_context().clone(),
            default_family: self.default_family.clone(),
            default_weight: self.default_weight,
            default_size: self.default_size,
            font_scale: self.font_scale.clone(),
            system_bold_text: self.system_bold_text,
        }
    }

    /// Make the current window's CPU font data available to Canvas callbacks.
    #[doc(hidden)]
    pub fn canvas_text_scope(&mut self, scene: &Node) -> CanvasTextScope {
        self.set_window(scene);
        CanvasTextScope::enter(self.canvas_text_fonts())
    }

    pub(crate) fn canvas_text_width(
        &self,
        text: &str,
        font: &Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<Length, String> {
        self.canvas_text_fonts()
            .text_width(text, font, small_caps, oblique)
    }

    pub(crate) fn canvas_text_path(
        &self,
        text: &str,
        font: &Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<String, String> {
        self.canvas_text_fonts()
            .text_outline(text, font, small_caps, oblique)
    }

    pub(crate) fn canvas_text_paint(
        &self,
        node: &Node,
        paint: Paint,
        device_scale: f32,
    ) -> CanvasTextPaint {
        let attributes = self.font_attributes(Some(node));
        let request = if node.boolean("__canvas-text-oblique", false) {
            Some(FontRequest {
                family: attributes.0.into(),
                weight: self.effective_weight(attributes.1),
                style: Style::Oblique,
            })
        } else {
            self.font_request(attributes, TextStyle::default())
        };
        let size = match node.properties.get("font-size") {
            Some(xrack_runtime::PropertyRef::Length(Length(size))) => size,
            _ => f64::from(
                node.font_size()
                    .or(self.default_size)
                    .unwrap_or(xrack_layout::DEFAULT_FONT_SIZE),
            ),
        };
        let mut styled = self.font_context().apply_canvas_paint(
            request,
            self.font_scale.scale(size),
            device_scale,
            paint,
            self.system_bold_text,
        );
        // Tab stops belong to authored Canvas coordinates, even when the
        // renderer changes the local unit used to shape and paint text.
        if let Some(xrack_runtime::PropertyRef::Transform2D(transform)) =
            node.properties.get("__canvas-path-paint-space")
        {
            styled.tab_width *= transform.coefficients()[0];
        }
        styled
    }

    pub(crate) fn canvas_text_line<'a>(
        &self,
        text: &'a str,
        paint: &CanvasTextPaint,
        small_caps: bool,
    ) -> Result<Option<CanvasTextLine<'a>>, String> {
        paint.shape(self.font_context(), text, small_caps)
    }

    pub(crate) fn canvas_text_positioned_path(
        &self,
        text: &str,
        paint: &Paint,
        origin: [f32; 2],
        line: Option<&CanvasTextLine<'_>>,
    ) -> Result<Path, String> {
        let mut path = Path::new();
        self.font_context()
            .canvas_outlines(&mut path, paint, text, origin, line, None)?;
        Ok(path)
    }

    pub(crate) fn stroke_canvas_text(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        text: &str,
        paint: &Paint,
        origin: [f32; 2],
        line: Option<&CanvasTextLine<'_>>,
    ) -> Result<(), String> {
        let fonts = self.font_context();
        if let Some(line) = line {
            let mut paint = paint.clone();
            // A tab or bidi boundary can split a single stroke into runs.
            // Share its coverage mask, but composite changes of size (small
            // caps) or face separately, as for the equivalent painted text.
            for runs in line.runs.chunk_by(|a, b| {
                a.shear_angle == 0.0 && b.shear_angle == 0.0 && a.size == b.size && a.font == b.font
            }) {
                let first = &runs[0];
                let slanted = first.shear_angle != 0.0;
                let mut path = Path::new();
                let mut raster = Vec::new();
                paint.set_font_size(first.size);
                for run in runs {
                    let at = [origin[0] + run.offset, origin[1]];
                    fonts.append_outlines(
                        &mut path,
                        &paint,
                        &run.metrics,
                        if slanted { [0.0; 2] } else { at },
                        0.0,
                        Some(&mut raster),
                    );
                }
                if !slanted {
                    stroke_canvas_outlines(canvas, &paint, &path, raster)?;
                    continue;
                }
                // A synthetic slant needs its own origin to transform the
                // pen along with the glyph, like an authored Canvas shear.
                canvas.save();
                canvas.translate(origin[0] + first.offset, origin[1]);
                canvas.skew_x(first.shear_angle);
                let result = stroke_canvas_outlines(canvas, &paint, &path, raster);
                canvas.restore();
                result?;
            }
            return Ok(());
        }
        let mut path = Path::new();
        let mut raster = Vec::new();
        fonts.canvas_outlines(&mut path, paint, text, origin, None, Some(&mut raster))?;
        stroke_canvas_outlines(canvas, paint, &path, raster)
    }
}

fn stroke_canvas_outlines(
    canvas: &mut Canvas<WGPURenderer>,
    paint: &Paint,
    path: &Path,
    raster: Vec<RasterTextRun>,
) -> Result<(), String> {
    // the painter's stroke atlas bakes its default joins and miter limit
    // into the mask. Stroking the outlines applies the Canvas style.
    if !path.is_empty() {
        canvas.stroke_path(path, paint);
    }
    if !raster.is_empty() {
        // Keep bitmap strikes supplied by the native raster route.
        let mut paint = paint.clone();
        for run in raster {
            paint.set_font_size(run.size);
            canvas.save();
            canvas.translate(run.origin[0], run.origin[1]);
            let result = canvas.stroke_glyph_run(run.font, &[], run.glyphs, &paint);
            canvas.restore();
            result.map_err(|error| format!("cannot paint Canvas bitmap glyph: {error}"))?;
        }
    }
    Ok(())
}

impl CanvasTextFonts {
    fn paint(&self, font: &Font, oblique: bool) -> CanvasTextPaint {
        let family = font.family.trim();
        let family = if family.is_empty() {
            &self.default_family
        } else {
            family
        };
        let weight = weight(Some(font.weight), self.default_weight);
        let weight = if self.system_bold_text {
            (weight + 200).min(900)
        } else {
            weight
        };
        let style = if oblique {
            Style::Oblique
        } else if font.italic {
            Style::Italic
        } else {
            Style::Normal
        };
        let request = (!family.is_empty()
            || weight != 400
            || style != Style::Normal
            || self.context.fallback.is_empty())
        .then(|| FontRequest {
            family: family.into(),
            weight,
            style,
        });
        let size = if font.size.0.is_finite() {
            font.size.0
        } else {
            f64::from(self.default_size.unwrap_or(xrack_layout::DEFAULT_FONT_SIZE))
        };
        self.context.apply_canvas_paint(
            request,
            self.font_scale.scale(size),
            1.0,
            Paint::color(Color::white()),
            self.system_bold_text,
        )
    }
}

impl CanvasTextProvider for CanvasTextFonts {
    fn text_width(
        &self,
        text: &str,
        font: &Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<Length, String> {
        let text = canvas_text_single_line(text);
        let paint = self.paint(font, oblique);
        let context = &self.context.context;
        let width = if let Some(line) = paint.shape(&self.context, &text, small_caps)? {
            line.width
        } else {
            context
                .measure_text(0.0, 0.0, &text, &paint.paint)
                .map_err(|error| format!("cannot measure Canvas text: {error}"))?
                .width()
        };
        Ok(Length(f64::from(width) * paint.geometry_scale))
    }

    fn text_outline(
        &self,
        text: &str,
        font: &Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<String, String> {
        let text = canvas_text_single_line(text);
        if text.is_empty() {
            return Ok(String::new());
        }
        let styled = self.paint(font, oblique);
        let paint = styled
            .paint
            .clone()
            .with_text_baseline(Baseline::Alphabetic);
        let line = styled.shape(&self.context, &text, small_caps)?;
        let mut path = SvgOutline {
            path: String::new(),
            scale: styled.geometry_scale,
        };
        self.context
            .canvas_outlines(&mut path, &paint, &text, [0.0; 2], line.as_ref(), None)?;
        Ok(path.path)
    }
}

impl FontContext {
    fn canvas_outlines(
        &self,
        path: &mut impl OutlineBuilder,
        paint: &Paint,
        text: &str,
        [x, y]: [f32; 2],
        line: Option<&CanvasTextLine<'_>>,
        mut raster: Option<&mut Vec<RasterTextRun>>,
    ) -> Result<(), String> {
        if let Some(line) = line {
            let mut paint = paint.clone();
            for run in &line.runs {
                paint.set_font_size(run.size);
                self.append_outlines(
                    path,
                    &paint,
                    &run.metrics,
                    [x + run.offset, y],
                    run.shear_angle,
                    raster.as_deref_mut(),
                );
            }
        } else {
            let metrics = self
                .context
                .measure_text(x, y, text, paint)
                .map_err(|error| format!("cannot shape Canvas text: {error}"))?;
            self.append_outlines(path, paint, &metrics, [0.0; 2], 0.0, raster);
        }
        Ok(())
    }

    fn append_outlines(
        &self,
        path: &mut impl OutlineBuilder,
        paint: &Paint,
        metrics: &TextMetrics,
        origin: [f32; 2],
        shear_angle: f32,
        mut raster: Option<&mut Vec<RasterTextRun>>,
    ) {
        let [x, baseline] = origin;
        let shear = shear_angle.tan();
        for glyph in &metrics.glyphs {
            let mut append = |face: &OutlineFace<'_>| {
                let id = GlyphId(glyph.glyph_id);
                if raster.is_some()
                    && face
                        .glyph_raster_image(id, u16::MAX)
                        .is_some_and(|image| image.format == ttf_parser::RasterImageFormat::PNG)
                {
                    return false;
                }
                let mut outline = PositionedOutline {
                    target: path,
                    x: x + glyph.x,
                    y: glyph.y,
                    scale: paint.font_size() / f32::from(face.units_per_em()),
                    shear,
                    baseline,
                };
                if face.is_variable() {
                    let mut face = face.clone();
                    if let Some(weight) = paint.font_weight() {
                        face.set_variation(Tag::from_bytes(b"wght"), weight);
                    }
                    if let Some(italic) = paint.font_italic() {
                        face.set_variation(Tag::from_bytes(b"ital"), f32::from(u8::from(italic)));
                    }
                    if let Some(slant) = paint.font_slant() {
                        face.set_variation(Tag::from_bytes(b"slnt"), slant);
                    }
                    face.outline_glyph(id, &mut outline);
                } else {
                    face.outline_glyph(id, &mut outline);
                }
                true
            };
            let outlined = self
                .bundled
                .as_ref()
                .and_then(|catalog| {
                    catalog
                        .borrow()
                        .with_outline_face(glyph.font_id, &mut append)
                })
                .or_else(|| {
                    self.catalog
                        .borrow()
                        .with_outline_face(glyph.font_id, append)
                })
                .unwrap_or(false);
            if !outlined && let Some(raster) = &mut raster {
                let position = PositionedGlyph {
                    x: glyph.x,
                    y: glyph.y,
                    glyph_id: glyph.glyph_id,
                };
                let size = paint.font_size();
                if let Some(run) = raster.last_mut().filter(|run| {
                    run.font == glyph.font_id && run.size == size && run.origin == origin
                }) {
                    run.glyphs.push(position);
                } else {
                    raster.push(RasterTextRun {
                        font: glyph.font_id,
                        size,
                        origin,
                        glyphs: vec![position],
                    });
                }
            }
        }
    }
}
