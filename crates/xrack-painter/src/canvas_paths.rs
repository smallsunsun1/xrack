//! Measure, fill, and stroke vector paths in the current canvas state.

use super::*;

impl<T> Canvas<T>
where
    T: Renderer,
{
    // Paths

    /// Returns true if the specified point (x,y) is in the provided path, and false otherwise.
    pub fn contains_point(&self, path: &Path, x: f32, y: f32, fill_rule: FillRule) -> bool {
        let transform = self.state().transform;

        // The path cache saves a flattened and transformed version of the path.
        let path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);

        // Early out if path is outside the canvas bounds
        if path_cache.bounds.maxx < 0.0
            || path_cache.bounds.minx > self.width() as f32
            || path_cache.bounds.maxy < 0.0
            || path_cache.bounds.miny > self.height() as f32
        {
            return false;
        }

        path_cache.contains_point(x, y, fill_rule)
    }

    /// Return the bounding box for a Path
    pub fn path_bbox(&self, path: &Path) -> Bounds {
        let transform = self.state().transform;

        // The path cache saves a flattened and transformed version of the path.
        let path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);

        path_cache.bounds
    }

    /// Fills the provided Path with the specified Paint.
    pub fn fill_path(&mut self, path: &Path, paint: &Paint) {
        self.fill_path_internal(
            path,
            None,
            &paint.flavor,
            paint.shape_anti_alias,
            paint.fill_rule,
        );
    }

    /// Fills `path` with its points mapped through `path_transform` and then
    /// through the current transform. The paint's coordinates are mapped
    /// through the current transform only. `render_direct()` passes the
    /// transform that places a glyph's outline in its run.
    pub(super) fn fill_path_internal(
        &mut self,
        path: &Path,
        path_transform: Option<&Transform2D>,
        paint_flavor: &PaintFlavor,
        anti_alias: bool,
        fill_rule: FillRule,
    ) {
        self.reconcile_current_clip_plane();
        let mut paint_flavor = paint_flavor.clone();
        let paint_transform = self.state().transform;
        let transform = path_transform.map_or(paint_transform, |t| *t * paint_transform);

        let canvas_width = self.width();
        let canvas_height = self.height();

        // Draw the drop shadow (if any) under the fill. The closure re-enters
        // fill_path_internal with the *real* paint so render_shadow can build the
        // shadow from the source's true per-pixel alpha; render_shadow temporarily
        // disables shadows in the state so this does not recurse. This runs in its
        // own scope so the path cache's RefMut borrow is released before the path
        // is cloned (cloning a Path while its cache is borrowed would panic).
        if self.shadow_enabled() {
            let bounds = {
                let cache = path.cache(&transform, self.tess_tol, self.dist_tol);
                cache.bounds
            };
            // Only skip when even the offset+blurred shadow cannot reach the
            // target; an off-screen shape may still cast an on-screen shadow.
            if self.shadow_could_be_visible(bounds) {
                let path = path.clone();
                let shadow_flavor = paint_flavor.clone();
                self.render_shadow(bounds, move |canvas| {
                    canvas.fill_path_internal(
                        &path,
                        path_transform,
                        &shadow_flavor,
                        anti_alias,
                        fill_rule,
                    );
                });
            }
        }

        // The path cache saves a flattened and transformed version of the path.
        let bounds = path.cache(&transform, self.tess_tol, self.dist_tol).bounds;

        // Early out if path is outside the canvas bounds
        if bounds.maxx < 0.0
            || bounds.minx > canvas_width as f32
            || bounds.maxy < 0.0
            || bounds.miny > canvas_height as f32
        {
            return;
        }

        // Apply global alpha
        paint_flavor.mul_alpha(self.state().alpha);

        // Coverage masks integrate device-space edges and corners. Legacy
        // drawing uses them for thin fills. Operations that affect pixels
        // outside the geometry cannot draw the mask's entire quad.
        if anti_alias && self.state().composite_operation.takes_coverage() {
            let mut path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);
            if let Some(clips) = self.device_outline_clips(bounds)
                && self.fill_clipped_device_outline(
                    &mut path_cache,
                    &clips,
                    &paint_transform,
                    &paint_flavor,
                    fill_rule,
                    false,
                )
            {
                return;
            }
            if self.fill_masks.enabled()
                && !(self.device_pixel_coverage && path_cache.is_upright_rect())
            {
                let area = (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny);
                // A compound shape has one fill. Accumulating the opacity
                // of its fringes independently produces different colors
                // when the same geometry is painted into a coverage mask.
                let compound = path_transform.is_none() && path_cache.contours.len() > 1;
                let resolve_winding = compound
                    || self.device_pixel_coverage
                        && (path_cache.contours.len() > 1
                            || !path_cache.mean_width(fill_rule).convex);
                let drawn = if area <= THIN_FILL_SPAN {
                    (self.device_pixel_coverage
                        || compound
                        || clip::is_thin(path_cache.mean_width(fill_rule)))
                        && self.fill_through_mask(
                            path,
                            &mut path_cache,
                            &transform,
                            &paint_transform,
                            &paint_flavor,
                            fill_rule,
                            resolve_winding,
                            None,
                        )
                } else if self.device_pixel_coverage {
                    let clip =
                        self.draw_clip(|| bounds, Some((&path_cache, self.coverage_fringe())));
                    self.fill_through_tiled_masks(
                        &mut path_cache,
                        &paint_transform,
                        &paint_flavor,
                        fill_rule,
                        resolve_winding,
                        Some(&clip),
                    )
                } else {
                    false
                };
                if drawn {
                    return;
                }
            }
        }

        let mut shared = None;
        let (clip, path_cache, fringe_width) =
            self.fill_outline(path, &transform, anti_alias, fill_rule, &mut shared);

        // The outline already includes any shared edge with a rectangular
        // clip. Mask its actual rectangle so corner coverage is the area of
        // the rectangle in the pixel, including when both edges are partial.
        if self.device_pixel_coverage
            && fringe_width > 0.0
            && self.fill_masks.enabled()
            && self.state().composite_operation.takes_coverage()
            && path_cache.is_upright_rect()
        {
            let b = path_cache.bounds;
            let (width, height) = (b.maxx - b.minx, b.maxy - b.miny);
            let partial_x = b.minx.fract() != 0.0 || b.maxx.fract() != 0.0;
            let partial_y = b.miny.fract() != 0.0 || b.maxy.fract() != 0.0;
            if width * height <= THIN_FILL_SPAN
                && (width.min(height) < ANTIALIAS_FRINGE || partial_x && partial_y)
            {
                let mut rect = Path::new();
                rect.rect(b.minx, b.miny, width, height);
                let device = Transform2D::identity();
                let mut cache = rect.cache(&device, self.tess_tol, self.dist_tol);
                if self.fill_through_mask(
                    &rect,
                    &mut cache,
                    &device,
                    &paint_transform,
                    &paint_flavor,
                    fill_rule,
                    false,
                    Some(&clip),
                ) {
                    return;
                }
            }
        }

        // Detect if this path fill is in fact just an unclipped image copy.
        if let (Some(path_rect), Some(scissor_rect), true, true) = (
            path_cache.path_fill_is_rect(),
            clip.scissor
                .as_rect(canvas_width as f32, canvas_height as f32),
            paint_flavor.is_straight_tinted_image(anti_alias),
            // The unclipped blit bypasses the stencil clip plane and the
            // clip shape (the #292 rounded-scissor precedent): route clipped
            // blits through the normal masked path.
            !self.clip_active() && clip.shape.is_none() && clip.mask.is_none(),
        ) {
            // Device-space scissors can be translation-only at any scale. A
            // cropped blit drops the fractional edge that the shader would
            // blend. Keep pixel-center clipping for the legacy 1x painter.
            let legacy_pixel_center_clip =
                !self.device_pixel_coverage && self.device_px_ratio <= 1.0;
            let aligned = [
                scissor_rect.x,
                scissor_rect.y,
                scissor_rect.x + scissor_rect.w,
                scissor_rect.y + scissor_rect.h,
            ]
            .into_iter()
            .all(|edge| edge.fract() == 0.0);
            if legacy_pixel_center_clip || aligned {
                if let Some(intersection) = path_rect.intersection(&scissor_rect) {
                    self.render_unclipped_image_blit(
                        &intersection,
                        &paint_transform,
                        &paint_flavor,
                    );
                }
                return;
            }
        }

        self.emit_path_fill(
            &path_cache,
            &paint_transform,
            &paint_flavor,
            fill_rule,
            &clip,
            fringe_width,
        );
    }

    pub(super) fn emit_path_fill(
        &mut self,
        path_cache: &PathCache,
        paint_transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        fill_rule: FillRule,
        clip: &DrawClip,
        fringe_width: f32,
    ) {
        // GPU uniforms
        let flavor = if path_cache.is_convex() {
            let params = Params::new(
                &self.images,
                paint_transform,
                paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                self.coverage_fringe(),
                self.coverage_fringe(),
                -1.0,
            )
            .with_clip(clip);

            CommandType::ConvexFill { params }
        } else {
            let stencil_params = Params::stencil().with_hard_clip_mask(clip);

            let fill_params = Params::new(
                &self.images,
                paint_transform,
                paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                self.coverage_fringe(),
                self.coverage_fringe(),
                -1.0,
            )
            .with_clip(clip);

            CommandType::ConcaveFill {
                stencil_params,
                fill_params,
            }
        };

        // GPU command
        let mut cmd = Command::new(flavor);
        cmd.fill_rule = fill_rule;
        cmd.composite_operation = self.state().composite_operation;

        if let PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(*id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        self.push_fill(&mut cmd, path_cache, fringe_width);
        self.append_cmd(cmd);
    }

    /// Expands a fill of `path` under `transform` into its fans and fringes.
    /// Returns what clips the fill, the expanded outline and the fringe's width.
    /// The outline is the path, or the rect it shares with the clip, kept in `shared`.
    pub(super) fn fill_outline<'a>(
        &mut self,
        path: &'a Path,
        transform: &Transform2D,
        anti_alias: bool,
        fill_rule: FillRule,
        shared: &'a mut Option<Path>,
    ) -> (DrawClip, RefMut<'a, PathCache>, f32) {
        let mut path_cache = path.cache(transform, self.tess_tol, self.dist_tol);
        let (clip, rect) = self.fill_clip(
            || path_cache.bounds,
            Some((&path_cache, 0.0)),
            anti_alias.then_some((path, transform)),
        );
        // An upright rect under an upright clip shape is filled as the rect
        // the two share, or as the shape it covers: an edge they have in
        // common is antialiased once, by the rect's fringe or by the shape.
        let (rect, fringed) = match rect {
            Some(RectFill::Shared(rect)) => (Some(rect), anti_alias),
            Some(RectFill::Covered(rect)) => (Some(rect), false),
            None => (None, anti_alias),
        };
        if let Some(rect) = rect {
            drop(path_cache);
            path_cache =
                shared
                    .insert(rect.path())
                    .cache(&rect.frame, self.tess_tol, self.dist_tol);
        }

        // Every covered pixel of grid-aligned rectangles has full
        // coverage. Fringes of a compound path can overlap its stencil
        // edges at a one-pixel corner, even though no pixel is partial.
        let pixel_aligned = fringed
            && path_cache.pixel_aligned_rectangles()
            && !path.verbs().any(|verb| matches!(verb, Verb::BezierTo(..)));
        let fringe_width = if fringed && !pixel_aligned {
            self.coverage_fringe()
        } else {
            0.0
        };
        path_cache.expand_fill(fringe_width, LineJoin::Miter, 2.4, fill_rule);
        (clip, path_cache, fringe_width)
    }

    /// Pushes the vertices of `path_cache`'s fill, expanded with a fringe of
    /// `fringe_width`, as `cmd`'s drawables, and for a concave fill the
    /// quad covering it.
    pub(super) fn push_fill(
        &mut self,
        cmd: &mut Command,
        path_cache: &PathCache,
        fringe_width: f32,
    ) {
        // All verts from all shapes are kept in a single buffer here in the canvas.
        // Drawable struct is used to describe the range of vertices each draw call will operate on
        let mut offset = self.verts.len();

        cmd.drawables.reserve(path_cache.contours.len());
        for contour in &path_cache.contours {
            let mut drawable = Drawable::default();

            // Fill commands can have both fill and stroke vertices. Fill vertices are used to fill
            // the body of the shape while stroke vertices are used to prodice antialiased edges

            if let Some((&hub, rim)) = contour.fill.split_first() {
                // A driver may split a fan longer than MAX_FAN about the wrong vertex (Mesa's
                // vc4 does), so a longer one goes as several about the same first vertex.
                let mut rim = rim;
                while rim.len() >= MAX_FAN {
                    cmd.drawables.push(Drawable {
                        fill_verts: Some((offset, MAX_FAN)),
                        ..Drawable::default()
                    });
                    self.verts.push(hub);
                    self.verts.extend_from_slice(&rim[..MAX_FAN - 1]);
                    offset += MAX_FAN;
                    // The next fan starts at this one's last vertex.
                    rim = &rim[MAX_FAN - 2..];
                }
                drawable.fill_verts = Some((offset, 1 + rim.len()));
                self.verts.push(hub);
                self.verts.extend_from_slice(rim);
                offset += 1 + rim.len();
            }

            if !contour.stroke.is_empty() {
                drawable.stroke_verts = Some((offset, contour.stroke.len()));
                self.verts.extend_from_slice(&contour.stroke);
                offset += contour.stroke.len();
            }

            cmd.drawables.push(drawable);
        }

        if !path_cache.is_convex() {
            // Concave shapes are first filled by writing to a stencil buffer and then drawing a quad
            // over the shape area with stencil test enabled to produce the final fill. These are
            // the verts needed for the covering quad
            self.verts.push(Vertex::new(
                path_cache.bounds.maxx + fringe_width,
                path_cache.bounds.maxy + fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.maxx + fringe_width,
                path_cache.bounds.miny - fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.minx - fringe_width,
                path_cache.bounds.maxy + fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.minx - fringe_width,
                path_cache.bounds.miny,
                0.5,
                1.0,
            ));

            cmd.triangles_verts = Some((offset, 4));
        }
    }

    /// Strokes the provided Path with the specified Paint.
    pub fn stroke_path(&mut self, path: &Path, paint: &Paint) {
        self.stroke_path_internal(
            path,
            None,
            &paint.flavor,
            paint.shape_anti_alias,
            &paint.stroke,
        );
    }

    /// Strokes `path` with its points mapped through `path_transform` and then
    /// through the current transform. The paint's coordinates are mapped
    /// through the current transform only, as in
    /// [`fill_path_internal`](Self::fill_path_internal). The line width
    /// and the dash lengths of `stroke` are in the path's own coordinates, so
    /// both transforms scale them.
    pub(super) fn stroke_path_internal(
        &mut self,
        path: &Path,
        path_transform: Option<&Transform2D>,
        paint_flavor: &PaintFlavor,
        anti_alias: bool,
        stroke: &StrokeSettings,
    ) {
        self.reconcile_current_clip_plane();
        let mut paint_flavor = paint_flavor.clone();
        let paint_transform = self.state().transform;
        let transform = path_transform.map_or(paint_transform, |t| *t * paint_transform);
        let fringe_width = if anti_alias {
            ANTIALIAS_FRINGE
        } else {
            self.coverage_fringe()
        };

        if !stroke.line_dash.is_empty() {
            let dashed_path = path.dashed_with_tolerance(
                &stroke.line_dash,
                stroke.line_dash_offset,
                self.tess_tol,
            );
            if dashed_path.is_empty() {
                return;
            }

            let mut solid_stroke = stroke.clone();
            solid_stroke.line_dash.clear();
            solid_stroke.line_dash_offset = 0.0;
            self.stroke_path_internal(
                &dashed_path,
                path_transform,
                &paint_flavor,
                anti_alias,
                &solid_stroke,
            );
            return;
        }

        // Draw the drop shadow (if any) under the stroke. The path-cache bounds
        // only cover the centerline, so expand them by the device-space stroke
        // half-width before handing them to render_shadow. This runs in its own
        // scope so the cache's RefMut borrow is released before the path is cloned
        // (cloning a Path while its cache is borrowed would panic). render_shadow
        // disables shadows in the state, so re-entering stroke does not recurse.
        if self.shadow_enabled() {
            let centerline = {
                let cache = path.stroke_cache(&transform, self.tess_tol, self.dist_tol);
                cache.bounds
            };
            let half = (stroke.line_width * transform.average_scale()).max(fringe_width) * 0.5;
            let mut bounds = centerline;
            bounds.minx -= half;
            bounds.miny -= half;
            bounds.maxx += half;
            bounds.maxy += half;
            // Skip only when even the offset+blurred shadow cannot reach the
            // render target. The offset and blur spread can pull a shadow back
            // on-screen for a shape whose own bounds are off-screen, so we must
            // not cull on the shape's bounds alone.
            if self.shadow_could_be_visible(bounds) {
                let path = path.clone();
                let stroke = stroke.clone();
                let shadow_flavor = paint_flavor.clone();
                self.render_shadow(bounds, move |canvas| {
                    canvas.stroke_path_internal(
                        &path,
                        path_transform,
                        &shadow_flavor,
                        anti_alias,
                        &stroke,
                    );
                });
            }
        }

        // The path cache saves a flattened and transformed version of the path.
        let mut path_cache = path.stroke_cache(&transform, self.tess_tol, self.dist_tol);
        let mut line_width = (stroke.line_width * transform.average_scale()).max(0.0);
        let reach = if self.device_pixel_coverage {
            stroke.reach(line_width.max(fringe_width)) + fringe_width
        } else {
            0.0
        };

        // The centerline can be outside the target while a cap or join
        // still reaches it.
        if path_cache.bounds.maxx + reach < 0.0
            || path_cache.bounds.minx - reach > self.width() as f32
            || path_cache.bounds.maxy + reach < 0.0
            || path_cache.bounds.miny - reach > self.height() as f32
        {
            return;
        }

        // Compound strokes share fringe pixels. Resolve their union for
        // small paths so a translucent edge is blended only once, whether
        // painted directly or into a reusable mask.
        let bounds = path_cache.bounds;
        let compound = path_transform.is_none()
            && stroke.stencil_strokes
            && path_cache.contours.len() > 1
            && (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny) <= THIN_FILL_SPAN
            && self.fill_masks.enabled();
        if (self.device_pixel_coverage || compound)
            && anti_alias
            && self.state().composite_operation.takes_coverage()
        {
            let centerline = path_cache.bounds;
            let reach = stroke.reach(line_width);
            let clips = self.device_outline_clips(Bounds {
                minx: centerline.minx - reach,
                miny: centerline.miny - reach,
                maxx: centerline.maxx + reach,
                maxy: centerline.maxy + reach,
            });
            let mask_stroke = line_width < fringe_width || compound;
            let outline = path_cache
                .flat_stroke_outline(
                    line_width,
                    [stroke.line_cap_start, stroke.line_cap_end],
                    stroke.stencil_strokes,
                    clips.is_some(),
                )
                .map(|(outline, mask)| (outline, mask || compound, false))
                .or_else(|| {
                    if clips.is_none() && !(mask_stroke && self.fill_masks.enabled()) {
                        return None;
                    }
                    let outline = path_cache.stroke_triangles(
                        line_width,
                        stroke,
                        self.tess_tol * clip::MASK_TESSELLATION,
                    )?;
                    Some((outline, mask_stroke, true))
                });
            if let Some((outline, needs_mask, union)) = outline
                && (clips.is_some() || self.fill_masks.enabled())
            {
                let device = Transform2D::identity();
                let mut cache = outline.cache(&device, self.tess_tol, self.dist_tol);
                let bounds = cache.bounds;
                let rule = FillRule::NonZero;
                let mut mask_paint = paint_flavor.clone();
                mask_paint.mul_alpha(self.state().alpha);
                // The miter limit only bounds how far a join could reach.
                // Keep the normal coverage if the expanded stroke fits.
                if let Some(clips) = &clips
                    && clips.cuts_bounds(bounds, self.coverage_fringe())
                    && self.fill_clipped_device_outline(
                        &mut cache,
                        clips,
                        &paint_transform,
                        &mask_paint,
                        rule,
                        union,
                    )
                {
                    return;
                }
                if needs_mask && self.fill_masks.enabled() {
                    let area = (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny);
                    let drawn = if area <= THIN_FILL_SPAN {
                        self.fill_through_mask(
                            &outline,
                            &mut cache,
                            &device,
                            &paint_transform,
                            &mask_paint,
                            rule,
                            true,
                            None,
                        )
                    } else {
                        self.fill_through_tiled_masks(
                            &mut cache,
                            &paint_transform,
                            &mask_paint,
                            rule,
                            true,
                            None,
                        )
                    };
                    if drawn {
                        return;
                    }
                }
            }
        }

        if (anti_alias || !self.device_pixel_coverage) && line_width < fringe_width {
            // A stroke thinner than the fringe is drawn at fringe width with its
            // alpha scaled by the ratio, so it puts down the ink its area calls
            // for: a fringe-wide stroke integrates to one pixel per unit length,
            // so a w-pixel line carries w. That is the linear coverage Skia's
            // hairline path applies (SkDrawTreatAAStrokeAsHairline scales the
            // paint alpha by the device width); nanovg squared the ratio, which
            // left a 0.5 px line at a quarter of its coverage.
            let alpha = (line_width / fringe_width).clamp(0.0, 1.0);

            paint_flavor.mul_alpha(alpha);
            line_width = fringe_width;
        }

        paint_flavor.mul_alpha(self.state().alpha);

        let reach = stroke.reach(line_width);
        let clip = self.draw_clip(
            || Bounds {
                minx: path_cache.bounds.minx - reach,
                miny: path_cache.bounds.miny - reach,
                maxx: path_cache.bounds.maxx + reach,
                maxy: path_cache.bounds.maxy + reach,
            },
            Some((&path_cache, reach)),
        );

        // Calculate stroke vertices.
        // expand_stroke will fill path_cache.contours[].stroke with vertex data for the GPU
        path_cache.expand_stroke(
            line_width * 0.5,
            if anti_alias { fringe_width } else { 0.0 },
            stroke.line_cap_start,
            stroke.line_cap_end,
            stroke.line_join,
            stroke.miter_limit,
            self.tess_tol,
        );

        // Hard strokes use a constant coverage coordinate. Keep the shader
        // multiplier at least one without widening their geometry.
        let coverage_width = line_width.max(fringe_width);
        let params = Params::new(
            &self.images,
            &paint_transform,
            &paint_flavor,
            &GlyphTexture::default(),
            &clip.scissor,
            coverage_width,
            fringe_width,
            -1.0,
        )
        .with_clip(&clip);

        let flavor = if stroke.stencil_strokes {
            let params2 = Params::new(
                &self.images,
                &paint_transform,
                &paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                coverage_width,
                fringe_width,
                1.0 - 0.5 / 255.0,
            )
            .with_clip(&clip);

            CommandType::StencilStroke {
                params1: params,
                params2,
            }
        } else {
            CommandType::Stroke { params }
        };

        // GPU command
        let mut cmd = Command::new(flavor);
        cmd.composite_operation = self.state().composite_operation;

        if let PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        // All verts from all shapes are kept in a single buffer here in the canvas.
        // Drawable struct is used to describe the range of vertices each draw call will operate on
        let mut offset = self.verts.len();

        cmd.drawables.reserve_exact(path_cache.contours.len());
        for contour in &path_cache.contours {
            let mut drawable = Drawable::default();

            if !contour.stroke.is_empty() {
                drawable.stroke_verts = Some((offset, contour.stroke.len()));
                self.verts.extend_from_slice(&contour.stroke);
                offset += contour.stroke.len();
            }

            cmd.drawables.push(drawable);
        }

        self.append_cmd(cmd);
    }
}
