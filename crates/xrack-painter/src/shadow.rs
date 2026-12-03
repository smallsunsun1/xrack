//! Drop shadows: the shadow state and the coverage pass that casts a shape's
//! or a layer's shadow.

use super::*;

impl<T> Canvas<T>
where
    T: Renderer,
{
    /// Sets the color of drop shadows drawn behind subsequent fills, strokes and text.
    ///
    /// This mirrors the Canvas 2D `shadowColor` attribute. The default is a fully
    /// transparent color (`rgba(0, 0, 0, 0)`), which disables shadows: when the
    /// shadow color is fully transparent no offscreen shadow pass is performed and
    /// drawing adds zero overhead. The shadow color's own alpha multiplies the
    /// shadow's coverage.
    ///
    /// # Performance
    ///
    /// Shadows are not cheap: every shadowed fill, stroke or text draw renders the
    /// shape's coverage into a transient offscreen image sized to its padded
    /// bounds, runs a two-pass Gaussian blur over it (when `shadowBlur` is
    /// non-zero), and composites the result — per draw, every frame. Prefer
    /// shadowing a few composed shapes over many small primitives, and if the
    /// same shadowed shape is drawn every frame, consider rendering it once into
    /// an [image](Self::create_image_empty) via
    /// [`set_render_target`](Self::set_render_target) and re-drawing that cached
    /// image instead. Setting a fully transparent shadow color restores the
    /// zero-overhead path.
    pub fn set_shadow_color(&mut self, color: Color) {
        self.state_mut().shadow_color = color;
    }

    /// Sets the blur radius applied to drop shadows.
    ///
    /// This mirrors the Canvas 2D `shadowBlur` attribute. Following the HTML
    /// drawing model, the shadow image is blurred with a Gaussian whose standard
    /// deviation is `shadowBlur / 2`, expressed in output (device) pixels. The
    /// default is `0` (no blur). Negative or non-finite values are ignored.
    ///
    /// One blur shader pass covers a standard deviation of 8 device pixels
    /// (`shadowBlur` 16; its kernel reach is bounded at +/-24 px, a GLES 2.0
    /// constraint on loop bounds). A larger blur runs as several passes that
    /// compose to the requested sigma, the way a filter chain's blur does
    /// (see [`filter_image_chain`](Self::filter_image_chain)), with the
    /// shadow's offscreen padded by the full reach, so `shadowBlur` 40 spreads
    /// like the browsers' sigma 20 rather than a sigma-8 one; the pass count
    /// grows with the square of the sigma, up to a sigma of 128 (`shadowBlur`
    /// 256), and each pass's kernel stops at 2.875 sigma, so the composed
    /// blur lands within 2 % of the requested sigma.
    pub fn set_shadow_blur(&mut self, blur: f32) {
        if blur.is_finite() && blur >= 0.0 {
            self.state_mut().shadow_blur = blur;
        }
    }

    /// Sets the drop shadow offset, in output (device) pixels.
    ///
    /// This mirrors the Canvas 2D `shadowOffsetX`/`shadowOffsetY` attributes.
    /// Positive `x` shifts the shadow right and positive `y` shifts it down. Per
    /// the spec the offset is *not* affected by the current transformation
    /// matrix: it keeps the same magnitude and direction relative to the shape
    /// regardless of scale or rotation. Non-finite values are ignored (the
    /// previous offset is preserved), matching the Canvas setter semantics used
    /// by `set_shadow_blur`. The default is `(0, 0)`.
    pub fn set_shadow_offset(&mut self, x: f32, y: f32) {
        if x.is_finite() && y.is_finite() {
            self.state_mut().shadow_offset = [x, y];
        }
    }

    /// Returns `true` when the current state would paint a visible drop shadow.
    ///
    /// Matching the Canvas spec, a shadow is only drawn when the shadow color is
    /// not fully transparent *and* at least one of the blur or offset components
    /// is non-zero. (An opaque shadow color with zero blur and zero offset would
    /// land exactly under the shape and contribute nothing, so the spec treats it
    /// as no shadow.) When this returns `false` the drawing entry points skip the
    /// whole offscreen shadow pass, so the common (no-shadow) case has zero added
    /// cost.
    pub(crate) fn shadow_enabled(&self) -> bool {
        let state = self.state();
        state.alpha > 0.0
            && state.shadow_color.a > 0.0
            && (state.shadow_blur != 0.0
                || state.shadow_offset[0] != 0.0
                || state.shadow_offset[1] != 0.0)
    }

    /// Returns `true` when the drop shadow for a shape with the given device-space
    /// `shape_bounds` could land on the render target once the (device-space)
    /// shadow offset and blur spread are taken into account.
    ///
    /// Drawing entry points must not cull a shadow on the shape's own bounds
    /// alone: a shape entirely off-screen can still cast a visible shadow when the
    /// offset and/or blur pull the shadow back onto the target. The blur spread is
    /// `ceil(3 * sigma)` (sigma = `shadowBlur / 2`), which covers >99.7% of the
    /// Gaussian — the same reach `render_shadow` uses to pad its offscreen image.
    pub(crate) fn shadow_could_be_visible(&self, shape_bounds: Bounds) -> bool {
        let state = self.state();
        let [ox, oy] = state.shadow_offset;
        let spread = (state.shadow_blur / 2.0 * 3.0).ceil();
        let minx = shape_bounds.minx + ox - spread;
        let miny = shape_bounds.miny + oy - spread;
        let maxx = shape_bounds.maxx + ox + spread;
        let maxy = shape_bounds.maxy + oy + spread;
        maxx >= 0.0 && minx <= self.width() as f32 && maxy >= 0.0 && miny <= self.height() as f32
    }

    /// Renders a drop shadow for a shape whose device-space bounding box is
    /// `shape_bounds`, using the supplied closure to draw the shape's coverage.
    ///
    /// Per the Canvas drawing model the shadow is built from the *alpha of the
    /// actually-rendered source*, not from a forced-opaque tint: a semi-transparent
    /// fill, or a gradient/image with transparent texels, must cast a
    /// correspondingly weaker shadow. To achieve this the closure draws the real
    /// source (its actual paint and per-pixel alpha) into a transient offscreen
    /// image, then opaque white is composited over it with
    /// `CompositeOperation::SourceIn`, which leaves the source's alpha in every
    /// channel. That image is then Gaussian-blurred (standard deviation
    /// `shadowBlur / 2`) through the chain planner's passes ([`blur_passes`]):
    /// a sigma above the shader's per-pass bound runs down the pyramid and
    /// back, and the result is composited into the current render target,
    /// translated by the device-space shadow offset, drawn *under* the actual
    /// shape and tinted by `shadowColor` as it lands, so each pixel gets
    /// `shadowColor.rgb` at alpha `blurred alpha * shadowColor.a`. The current
    /// scissor, global alpha and composite operation are honored when
    /// compositing.
    ///
    /// The colour goes on after the blur, rounded once into the target, in
    /// Canvas 2D's order (copy the alpha, blur it, then colour it), as
    /// Firefox applies it too. Coloured first, an 8-bit store
    /// holds the colour premultiplied by the shadow's alpha at every blur
    /// pass. That is a fraction of a step for a near-black colour, the more so
    /// in linearRGB, where `#0b0d10` at alpha 0.6 is 0.5 to 0.8 of one. Each
    /// pass rounds it to a whole step, and unpremultiplied the shadow comes out
    /// up to twice its colour.
    ///
    /// `draw_coverage` is expected to issue the shape's normal draw command(s) with
    /// its real paint; the canvas transform in effect during the call already maps
    /// the shape's device-space coordinates into the offscreen image.
    #[expect(
        clippy::expect_used,
        reason = "A blur image is reserved only when a blur plan exists."
    )]
    pub(crate) fn render_shadow(
        &mut self,
        shape_bounds: Bounds,
        draw_coverage: impl FnOnce(&mut Self),
    ) {
        // Degenerate / off-screen bounds: nothing to cast a shadow from.
        if shape_bounds.maxx <= shape_bounds.minx || shape_bounds.maxy <= shape_bounds.miny {
            return;
        }
        // A draw whose commands are suppressed - past MAX_STATE_DEPTH, or in
        // a discarded pass-through layer - loses its composite too: no
        // coverage pass into a store nothing reads.
        if self.commands_suppressed() {
            return;
        }

        let state = *self.state();
        let shadow_color = state.shadow_color;

        // Standard deviation in device pixels (HTML drawing model: sigma = blur/2).
        let sigma = state.shadow_blur / 2.0;

        // The shadow offset is expressed in output (device) pixels and, per the
        // Canvas spec, is NOT affected by the current transformation matrix: it
        // keeps the same magnitude and direction relative to the shape under any
        // scale or rotation. Apply the raw components directly when positioning
        // the blurred shadow (matching WebKit: "canvas shadows must not be
        // affected by any transformation and keep the same offset relative to the
        // shape").
        let [txx, txy] = state.shadow_offset;

        // Pad the offscreen image for the blur kernel reach (~3 sigma covers
        // >99.7% of the Gaussian) plus a fringe pixel for antialiased edges.
        // The reach is the true sigma's: the blur below runs as as many
        // passes as it takes to compose to it.
        let pad = blur_reach([[sigma; 2]]).map_or(0.0, |reach| reach[0]) + FRINGE_PAD;
        // Bounded like a layer's: a shadow whose padded coverage would pass
        // the texture limit keeps its coverage and loses reach at the edge.
        let pad = bounded_pad(
            pad,
            (shape_bounds.maxx - shape_bounds.minx).max(shape_bounds.maxy - shape_bounds.miny),
            self.renderer.max_texture_size(),
            transient::SHADOW_GRANULARITY,
        );

        // Coverage is rendered at the shape's own location; the offset is applied
        // later when compositing, so the offscreen only needs to bound the shape.
        let plan = StoreSpan::padded(
            shape_bounds.minx,
            shape_bounds.miny,
            shape_bounds.maxx,
            shape_bounds.maxy,
            [pad; 2],
        )
        .store(transient::SHADOW_GRANULARITY);
        let limit = self.renderer.max_texture_size();
        if !plan.fits(limit) {
            return;
        }
        let (minx, miny) = plan.origin;
        let (width, height) = (plan.width, plan.height);

        let blur_plan = (sigma >= 0.01).then(|| blur_passes(sigma, sigma));
        let work = blur_plan
            .as_deref()
            .map_or(0, |passes| filter_work(passes, width, height));
        if !self.reserve_filter_work(work) {
            return;
        }

        // Offscreen render targets store premultiplied-alpha results, so flag the
        // images as PREMULTIPLIED. Otherwise the image-sampling shader would
        // re-premultiply on composite (multiplying rgb by alpha a second time),
        // darkening partially-transparent shadow texels — which the source-alpha
        // shadow now produces wherever the source is semi-transparent or
        // antialiased.
        //
        // Image render targets store their content vertically flipped in texture
        // space: both backends keep the GL FBO convention where canvas y = 0 lands
        // on the *last* texture row (the wgpu backend's texture-target vertex
        // stage reproduces it deliberately, and the glyph atlas pre-flips its
        // rasterization coordinates to compensate). FLIP_Y declares that
        // orientation so the composite below samples the coverage upright;
        // without it the shadow is mirrored about its rect's horizontal midline.
        // A blur pass keeps that orientation (its two draws flip twice); each
        // identity pass of a pyramid turns it over once, so the blurred image
        // declares FLIP_Y only when the plan leaves it stored that way.
        let image_flags = ImageFlags::PREMULTIPLIED | ImageFlags::FLIP_Y;
        // Both come from the transient pool: past the budget the shadow is
        // skipped rather than allocated, like a layer degrading.
        let Ok(coverage_image) = self.acquire_transient_image(width, height, image_flags) else {
            self.refund_filter_work(work);
            return;
        };
        // The blur kernel divides by sigma, so a zero (or sub-pixel) blur skips
        // the filter pass entirely — and with it the second offscreen image.
        let (blurred_image, scratch) = match &blur_plan {
            Some(passes) => {
                let blurred_flags = if plan_stores_flipped(passes, true) {
                    image_flags
                } else {
                    ImageFlags::PREMULTIPLIED
                };
                match self.acquire_transient_image(width, height, blurred_flags) {
                    Ok(image) => match self.acquire_filter_scratches(width, height, passes, 1, 0) {
                        Ok(scratch) => (Some(image), Some(scratch)),
                        Err(_) => {
                            self.rollback_transient_image(image);
                            self.rollback_transient_image(coverage_image);
                            self.refund_filter_work(work);
                            return;
                        }
                    },
                    Err(_) => {
                        self.rollback_transient_image(coverage_image);
                        self.refund_filter_work(work);
                        return;
                    }
                }
            }
            None => (None, None),
        };

        // The coverage pass: the real source (its actual paint and per-pixel
        // alpha) drawn into the coverage image, in device space translated so
        // the padded bbox origin maps to (0, 0), then recolored opaque white
        // under SourceIn so every channel carries source.alpha - a transparent
        // source casts nothing, a half-alpha source a half-strength shadow.
        // Then the blur: the planner's passes from the coverage image into the
        // blurred one, through the scratches reserved for them; a sharp shadow
        // composites the coverage directly. The colour comes in at the
        // composite below.
        let mut coverage_transform = Transform2D::translation(-minx, -miny);
        coverage_transform.premultiply(&state.transform);
        let source_image = self.offscreen_pass(
            RenderTarget::Image(coverage_image),
            coverage_transform,
            |canvas| {
                canvas.clear_rect(
                    0,
                    0,
                    width as u32,
                    height as u32,
                    Color::rgbaf(0.0, 0.0, 0.0, 0.0),
                );
                draw_coverage(canvas);
                canvas.state_mut().composite_operation =
                    CompositeOperationState::new(CompositeOperation::SourceIn);
                canvas.fill_device_rect(
                    0.0,
                    0.0,
                    width as f32,
                    height as f32,
                    &PaintFlavor::Color(Color::white()),
                );
                let (Some(blurred_image), Some(scratch)) = (blurred_image, scratch) else {
                    return coverage_image;
                };
                let passes = blur_plan
                    .as_deref()
                    .expect("a blurred image has a blur plan");
                canvas.run_filter_passes(
                    blurred_image,
                    passes,
                    coverage_image,
                    scratch,
                    true,
                    (0.0, 0.0),
                );
                blurred_image
            },
        );

        let dst_x = minx + txx;
        let dst_y = miny + txy;

        // The shadow image carries the blurred source alpha in every channel
        // (white, premultiplied); the tint, premultiplied by the paint, scales
        // it to shadowColor at shadowColor.a times the current global alpha,
        // computed per pixel and rounded once into the target.
        let tint = Color::rgbaf(
            shadow_color.r,
            shadow_color.g,
            shadow_color.b,
            shadow_color.a * state.alpha,
        );
        let mut shadow_paint = Paint::image_tint(
            source_image,
            dst_x,
            dst_y,
            width as f32,
            height as f32,
            0.0,
            tint,
        );
        shadow_paint.set_anti_alias(false);

        // Composite in plain device space (identity transform) at the offset
        // position, honoring the caller's scissor and composite operation.
        // A shadow casts no shadow of its own: mute the shadow state around
        // the blit.
        self.state_mut().shadow_color = Color::rgbaf(0.0, 0.0, 0.0, 0.0);
        self.fill_device_rect(
            dst_x,
            dst_y,
            width as f32,
            height as f32,
            &shadow_paint.flavor,
        );
        self.state_mut().shadow_color = shadow_color;

        // The composite that reads them is recorded; the next shadow of this
        // size draws into the same images (the chain released its scratches).
        self.release_transient_image(coverage_image);
        if let Some(blurred_image) = blurred_image {
            self.release_transient_image(blurred_image);
        }
    }
}
