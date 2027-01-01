//! Measure text and emit glyph runs, decorations, and atlas commands.

use super::*;

/// Returns the enabled text-decoration lines as `(offset, thickness)` pairs,
/// where `offset` is the line center relative to the run baseline in +y-down
/// user space. This is the single source of decoration geometry: the painter
/// builds its rects from it and the shadow pass sizes its coverage box with it,
/// so the two can never disagree.
///
/// OpenType position values measure from the baseline with +y pointing up,
/// while canvas y grows downward, so a line's center is the negated position.
/// The overline has no dedicated metric; it sits at the ascent with the
/// underline's thickness, nudged up by half that thickness so it clears the
/// glyphs. Thicknesses are clamped to one user-space unit so lines stay
/// visible for tiny fonts.
fn decoration_lines(
    decoration: TextDecoration,
    metrics: &FontMetrics,
) -> impl Iterator<Item = (f32, f32)> {
    let underline_thickness = metrics.underline_thickness().max(1.0);
    [
        decoration
            .underline
            .then(|| (-metrics.underline_position(), underline_thickness)),
        decoration.strikethrough.then(|| {
            (
                -metrics.strikeout_position(),
                metrics.strikeout_thickness().max(1.0),
            )
        }),
        decoration.overline.then(|| {
            (
                -metrics.ascender() - underline_thickness / 2.0,
                underline_thickness,
            )
        }),
    ]
    .into_iter()
    .flatten()
}

