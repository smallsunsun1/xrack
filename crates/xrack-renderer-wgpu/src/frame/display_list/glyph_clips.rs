//! Classify glyphs against clip bands and append their visible geometry.

use super::*;

impl ClippedGlyphBand {
    fn mask_edges(&self, scale: f32) -> Option<[f32; 4]> {
        let clip = self.clip.scaled(scale);
        let mut edges = [
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        ];
        let axis = match self.axis {
            Orientation::Horizontal => {
                edges[0] = clip.x;
                edges[2] = (self.clip.x + self.clip.width) * scale;
                0
            }
            Orientation::Vertical => {
                edges[1] = clip.y;
                edges[3] = (self.clip.y + self.clip.height) * scale;
                1
            }
        };
        // The other axis already contains the glyph samples. On this
        // axis a scissor ramps over 1/scale device pixels. Rounding the
        // edge is exact when every pixel center is outside that ramp.
        let full_coverage = 0.5 - 0.5 / scale;
        for edge in [axis, axis + 2] {
            let pixel_edge = edges[edge].round();
            if !((edges[edge] - pixel_edge).abs() <= full_coverage) {
                return None;
            }
            edges[edge] = pixel_edge;
        }
        Some(edges)
    }
}

impl GlyphBatch {
    fn clip_band(&mut self, clip: Rect, axis: Orientation, start: usize) {
        let matching = self.scissors.iter().position(|band| {
            band.axis == axis
                && match axis {
                    Orientation::Horizontal => {
                        band.clip.x == clip.x && band.clip.width == clip.width
                    }
                    Orientation::Vertical => {
                        band.clip.y == clip.y && band.clip.height == clip.height
                    }
                }
        });
        let band = if let Some(index) = matching {
            let band = &mut self.scissors[index];
            let bounds = crate::shadow::union(band.clip, clip);
            match axis {
                Orientation::Horizontal => {
                    band.clip.y = bounds.y;
                    band.clip.height = bounds.height;
                }
                Orientation::Vertical => {
                    band.clip.x = bounds.x;
                    band.clip.width = bounds.width;
                }
            }
            band
        } else {
            let index = self.scissors.len();
            self.scissors.push(ClippedGlyphBand {
                axis,
                clip,
                positions: Vec::new(),
                runs: 0,
            });
            &mut self.scissors[index]
        };
        band.positions.extend(self.positions.drain(start..));
        band.runs += 1;
    }
}

impl LineGlyphBatch {
    pub(super) fn push(
        &mut self,
        text: &crate::TextSystem,
        font: FontId,
        glyph: PositionedGlyph,
    ) -> bool {
        if self.font.is_some_and(|previous| previous != font) {
            return false;
        }
        self.font = Some(font);
        if !self.offscreen.as_mut().is_some_and(|offscreen| {
            offscreen.classify(text, font, &glyph) == GlyphVisibility::RepeatedOffscreen
        }) {
            self.positions.push(glyph);
        }
        true
    }

    pub(super) fn accept_line(&mut self, top: f32, height: f32, scale: f32) -> bool {
        // The atlas may submit color and alpha glyphs separately.
        if top < self.bottom {
            return false;
        }
        self.bottom = top + height + 1.0 / scale;
        true
    }
}

impl OffscreenGlyphs {
    pub(super) fn classify(
        &mut self,
        text: &crate::TextSystem,
        font: FontId,
        glyph: &PositionedGlyph,
    ) -> GlyphVisibility {
        // A quick rejection avoids looking up outlines for visible lines.
        // Actual culling always checks the padded atlas bounds.
        let y = (glyph.y * self.scale).round();
        let target_y = y + self.translation_y;
        // Leave very large coordinates to the atlas, where separate additions
        // can round by more than our one-pixel safety margin.
        if (0.0..=self.height).contains(&target_y)
            || !target_y.is_finite()
            || y.abs().max(self.translation_y.abs()) > 1_048_576.0
        {
            return GlyphVisibility::PossiblyVisible;
        }
        let slot = &mut self.entries[usize::from(glyph.glyph_id) % self.entries.len()];
        if slot.is_none_or(|entry| entry.font != font || entry.id != glyph.glyph_id) {
            let outline = text.outline_glyph(font, glyph.glyph_id);
            *slot = Some(OffscreenGlyph {
                font,
                id: glyph.glyph_id,
                vertical_edges: outline
                    .and_then(|outline| outline.atlas_extents(self.size_range))
                    .map(|extents| {
                        let [_, top, _, bottom] = extents.padded_edges();
                        [top, bottom]
                    }),
                empty: outline.is_some_and(|outline| outline.bounds.is_none()),
                emitted_phases: 0,
            });
        }
        let Some(entry) = slot.as_mut() else {
            return GlyphVisibility::PossiblyVisible;
        };
        if !entry.empty
            && !entry.vertical_edges.is_some_and(|[top, bottom]| {
                y + bottom + self.translation_y < -1.0
                    || y + top + self.translation_y > self.height + 1.0
            })
        {
            return GlyphVisibility::PossiblyVisible;
        }
        // Retain the first offscreen occurrence of an unseen atlas key. Its
        // tile allocation can affect the sampling of visible glyphs.
        let phase = crate::glyph_masks::subpixel_phase((glyph.x * self.scale).fract());
        let mask = 1 << (phase + 10);
        if entry.emitted_phases & mask != 0 {
            return GlyphVisibility::RepeatedOffscreen;
        }
        entry.emitted_phases |= mask;
        GlyphVisibility::FirstOffscreen
    }
}

impl GlyphClip {
    pub(super) fn project(logical: Rect, transform: CanvasTransform) -> Option<Self> {
        if logical.width <= 0.0 || logical.height <= 0.0 {
            return None;
        }
        // Clipped text batching has already checked for a positive uniform scale.
        let start = transform.map_point(Point {
            x: logical.x,
            y: logical.y,
        });
        let end = transform.map_point(Point {
            x: logical.x + logical.width,
            y: logical.y + logical.height,
        });
        let edges = [start.x, start.y, end.x, end.y];
        if !edges.into_iter().all(f32::is_finite) {
            return None;
        }
        let pixels = if transform.is_identity() {
            logical
        } else {
            Rect::new(start.x, start.y, end.x - start.x, end.y - start.y)
        };
        (pixels.width.is_finite()
            && pixels.height.is_finite()
            && pixels.width > 0.0
            && pixels.height > 0.0)
            .then(|| Self {
                logical,
                pixels,
                aligned: edges.into_iter().all(|edge| edge.fract() == 0.0),
            })
    }
}