impl<T> Canvas<T>
where
    T: Renderer,
{
    // Text

    /// Adds a font file to the canvas
    pub fn add_font<P: AsRef<FilePath>>(&mut self, file_path: P) -> Result<FontId, ErrorKind> {
        self.text_context.borrow_mut().add_font_file(file_path)
    }

    /// Adds a font to the canvas by reading it from the specified chunk of memory.
    pub fn add_font_mem(&mut self, data: &[u8]) -> Result<FontId, ErrorKind> {
        self.text_context.borrow_mut().add_font_mem(data)
    }

    /// Adds all .ttf files from a directory
    pub fn add_font_dir<P: AsRef<FilePath>>(
        &mut self,
        dir_path: P,
    ) -> Result<Vec<FontId>, ErrorKind> {
        self.text_context.borrow_mut().add_font_dir(dir_path)
    }

    /// Returns the variation axes available for the specified font.
    ///
    /// For variable fonts, this returns information about each axis (e.g. weight, width).
    /// For static fonts, this returns an empty vector.
    ///
    /// Axes are returned in the order they appear in the font's OpenType
    /// `fvar` table. This is the same order that [`Canvas::fill_glyph_run`]
    /// and [`Canvas::stroke_glyph_run`] expect for their normalized
    /// coordinate slices: the i-th coordinate corresponds to the i-th axis.
    pub fn font_variation_axes(
        &self,
        font_id: FontId,
    ) -> Result<Vec<VariationAxisInfo>, ErrorKind> {
        let ctx = self.text_context.borrow();
        let font = ctx.font(font_id).ok_or(ErrorKind::NoFontFound)?;
        Ok(font.variation_axes())
    }

    /// Returns information on how the provided text will be drawn with the specified paint.
    pub fn measure_text<S: AsRef<str>>(
        &self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let scale = self.font_scale() * self.device_px_ratio;
        let invscale = 1.0 / scale;

        self.text_context
            .borrow_mut()
            .measure_text(x * scale, y * scale, text, &text_settings)
            .map(|mut metrics| {
                metrics.scale(invscale);
                metrics
            })
    }

    /// Returns font metrics for a particular Paint, in user-space units.
    ///
    /// The values scale with the paint's font size only — the canvas
    /// transform and DPI factor do not affect them, matching the space
    /// [`measure_text`](Self::measure_text) reports and
    /// [`fill_text`](Self::fill_text) consumes.
    pub fn measure_font(&self, paint: &Paint) -> Result<FontMetrics, ErrorKind> {
        // User-space units, independent of the canvas transform and DPI
        // factor: the same space `measure_text()` reports, `fill_text()`
        // consumes and `TextContext::measure_font()` already returns. The
        // result was previously multiplied by the canvas's internal
        // (quantized) glyph-rasterization scale, so metrics read from a
        // zoomed canvas came back inflated — sub/superscript runs sized from
        // `subscript_size()` grew with the zoom instead of staying anchored
        // to the run's font size.
        self.text_context.borrow_mut().measure_font(
            paint.text.font_size,
            &paint.text.font_ids,
            &paint.text.font_variations,
        )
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
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let max_width = max_width * scale;

        self.text_context
            .borrow_mut()
            .break_text(max_width, text, &text_settings)
    }

    /// Returnes a list of ranges representing each line of text that will fit inside `max_width`
    pub fn break_text_vec<S: AsRef<str>>(
        &self,
        max_width: f32,
        text: S,
        paint: &Paint,
    ) -> Result<Vec<Range<usize>>, ErrorKind> {
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let max_width = max_width * scale;

        self.text_context
            .borrow_mut()
            .break_text_vec(max_width, text, &text_settings)
    }

    /// Fills the provided string with the specified Paint.
    pub fn fill_text<S: AsRef<str>>(
        &mut self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        self.draw_text(x, y, text.as_ref(), paint, RenderMode::Fill)
    }

    /// Strokes the provided string with the specified Paint.
    pub fn stroke_text<S: AsRef<str>>(
        &mut self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        self.draw_text(x, y, text.as_ref(), paint, RenderMode::Stroke)
    }

    /// Fills the provided glyphs with the specified Paint.
    ///
    /// `normalized_coords` specifies variation axis positions for variable
    /// fonts as `i16` values in F2DOT14 format (the OpenType normalized
    /// coordinate representation, range \[-1.0, 1.0\] mapped to
    /// \[-16384, 16384\]), one per axis in `fvar` order. Pass an empty slice
    /// for the font's default instance. These coordinates are typically
    /// obtained from a text shaper (e.g. rustybuzz, harfbuzz, parley).
    /// See [`Canvas::font_variation_axes`] to query the available axes.
    pub fn fill_glyph_run(
        &mut self,
        font_id: FontId,
        normalized_coords: &[i16],
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
    ) -> Result<(), ErrorKind> {
        self.draw_glyph_run(
            glyphs,
            paint,
            font_id,
            Some(normalized_coords),
            RenderMode::Fill,
        )
    }

    /// Strokes the provided glyphs with the specified Paint.
    ///
    /// `normalized_coords` specifies variation axis positions for variable
    /// fonts as `i16` values in F2DOT14 format (the OpenType normalized
    /// coordinate representation, range \[-1.0, 1.0\] mapped to
    /// \[-16384, 16384\]), one per axis in `fvar` order. Pass an empty slice
    /// for the font's default instance. These coordinates are typically
    /// obtained from a text shaper (e.g. rustybuzz, harfbuzz, parley).
    /// See [`Canvas::font_variation_axes`] to query the available axes.
    pub fn stroke_glyph_run(
        &mut self,
        font_id: FontId,
        normalized_coords: &[i16],
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
    ) -> Result<(), ErrorKind> {
        self.draw_glyph_run(
            glyphs,
            paint,
            font_id,
            Some(normalized_coords),
            RenderMode::Stroke,
        )
    }

    /// Dispatch an explicit set of `GlyphDrawCommands` to the renderer. Use this only if you are
    /// using a custom font rasterizer/layout.
    pub fn draw_glyph_commands(&mut self, draw_commands: GlyphDrawCommands, paint: &Paint) {
        let transform = self.state().transform;

        // Apply global alpha
        let mut paint_flavor = paint.flavor.clone();
        paint_flavor.mul_alpha(self.state().alpha);

        for cmd in draw_commands.alpha_glyphs {
            self.draw_atlas_quads(
                cmd.quads,
                transform,
                &paint_flavor,
                GlyphTexture::AlphaMask(cmd.image_id),
            );
        }
        for cmd in draw_commands.color_glyphs {
            self.draw_atlas_quads(
                cmd.quads,
                transform,
                &paint_flavor,
                GlyphTexture::ColorTexture(cmd.image_id),
            );
        }
    }

    // Private

    fn draw_text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        paint: &Paint,
        render_mode: RenderMode,
    ) -> Result<TextMetrics, ErrorKind> {
        use itertools::Itertools;

        let scale = self.font_scale() * self.device_px_ratio;
        let invscale = 1.0 / scale;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let mut layout = text::shape(
            x * scale,
            y * scale,
            &mut self.text_context.borrow_mut(),
            &text_settings,
            text,
            None,
        )?;

        // Whether anything will actually be painted; decorations and shadows
        // hang off the run only when it has at least one drawable glyph.
        let has_drawable_glyphs = layout
            .glyphs
            .iter()
            .any(|shaped_glyph| !shaped_glyph.c.is_control());

        // Font metrics for the run in user-space units, matching the user-space
        // baseline. Fetched once (with the same variations the run was shaped
        // with) and shared by the shadow-extent computation and the decoration
        // painter below.
        let run_font_metrics = {
            let text_context = self.text_context.borrow();
            text_context
                .measure_font(
                    paint.text.font_size,
                    &paint.text.font_ids,
                    &paint.text.font_variations,
                )
                .ok()
        };

        // Draw the drop shadow (if any) under the text. The shaped layout gives a
        // user-space box; transform its corners by the CTM to obtain device-space
        // bounds and let render_shadow re-enter draw_text with the shadow tint.
        // The re-entered draw_text draws glyphs *and* decoration lines (with
        // shadows suppressed), so a single shadow covers the whole painting
        // operation, matching the drawing model — decorations are not shadowed
        // separately. (render_shadow disables shadows in the state so this does
        // not recurse.)
        if self.shadow_enabled() {
            // Layout metrics are in the scaled shaping space; bring them back to
            // user space. The horizontal extent unions the glyph ink boxes with
            // the run's advance box (layout.x .. layout.x + width): negative letter
            // spacing can collapse the advance width while ink is still painted,
            // yet the decoration lines are drawn across that advance box, so the
            // shadow must cover both.
            let (mut gx0, mut gx1) = (f32::INFINITY, f32::NEG_INFINITY);
            for glyph in &layout.glyphs {
                gx0 = gx0.min(glyph.x);
                gx1 = gx1.max(glyph.x + glyph.width);
            }
            let (ux0, uy0, ux1, uy1) = if gx0 <= gx1 {
                let rx0 = layout.x.min(layout.x + layout.width());
                let rx1 = layout.x.max(layout.x + layout.width());
                let x0 = (gx0 * invscale).min(rx0 * invscale);
                let x1 = (gx1 * invscale).max(rx1 * invscale);
                // The vertical extent starts from the font's line box (baseline -
                // ascent .. baseline - descent), not the glyph ink box: an ink-box
                // extent would clip the shadows of ascenders, descenders and
                // diacritics on short (x-height-only) runs like "www". Any enabled
                // decoration lines are unioned in through the same geometry the
                // painter uses, so a line outside the line box (the nudged
                // overline, a font with an unusual underline position) grows the
                // box with it.
                let baseline = layout.baseline() * invscale;
                let (ascent, descent) = run_font_metrics
                    .as_ref()
                    .map_or((0.0, 0.0), |m| (m.ascender(), m.descender()));
                let (mut top, mut bottom) = (baseline - ascent, baseline - descent);
                if let Some(metrics) = &run_font_metrics {
                    for (offset, thickness) in decoration_lines(paint.text.text_decoration, metrics)
                    {
                        top = top.min(baseline + offset - thickness / 2.0);
                        bottom = bottom.max(baseline + offset + thickness / 2.0);
                    }
                }
                // A little slack for antialiased edges and blur reach.
                let margin = paint.text.font_size * 0.2;
                (x0 - margin, top - margin, x1 + margin, bottom + margin)
            } else {
                // No drawable glyphs: nothing painted, nothing to shadow.
                (0.0, 0.0, 0.0, 0.0)
            };

            let transform = self.state().transform;
            let mut device = Bounds::default();
            for (cx, cy) in [(ux0, uy0), (ux1, uy0), (ux1, uy1), (ux0, uy1)] {
                let (dx, dy) = transform.transform_point(cx, cy);
                device.minx = device.minx.min(dx);
                device.miny = device.miny.min(dy);
                device.maxx = device.maxx.max(dx);
                device.maxy = device.maxy.max(dy);
            }

            // Skip only when the offset+blurred shadow cannot reach the target;
            // text just off-screen may still cast an on-screen shadow.
            if self.shadow_could_be_visible(device) {
                let text = text.to_owned();
                // Draw the text with its *real* paint so the shadow is built from
                // the glyphs' true coverage/alpha; render_shadow keeps that alpha
                // and colours it by the shadow color after the blur.
                let shadow_paint = paint.clone();
                self.render_shadow(device, move |canvas| {
                    let _ = canvas.draw_text(x, y, &text, &shadow_paint, render_mode);
                });
            }
        }

        // The run-level shadow above is the only shadow this text should cast.
        // draw_glyph_run casts its own shadow for each glyph run, which would
        // otherwise add a second shadow on top of it — so suppress shadows while the
        // actual glyphs are drawn, restoring afterwards (also on error).
        let saved_shadow_color = self.state().shadow_color;
        self.state_mut().shadow_color = Color::rgbaf(0.0, 0.0, 0.0, 0.0);

        let mut glyph_run_result = Ok(());
        for (font_id, glyph_run) in &layout
            .glyphs
            .iter()
            .filter(|shaped_glyph| !shaped_glyph.c.is_control())
            .chunk_by(|g| g.font_id)
        {
            glyph_run_result = self.draw_glyph_run(
                glyph_run.map(|shaped_glyph| PositionedGlyph {
                    x: shaped_glyph.x * invscale,
                    y: shaped_glyph.y * invscale,
                    glyph_id: shaped_glyph.glyph_id,
                }),
                paint,
                font_id,
                None,
                render_mode,
            );
            if glyph_run_result.is_err() {
                break;
            }
        }

        layout.scale(invscale);

        // Text decorations are an SVG/CSS extension (Canvas 2D has none). They are
        // emitted as plain filled rectangles in user space — the same coordinate
        // space as the `* invscale` glyph positions handed to `draw_glyph_run` —
        // so `fill_path` runs them through the identical canvas transform the
        // glyph runs use. That keeps the lines aligned with the glyphs across the
        // direct-outline, atlas, and scale-baked-atlas paths alike.
        //
        // They are drawn while shadows are still suppressed: the run-level shadow
        // pass above already rendered the decorations into its coverage (it
        // re-enters draw_text, which draws them), so glyphs and decorations share
        // a single shadow and the lines must not cast a second one.
        if glyph_run_result.is_ok() && !paint.text.text_decoration.is_none() && has_drawable_glyphs
        {
            if let Some(metrics) = &run_font_metrics {
                self.draw_text_decorations(
                    paint,
                    metrics,
                    layout.baseline(),
                    layout.x,
                    layout.width(),
                );
            }
        }

        // Restore the shadow state on the success and error paths alike.
        self.state_mut().shadow_color = saved_shadow_color;
        glyph_run_result?;

        Ok(layout)
    }

    /// Emits the enabled text-decoration lines for a run as filled rectangles in
    /// user space. `baseline` is the run baseline (user space, +y down), `x` the
    /// run's left edge, and `width` its advance width. `metrics` is the run's
    /// font metrics in the same user-space units as `baseline`.
    fn draw_text_decorations(
        &mut self,
        paint: &Paint,
        metrics: &FontMetrics,
        baseline: f32,
        x: f32,
        width: f32,
    ) {
        // NOTE: this assumes a horizontal writing mode. The lines run along the
        // advance direction (x) and are offset perpendicular to it (y), spanning
        // `[x, x + width]` at a baseline-relative y. That is correct for both LTR
        // and RTL runs, since a horizontal decoration is direction-independent.
        // A vertical writing mode (top-to-bottom) would need the lines to run
        // along y and offset along x, driven by vertical metrics; the geometry
        // below would have to be generalized to the advance axis rather than
        // hardcoding x as the run axis.
        //
        // All enabled lines share one path (a single verbs/coords allocation) and
        // one fill_path call, so a run costs one draw no matter how many lines
        // are on. The rects are disjoint horizontal bands, and the paint below
        // forces NonZero filling, so any degenerate overlap (e.g. thickness
        // clamping on tiny fonts) still paints solid.
        let mut path = Path::new();
        for (offset, thickness) in decoration_lines(paint.text.text_decoration, metrics) {
            path.rect(x, baseline + offset - thickness / 2.0, width, thickness);
        }

        if path.is_empty() {
            return;
        }

        // The decoration takes the text paint's color, matching SVG where the
        // decoration uses the text fill. The full paint flavor (gradient/image)
        // is reused as-is so a gradient-filled run gets a gradient-filled line.
        let line_paint = paint.clone().with_fill_rule(FillRule::NonZero);
        self.fill_path(&path, &line_paint);
    }

    fn draw_glyph_run(
        &mut self,
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
        font_id: FontId,
        explicit_coords: Option<&[i16]>,
        render_mode: RenderMode,
    ) -> Result<(), ErrorKind> {
        // TODO: Early out if text is outside the canvas bounds, or maybe even check for each character in layout.

        let text_context = self.text_context.clone();
        let text_context = text_context.borrow();

        // How this glyph run is rasterized for the current canvas transform.
        #[derive(Clone, Copy)]
        enum Rasterization {
            Path,
            Atlas,
            ScaledAtlas {
                scale: f32,
                true_scale: f32,
                translation: (f32, f32),
            },
        }

        // Classify the canvas transform. 1e-3 epsilon: tight enough to catch any
        // intentional transform, loose enough to tolerate matrix-op drift.
        let rasterization = match self.state().transform.as_uniform_scale_translation(1e-3) {
            // Rotation / skew / non-uniform / negative scale: outline rendering.
            None => Rasterization::Path,
            Some((true_scale, tx, ty)) => {
                // Quantize the baked scale so small animation steps don't churn the
                // atlas; 1/16 steps (≈6%) are imperceptible at typical zoom levels.
                let scale = geometry::quantize(true_scale, 1.0 / 16.0).max(1.0 / 16.0);
                if paint.text.font_size * scale > 92.0 {
                    // Cached bitmap would be too large.
                    Rasterization::Path
                } else if scale == 1.0 {
                    // Pure translation (within a quantization step): nothing to bake.
                    Rasterization::Atlas
                } else if matches!(paint.flavor, PaintFlavor::Color(_)) {
                    Rasterization::ScaledAtlas {
                        scale,
                        true_scale,
                        translation: (tx, ty),
                    }
                } else {
                    // Gradients/images map their coordinates through the canvas
                    // transform that the atlas path swaps out for a translation,
                    // which would shift them; keep those direct.
                    Rasterization::Path
                }
            }
        };

        let need_direct_rendering = matches!(rasterization, Rasterization::Path);
        let effective_scale = match rasterization {
            Rasterization::ScaledAtlas { scale, .. } => scale,
            _ => 1.0,
        };
        let effective_font_size = paint.text.font_size * effective_scale;

        // Everything measured in user text space crosses into the rasterizer's
        // space through `effective_scale`, exactly once, right here: font size,
        // glyph positions (below), and the stroke width. Bake-space consumers
        // (the atlas) receive the scaled values; the live-transform consumer
        // (`render_direct`) has `effective_scale == 1` and receives them
        // untouched, letting the canvas transform apply the scale instead.
        // Splitting these -- scaling some quantities and not others, or scaling
        // one of them twice -- is what made stroke widths change with the zoom
        // regime rather than the zoom.
        let mut stroke = paint.stroke.clone();
        stroke.line_width *= effective_scale;

        let Some(font) = text_context.font(font_id) else {
            return Err(ErrorKind::NoFontFound);
        };

        // A fallback face has its own axes, order and design ranges. Resolve
        // tagged values on the font chosen by shaping. A pre-shaped run
        // supplies its own coordinates, including [] for its default face.
        let resolved;
        let (font_face, normalized_coords) = match explicit_coords {
            Some(coords) => (font.face_ref_with_normalized_coords(coords), coords),
            None => {
                let face = font.face_ref_with_variations(&paint.text.font_variations);
                resolved = if paint.text.font_variations.is_empty() {
                    Vec::new()
                } else {
                    face.normalized_coords()
                };
                (face, resolved.as_slice())
            }
        };

        // TODO: create on demand

        let mut color_glyphs = Vec::new();

        let glyphs_it = glyphs.into_iter();
        let non_color_glyphs = glyphs_it
            .filter(|glyph| {
                if font.is_bitmap_glyph(&font_face, glyph.glyph_id, normalized_coords) {
                    color_glyphs.push(glyph.clone());

                    false
                } else {
                    true
                }
            })
            .collect::<Vec<_>>();

        let device_bounds = |include_color, margin: f32| {
            let scale = font.scale(paint.text.font_size);
            let transform = self.state().transform;
            Bounds::from_points(
                non_color_glyphs
                    .iter()
                    .chain(color_glyphs.iter().filter(|_| include_color))
                    .filter_map(|glyph| {
                        let glyph_data =
                            font.glyph(&font_face, glyph.glyph_id, normalized_coords)?;
                        let metrics = &glyph_data.metrics;
                        let x0 = glyph.x + metrics.bearing_x * scale - margin;
                        let y0 = glyph.y - metrics.bearing_y * scale - margin;
                        let x1 = glyph.x + (metrics.bearing_x + metrics.width) * scale + margin;
                        let y1 = glyph.y + (metrics.height - metrics.bearing_y) * scale + margin;
                        Some([(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
                    })
                    .flatten()
                    .map(|(x, y)| transform.transform_point(x, y)),
            )
        };
        // An atlas texel stores the glyph's coverage over a whole pixel.
        // Multiplying it by an independently sampled clip can show ink
        // outside the intersection. Keep the shaped positions and use
        // outlines when the run reaches a clip that divides pixels.
        let stroke_reach = if render_mode == RenderMode::Stroke {
            paint.stroke.reach(paint.stroke.line_width)
        } else {
            0.0
        };
        let outline_for_clip = !need_direct_rendering
            && paint.shape_anti_alias
            && !non_color_glyphs.is_empty()
            && self.has_device_outline_clip()
            && self
                .device_outline_clips(device_bounds(false, stroke_reach))
                .is_some();

        // Cast one shadow for the whole run, as draw_text() does. Shadow
        // rendering turns shadows off before drawing the run's coverage.
        if self.shadow_enabled() {
            let margin = paint.text.font_size * 0.2
                + if render_mode == RenderMode::Stroke {
                    paint.stroke.line_width * 0.5
                } else {
                    0.0
                };
            let device = device_bounds(true, margin);
            // Bounds without a glyph are empty and cannot be visible.
            if self.shadow_could_be_visible(device) {
                self.render_shadow(device, |canvas| {
                    let glyphs = non_color_glyphs.iter().chain(&color_glyphs).cloned();
                    let _ =
                        canvas.draw_glyph_run(glyphs, paint, font_id, explicit_coords, render_mode);
                });
            }
        }

        // When baking scale into the rasterization, pre-multiply glyph positions
        // by `effective_scale` so that under a translation-only canvas transform
        // they still land at the original screen position.
        let scaled = |g: &PositionedGlyph| PositionedGlyph {
            x: g.x * effective_scale,
            y: g.y * effective_scale,
            glyph_id: g.glyph_id,
        };

        let mut draw_commands = if need_direct_rendering || outline_for_clip {
            // render_direct() draws each glyph with fill_path_internal() or stroke_path_internal(),
            // which would cast a shadow for each glyph on top of the run's shadow. The atlas path
            // casts none.
            let saved_shadow_color = self.state().shadow_color;
            self.state_mut().shadow_color = Color::rgbaf(0.0, 0.0, 0.0, 0.0);
            let result = text::render_direct(
                self,
                font,
                &font_face,
                non_color_glyphs.into_iter(),
                &paint.flavor,
                paint.shape_anti_alias,
                &paint.stroke,
                paint.text.font_size,
                render_mode,
                normalized_coords,
            );
            self.state_mut().shadow_color = saved_shadow_color;
            result?;
            GlyphDrawCommands::default()
        } else {
            let atlas = self.glyph_atlas.clone();
            let mut render = || {
                atlas.render_atlas(
                    self,
                    font_id,
                    font,
                    &font_face,
                    non_color_glyphs.iter().map(scaled),
                    effective_font_size,
                    stroke.line_width,
                    render_mode,
                    normalized_coords,
                )
            };
            if render_mode == RenderMode::Fill
                && normalized_coords.is_empty()
                && color_glyphs.is_empty()
            {
                atlas.positioned_line(
                    font_id,
                    effective_font_size,
                    effective_scale,
                    &non_color_glyphs,
                    render,
                )?
            } else {
                render()?
            }
        };

        if !color_glyphs.is_empty() {
            let color_commands = {
                let atlas = if need_direct_rendering {
                    self.ephemeral_glyph_atlas
                        .get_or_insert_with(|| Rc::new(GlyphAtlas::new(&self.text_context)))
                        .clone()
                } else {
                    self.glyph_atlas.clone()
                };

                // A bitmap glyph is drawn at a whole pixel: neither rasterizer shifts it by the
                // fraction of x. Truncating x, as render_atlas() does to place the quad, gives the
                // glyph one atlas entry instead of one for each subpixel offset.
                let whole_pixel = |g: PositionedGlyph| PositionedGlyph {
                    x: g.x.trunc(),
                    ..g
                };

                // Color glyphs on the atlas path follow the same scale baking.
                // On the direct path we leave them at the original font_size —
                // that already matches today's behavior.
                if need_direct_rendering {
                    atlas.render_atlas(
                        self,
                        font_id,
                        font,
                        &font_face,
                        color_glyphs.into_iter().map(whole_pixel),
                        paint.text.font_size,
                        stroke.line_width,
                        render_mode,
                        normalized_coords,
                    )?
                } else {
                    atlas.render_atlas(
                        self,
                        font_id,
                        font,
                        &font_face,
                        color_glyphs.iter().map(scaled).map(whole_pixel),
                        effective_font_size,
                        stroke.line_width,
                        render_mode,
                        normalized_coords,
                    )?
                }
            };

            draw_commands
                .alpha_glyphs
                .extend(color_commands.alpha_glyphs);
            draw_commands
                .color_glyphs
                .extend(color_commands.color_glyphs);
        }

        // For the scaled-atlas path, present the pre-scaled glyph quads with a
        // translation-only transform so the bitmap shows at its on-screen pixel
        // size. render_atlas already emitted quads in the scaled glyph space, so
        // only draw_glyph_commands (which applies the canvas transform) needs the
        // swap — and since it is infallible, the transform is always restored even
        // though the fallible rendering above used `?`.
        match rasterization {
            Rasterization::ScaledAtlas {
                scale,
                true_scale,
                translation: (tx, ty),
            } => {
                // Rasterize at the quantized scale (cache-stable) but position with
                // the TRUE scale: present the pre-scaled quads under the residual
                // scale true/quantized (within one 1/16 step of 1.0) plus the true
                // translation. This keeps glyphs locked to the same on-screen point
                // as vector geometry under any zoom, instead of snapping by the
                // quantization error times the glyph's distance from the origin.
                let residual = true_scale / scale;
                let saved = self.state().transform;
                self.state_mut().transform = Transform2D::new(residual, 0.0, 0.0, residual, tx, ty);
                self.draw_glyph_commands(draw_commands, paint);
                self.state_mut().transform = saved;
            }
            _ => self.draw_glyph_commands(draw_commands, paint),
        }

        Ok(())
    }

    pub(super) fn font_scale(&self) -> f32 {
        let avg_scale = self.state().transform.average_scale();

        geometry::quantize(avg_scale, 0.1).min(7.0)
    }
}