impl Renderer {
    pub(super) fn draw_clipped_text_batch<'a>(
        &mut self,
        first: Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
        dpi: f32,
        crop_glyphs: bool,
    ) -> Result<(), String> {
        let Primitive::Text {
            origin,
            text,
            paint,
            cell_clip: Some(clip),
            cell_fonts,
        } = first
        else {
            return self.draw_primitive(first);
        };
        let Some([scale, sy]) = transform.axis_scales() else {
            return self.draw_primitive(first);
        };
        let atlas_scale = (scale * 16.0 + 0.5).trunc() / 16.0;
        if cfg!(any(target_os = "android", target_os = "ios"))
            || scale != sy
            || scale < 1.0 / 16.0
            || dpi < 1.0
            || paint.font_size() * atlas_scale > 90.0
            || !paint.text_decoration().is_none()
            || !matches!(rest.peek(), Some(Primitive::Text { paint: next, cell_clip: Some(_), .. }) if std::ptr::eq(paint, *next))
        {
            return self.draw_primitive(first);
        }
        let Some(clip) = GlyphClip::project(clip, transform) else {
            return self.draw_primitive(first);
        };
        let measurement_paint = OnceCell::new();
        let cell = (crate::has_device_scale(transform, dpi)
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.letter_spacing() == 0.0)
            .then(|| CellGlyphContext {
                scale: crate::cell_glyphs::measurement_scale(dpi),
                fonts: self.text.registered_font_counts(),
                cell_fonts: cell_fonts.filter(|_| self.cell_shaping_scale(transform).is_some()),
                measurement_paint: &measurement_paint,
            })
            .filter(|cell| cell.scale.is_finite() && cell.scale > 0.0);
        let shared_scissor = crate::has_device_scale(transform, dpi);
        let line = ClippedGlyphLine {
            origin,
            text,
            clip,
            cell,
            label: None,
            shared_scissor,
        };
        if crop_glyphs
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && self.can_cache_on_main_canvas()
            && self.draw_clipped_masks(&line, paint, transform, scale, rest)?
        {
            return Ok(());
        }
        let mut batch = GlyphBatch::default();
        if !self.append_clipped_glyphs(line, paint, transform, atlas_scale, dpi, &mut batch) {
            return self.draw_primitive(first);
        }
        let mut count = 1;
        let mut deferred = Vec::new();
        let mut deferred_clips = PaintRegions::default();
        let fringe = edge_reach(dpi);
        while let Some(Primitive::Text {
            origin,
            text,
            paint: next_paint,
            cell_clip: Some(clip),
            ..
        }) = rest.peek()
        {
            if !std::ptr::eq(paint, *next_paint) {
                break;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                break;
            };
            let bounds = (!deferred.is_empty()).then(|| sampled_bounds(clip.pixels, fringe));
            if !bounds.is_some_and(|bounds| deferred_clips.overlaps(bounds))
                && self.append_clipped_glyphs(
                    ClippedGlyphLine {
                        origin: *origin,
                        text,
                        clip,
                        cell,
                        label: None,
                        shared_scissor,
                    },
                    paint,
                    transform,
                    atlas_scale,
                    dpi,
                    &mut batch,
                )
            {
                rest.next();
                count += 1;
            } else {
                // A clipped run can keep its own scissor without splitting
                // the batch of later glyphs that cannot overlap it.
                if deferred.len() == 256 {
                    break;
                }
                deferred_clips.add(bounds.unwrap_or_else(|| sampled_bounds(clip.pixels, fringe)));
                deferred.extend(rest.next());
            }
        }
        if count == 1 && (!batch.positions.is_empty() || !batch.scissors.is_empty()) {
            self.draw_primitive(first)?;
        } else if count > 1 {
            self.draw_positioned_batch(batch, paint, count, None)?;
        }
        for item in deferred {
            self.draw_primitive(item)?;
        }
        Ok(())
    }

    fn draw_clipped_masks<'a>(
        &mut self,
        first: &ClippedGlyphLine<'_>,
        paint: &Paint,
        transform: CanvasTransform,
        scale: f32,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
    ) -> Result<bool, String> {
        let Some(cell) = first.cell else {
            return Ok(false);
        };
        let portable_cell = cell.cell_fonts.is_some();
        let Some(mut masks) = self.glyph_masks.clipped_batch(paint, scale, portable_cell) else {
            return Ok(false);
        };
        let text_system = &self.text;
        let mut regions = PaintRegions::default();
        let mut cropped = 0;
        let mut append = |origin: Point, text: &str, clip: GlyphClip| {
            // A pixel-aligned clip can be applied to the quad without
            // changing the coverage of any sample the original scissor kept.
            if !clip.aligned || text.len() > 128 || regions.overlaps(clip.pixels) {
                return false;
            }
            let start = masks.quads.len();
            let bounds = clip.pixels;
            let edges = [
                bounds.x,
                bounds.y,
                bounds.x + bounds.width,
                bounds.y + bounds.height,
            ];
            masks.clipped = false;
            if !Self::visit_cell_glyphs(text_system, text, origin, paint, cell, |font, id, x, y| {
                masks.append(font, id, [x, y], edges, text_system)
            }) {
                masks.quads.truncate(start);
                return false;
            }
            cropped += u64::from(masks.clipped);
            if masks.quads.len() != start {
                regions.add(clip.pixels);
            }
            true
        };
        if !append(first.origin, first.text, first.clip) {
            return Ok(false);
        }
        let mut count = 1;
        while let Some(Primitive::Text {
            origin,
            text,
            paint: next_paint,
            cell_clip: Some(clip),
            ..
        }) = rest.peek()
        {
            if !std::ptr::eq(paint, *next_paint)
                || !GlyphClip::project(*clip, transform)
                    .is_some_and(|clip| append(*origin, text, clip))
            {
                break;
            }
            rest.next();
            count += 1;
        }
        let (image, quads) = masks.finish();
        if !quads.is_empty() {
            if self.glyph_masks.can_prepare_during_paint(portable_cell)
                && self.glyph_masks.has_pending()
                && !self.glyph_masks.prepare(&mut self.canvas)
            {
                return Err("failed to rasterize table glyph masks".into());
            }
            crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, paint);
            if count > 1 {
                xrack_runtime::update_profile::glyph_batch();
                self.display_batch_stats.glyph_batches += 1;
                self.display_batch_stats.text_runs += count;
                self.display_batch_stats.clipped_text_runs += cropped;
            }
        }
        Ok(true)
    }

    fn visit_cell_glyphs(
        text_system: &crate::TextSystem,
        text: &str,
        origin: Point,
        paint: &Paint,
        cell: CellGlyphContext<'_>,
        visit: impl FnMut(FontId, u16, f32, f32) -> bool,
    ) -> bool {
        let settings = crate::cell_glyphs::Settings {
            font_size: paint.font_size().to_bits(),
            measurement_scale: cell.scale.to_bits(),
            fonts: cell.fonts,
            cell_fonts: cell.cell_fonts.copied(),
        };
        text_system.cell_glyphs.borrow_mut().visit(
            text,
            settings,
            [origin.x, origin.y],
            || {
                // Measure at the origin in shaping units. Placement can
                // share this cache across both scroll axes.
                let paint = cell
                    .measurement_paint
                    .get_or_init(|| paint.clone().with_font_size(paint.font_size() * cell.scale));
                text_system.measure_cell(text, paint, cell.cell_fonts)
            },
            visit,
        )
    }

    pub(super) fn draw_positioned_batch(
        &mut self,
        mut batch: GlyphBatch,
        paint: &Paint,
        runs: u64,
        viewport_scale: Option<f32>,
    ) -> Result<(), String> {
        let Some(font) = batch.font else {
            return Ok(());
        };
        let clipped_runs = batch.scissors.iter().map(|band| band.runs).sum::<u64>();
        self.draw_glyph_positions(font, batch.positions, paint, runs - clipped_runs, false)?;
        let mask_scale = viewport_scale.filter(|&scale| {
            matches!(scale, 1.0 | 2.0 | 4.0)
                && crate::has_device_scale(canvas_transform(&self.canvas), scale)
        });
        if let Some(scale) = mask_scale {
            self.draw_pixel_clipped_label_bands(font, &mut batch.scissors, paint, scale)?;
        }
        // Accepted cells occupy disjoint pixel regions. Only the axis on
        // which each run already fits can be widened to span other cells.
        for band in batch.scissors {
            let clip = band.clip;
            self.canvas.save();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            // A fallback draw warms the stock atlas. The next frame can
            // batch its masks even when this band contains few glyphs.
            let cache_short_run = mask_scale.is_some_and(|scale| band.mask_edges(scale).is_some());
            let result =
                self.draw_glyph_positions(font, band.positions, paint, band.runs, cache_short_run);
            self.canvas.restore();
            result?;
            if band.runs > 1 {
                self.display_batch_stats.clipped_text_runs += band.runs;
            }
        }
        Ok(())
    }

    fn draw_pixel_clipped_label_bands(
        &mut self,
        font: FontId,
        bands: &mut Vec<ClippedGlyphBand>,
        paint: &Paint,
        scale: f32,
    ) -> Result<(), String> {
        if bands.len() < 2 {
            return Ok(());
        }
        let Some(mut masks) = self.glyph_masks.clipped_batch(paint, scale, false) else {
            return Ok(());
        };
        let mut runs = 0;
        bands.retain(|band| {
            let Some(edges) = band.mask_edges(scale) else {
                return true;
            };
            let start = masks.quads.len();
            if !band.positions.iter().all(|glyph| {
                masks.append(font, glyph.glyph_id, [glyph.x, glyph.y], edges, &self.text)
            }) {
                masks.quads.truncate(start);
                return true;
            }
            runs += band.runs;
            false
        });
        let (image, quads) = masks.finish();
        if quads.is_empty() {
            return Ok(());
        }
        if self.glyph_masks.can_prepare_during_paint(false)
            && self.glyph_masks.has_pending()
            && !self.glyph_masks.prepare(&mut self.canvas)
        {
            return Err("failed to rasterize label glyph masks".into());
        }
        crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, paint);
        if runs > 1 {
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
            self.display_batch_stats.clipped_text_runs += runs;
        }
        Ok(())
    }

    fn draw_glyph_positions(
        &mut self,
        font: FontId,
        positions: Vec<PositionedGlyph>,
        paint: &Paint,
        runs: u64,
        cache_short_run: bool,
    ) -> Result<(), String> {
        if positions.is_empty() {
            return Ok(());
        }
        let transform = canvas_transform(&self.canvas);
        let masks = if self.can_cache_on_main_canvas()
            && let Some([scale, sy]) = transform.axis_scales()
            && scale == sy
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && transform.translation() == [0.0, 0.0]
        {
            self.glyph_masks.draw(
                &mut self.canvas,
                &self.text,
                crate::glyph_masks::MaskRun {
                    font,
                    positions: &positions,
                    paint,
                    scale,
                    cache_short_run,
                },
            )
        } else {
            false
        };
        if !masks {
            self.canvas
                .fill_glyph_run(font, &[], positions, paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        if runs > 1 {
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
        }
        Ok(())
    }

    pub(super) fn append_clipped_glyphs(
        &self,
        line: ClippedGlyphLine<'_>,
        paint: &Paint,
        transform: CanvasTransform,
        atlas_scale: f32,
        dpi: f32,
        batch: &mut GlyphBatch,
    ) -> bool {
        let GlyphClip {
            logical,
            pixels: clip,
            aligned,
        } = line.clip;
        // At fractional edges the scissor can attenuate samples. Require
        // every sample covered by the padded quads to lie in its interior.
        let interior = if aligned {
            clip
        } else {
            clip.inset(edge_reach(dpi))
        };
        let coverage = if line.shared_scissor && !aligned {
            sampled_bounds(clip, edge_reach(dpi))
        } else {
            clip
        };
        if batch.clips.overlaps(coverage) {
            return false;
        }
        let [tx, ty] = transform.translation();
        let residual = transform.coefficients()[0] / atlas_scale;
        let size_range = crate::text::atlas_size_range(paint.font_size(), atlas_scale);
        let sample_inset = if !aligned && residual == 1.0 && tx.fract() == 0.0 && ty.fract() == 0.0
        {
            // Integer atlas quads only cover pixel centers half a pixel in.
            0.5
        } else {
            0.0
        };
        let mut font = batch.font;
        let start = batch.positions.len();
        let mut scissor_axis = None;
        let fits = (|| {
            let mut add_glyph = |font_id, glyph_id, glyph_x: f32, glyph_y: f32| {
                if font.is_some_and(|id| id != font_id) {
                    return false;
                }
                // The batch contains just one resolved font. Native glyphs
                // need the extra drawing done by TextSystem::fill_text.
                #[cfg(any(target_os = "android", target_os = "ios"))]
                if font.is_none() && self.text.needs_native_glyph_paint(font_id) {
                    return false;
                }
                let index = usize::from(glyph_id) % batch.glyph_extents.len();
                let entry = &mut batch.glyph_extents[index];
                let extents = if let Some(cached) = *entry
                    && cached.font == font_id
                    && cached.glyph == glyph_id
                {
                    cached.extents
                } else {
                    let Some(outline) = self.text.outline_glyph(font_id, glyph_id) else {
                        return false;
                    };
                    let extents = outline.atlas_extents(size_range);
                    *entry = Some(CachedGlyphExtents {
                        font: font_id,
                        glyph: glyph_id,
                        extents,
                    });
                    extents
                };
                let Some(extents) = extents else {
                    return true;
                };
                // Match the atlas's rounded bearings, integer glyph origins,
                // upward-rounded extents and one texel of padding on each side.
                let ox = (glyph_x * atlas_scale).trunc();
                let oy = (glyph_y * atlas_scale).round();
                let x = (ox + extents.min_bearing[0] - 1.0) * residual + tx;
                let y = (oy + extents.min_bearing[1] - 1.0) * residual + ty;
                let right = (ox + extents.max_bearing[0] + extents.size[0] + 1.0) * residual + tx;
                let bottom = (oy + extents.max_bearing[1] + extents.size[1] + 1.0) * residual + ty;
                let fits_x = x + sample_inset >= interior.x
                    && right - sample_inset <= interior.x + interior.width;
                let fits_y = y + sample_inset >= interior.y
                    && bottom - sample_inset <= interior.y + interior.height;
                if !fits_x || !fits_y {
                    // A glyph outside an integer scissor contributes no samples.
                    // Keep a device pixel of clearance for the scissor's fringe.
                    if aligned
                        && (right <= clip.x - 1.0
                            || bottom <= clip.y - 1.0
                            || x >= clip.x + clip.width + 1.0
                            || y >= clip.y + clip.height + 1.0)
                    {
                        return true;
                    }
                    if !line.shared_scissor {
                        return false;
                    }
                    let axis = match (fits_x, fits_y) {
                        (false, true) => Orientation::Horizontal,
                        (true, false) => Orientation::Vertical,
                        _ => return false,
                    };
                    if scissor_axis.is_some_and(|previous| previous != axis) {
                        return false;
                    }
                    scissor_axis = Some(axis);
                }
                font = Some(font_id);
                batch.positions.push(PositionedGlyph {
                    x: glyph_x,
                    y: glyph_y,
                    glyph_id,
                });
                true
            };
            if let Some(mut cell) = line.cell.filter(|_| line.text.len() <= 128) {
                cell.cell_fonts = cell.cell_fonts.filter(|_| line.clip.aligned);
                return Self::visit_cell_glyphs(
                    &self.text,
                    line.text,
                    line.origin,
                    paint,
                    cell,
                    add_glyph,
                );
            }
            if let Some(label) = line.label
                && line.shared_scissor
                && let Some(accepted) = label.visit_glyphs(
                    self.text.context(),
                    line.origin,
                    crate::cell_glyphs::measurement_scale(dpi),
                    &mut add_glyph,
                )
            {
                return accepted;
            }
            self.canvas
                .measure_text(line.origin.x, line.origin.y, line.text, paint)
                .is_ok_and(|metrics| {
                    metrics
                        .glyphs
                        .into_iter()
                        .filter(|glyph| !glyph.c.is_control())
                        .all(|glyph| add_glyph(glyph.font_id, glyph.glyph_id, glyph.x, glyph.y))
                })
        })();
        if fits {
            batch.font = font;
            if batch.positions.len() != start {
                batch.clips.add(coverage);
                if let Some(axis) = scissor_axis {
                    batch.clip_band(logical, axis, start);
                }
            }
        } else {
            batch.positions.truncate(start);
        }
        fits
    }

    pub(crate) fn display_label<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        theme: Palette,
        scale: f32,
    ) -> Option<Primitive<'a>> {
        self.display_label_at(node, layout, layout.bounds, layout.clip, theme, scale)
    }
}
