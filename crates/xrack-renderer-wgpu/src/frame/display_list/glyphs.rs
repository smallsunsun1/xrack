//! Build and submit positioned and Unicode glyph batches.

use super::*;

impl Renderer {
    pub(super) fn draw_glyph_batch(
        &mut self,
        lines: &[(Point, &str)],
        paint: &Paint,
        label: Option<LabelBatchContext<'_>>,
    ) -> Result<bool, String> {
        // Native mobile font fallbacks and decorators are emitted by the full
        // text painter. Only combine lines whose glyphs can use the same font.
        let transform = canvas_transform(&self.canvas);
        let Some([scale, scale_y]) = transform.axis_scales() else {
            return Ok(false);
        };
        if lines.len() < 2
            || cfg!(any(target_os = "android", target_os = "ios"))
            || !paint.text_decoration().is_none()
            || !scale.is_finite()
            || scale <= 0.0
            || scale_y != scale
            || paint.font_size() * scale > 90.0
        {
            return Ok(false);
        }
        let clipped = lines.len() >= 16
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && !self.using_capture_canvas()
            && !self.glyph_masks.defer_preparation;
        if lines.iter().any(|(_, text)| !text.is_ascii()) {
            if let Some(label) = label
                && clipped
                && paint.text_align() == xrack_painter::Align::Left
                && paint.letter_spacing() == 0.0
            {
                let visible_only = label.label.prefers_visible_glyphs();
                if label.reuse_unicode || visible_only {
                    return self.draw_unicode_label_batch(lines, paint, label, scale, visible_only);
                }
            }
            return Ok(false);
        }
        let new_batch = || LineGlyphBatch {
            font: None,
            positions: Vec::new(),
            bottom: f32::NEG_INFINITY,
            offscreen: clipped.then(|| OffscreenGlyphs {
                scale,
                translation_y: transform.translation()[1],
                height: self.canvas.height() as f32,
                size_range: crate::text::atlas_size_range(paint.font_size(), scale),
                entries: [None; 128],
            }),
        };
        let mut batch = new_batch();
        let mut reused = false;
        if let Some(label) = label
            && clipped
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.letter_spacing() == 0.0
            && lines
                .iter()
                .all(|(_, text)| text.bytes().all(|byte| (b' '..=b'~').contains(&byte)))
        {
            let measurement_scale = crate::cell_glyphs::measurement_scale(scale);
            let mut cache = self.text.label_glyphs.borrow_mut();
            cache.select(
                label.label.font,
                measurement_scale,
                label.placement.registered_fonts,
            );
            let word_paint = paint
                .clone()
                .with_font_size(paint.font_size() * measurement_scale);
            reused = lines.iter().all(|(origin, text)| {
                cache
                    .place(
                        self.text.context(),
                        &word_paint,
                        text,
                        *origin,
                        measurement_scale,
                        |font, glyph| batch.push(&self.text, font, glyph),
                    )
                    .is_some_and(|[top, height]| batch.accept_line(top, height, scale))
            });
            if !reused {
                batch = new_batch();
            }
        }
        if !reused {
            for (origin, text) in lines {
                let metrics = self
                    .canvas
                    .measure_text(origin.x, origin.y, text, paint)
                    .map_err(|error| format!("text shaping failed: {error}"))?;
                if !batch.accept_line(metrics.y, metrics.height(), scale) {
                    return Ok(false);
                }
                for glyph in metrics
                    .glyphs
                    .into_iter()
                    .filter(|glyph| !glyph.c.is_control())
                {
                    if !batch.push(
                        &self.text,
                        glyph.font_id,
                        PositionedGlyph {
                            x: glyph.x,
                            y: glyph.y,
                            glyph_id: glyph.glyph_id,
                        },
                    ) {
                        return Ok(false);
                    }
                }
            }
        }
        let Some(font) = batch.font else {
            return Ok(false);
        };
        if self
            .canvas
            .font_variation_axes(font)
            .map_or(true, |axes| !axes.is_empty())
        {
            return Ok(false);
        }
        let line_count = lines.len() as u64;
        if let Some(label) = label
            && reused
            && label.retain_positions
            && batch.positions.capacity() <= crate::label_glyphs::Cache::MAX_POSITIONED_GLYPHS
        {
            self.canvas
                .fill_glyph_run(font, &[], batch.positions.iter().cloned(), paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
            self.text.label_glyphs.borrow_mut().remember_positioned(
                label.label,
                label.placement,
                vec![crate::label_glyphs::FontRun {
                    font,
                    glyphs: 0..batch.positions.len(),
                }],
                batch.positions,
                line_count,
            );
        } else {
            self.canvas
                .fill_glyph_run(font, &[], batch.positions, paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        self.record_label_batch(line_count);
        Ok(true)
    }

    fn draw_unicode_label_batch(
        &mut self,
        lines: &[(Point, &str)],
        paint: &Paint,
        label: LabelBatchContext<'_>,
        scale: f32,
        visible_only: bool,
    ) -> Result<bool, String> {
        use crate::glyph_masks::{OutlineBatch, OutlineRuns};
        use crate::label_glyphs::{BatchScratch, FontRun, UnicodeLabel, UnicodePaint};

        // A batch can seed glyphs for the whole document before retention
        // keeps only the visible runs. Bound this staging area independently
        // of the smaller cache for recurring placements.
        const MAX_BATCH_GLYPHS: usize = 64 * 1024;
        let mut offscreen = OffscreenGlyphs {
            scale,
            translation_y: 0.0,
            height: self.canvas.height() as f32,
            size_range: crate::text::atlas_size_range(paint.font_size(), scale),
            entries: [None; 128],
        };
        let mut atlas_phases = crate::label_glyphs::KnownAtlasPhases::<128>::default();
        let BatchScratch {
            mut runs,
            mut visible_runs,
            mut positions,
        } = std::mem::take(&mut self.label_batch_scratch);
        let (mut batch, priming) = {
            let mut cache = self.text.label_glyphs.borrow_mut();
            let mut shaping = UnicodePaint::new(
                &self.text,
                paint,
                scale,
                offscreen.height,
                label.label,
                !visible_only,
            );
            cache.select(
                label.label.font,
                shaping.measurement_scale,
                label.placement.registered_fonts,
            );
            let indexed_words = shaping.select_word_index(&mut cache, label.label);
            let retained = cache.take_unicode(label.label, label.placement, indexed_words);
            let merge_rows = retained.is_none();
            let mut batch = if let Some(batch) = retained {
                batch
            } else {
                let Some(batch) = UnicodeLabel::measure(
                    &mut cache,
                    label.label,
                    label.placement,
                    lines,
                    &shaping,
                )?
                else {
                    return Ok(false);
                };
                batch
            };
            let mut priming = false;
            let mut previous_rows: Option<[f32; 2]> = None;
            for (slot, (origin, value)) in batch.lines.iter_mut().zip(lines) {
                if shaping.seed_offscreen
                    && let Some(seeds) = slot.take_offscreen_seeds(&shaping, origin.y)
                {
                    // Submit missing atlas glyphs in source order. Their ink
                    // remains outside the target at this exact placement.
                    let mut font = None;
                    let mut start = positions.len();
                    for (next_font, glyph) in seeds.positions(origin.y, shaping.measurement_scale) {
                        if offscreen.classify(&self.text, next_font, &glyph)
                            == GlyphVisibility::RepeatedOffscreen
                        {
                            continue;
                        }
                        if font != Some(next_font) {
                            if let Some(font) = font {
                                runs.push(FontRun {
                                    font,
                                    glyphs: start..positions.len(),
                                });
                            }
                            font = Some(next_font);
                            start = positions.len();
                        }
                        positions.push(glyph);
                    }
                    if let Some(font) = font {
                        runs.push(FontRun {
                            font,
                            glyphs: start..positions.len(),
                        });
                        priming = true;
                        previous_rows = None;
                    }
                    if positions.capacity() > MAX_BATCH_GLYPHS
                        || runs.capacity() > crate::label_glyphs::Cache::MAX_POSITIONED_RUNS
                    {
                        return Ok(false);
                    }
                    continue;
                }
                if slot.still_offscreen(&shaping, origin.y) {
                    continue;
                }
                let Some(line) = slot.shape(&mut cache, &shaping, value)? else {
                    return Ok(false);
                };
                let prime_line = shaping.seed_offscreen && !line.atlas_ready_at(origin.x);
                priming |= prime_line;
                let outside = line.offscreen(origin.y, scale, offscreen.height);
                if !prime_line && outside {
                    continue;
                }
                let rows = if merge_rows {
                    line.ink_rows(origin.y, scale)
                } else {
                    None
                };
                let line_start = positions.len();
                let mut glyphs = line
                    .place(*origin, shaping.measurement_scale, |font, glyph, x| {
                        {
                            // Outside lines only need positions for phases that
                            // still have to seed the painter atlas.
                            !outside
                                || !atlas_phases.contains(font, glyph, x, scale, || {
                                    cache.known_atlas_phases(font, glyph)
                                })
                        }
                    })
                    .peekable();
                // Keep the painter's visual glyph order and per-line font boundaries.
                while let Some(first) = glyphs.next() {
                    let font = first.font;
                    let start = positions.len();
                    let mut visible = false;
                    let mut append = |position: PositionedGlyph| {
                        match offscreen.classify(&self.text, font, &position) {
                            GlyphVisibility::PossiblyVisible => visible = true,
                            GlyphVisibility::FirstOffscreen if prime_line => {}
                            _ => return,
                        }
                        positions.push(position);
                    };
                    append(first.position);
                    while let Some(next) = glyphs.next_if(|next| !next.starts_run) {
                        append(next.position);
                    }
                    if start < positions.len() {
                        let glyphs = start..positions.len();
                        if visible && label.retain_positions {
                            visible_runs.push(FontRun {
                                font,
                                glyphs: glyphs.clone(),
                            });
                        }
                        // The painter groups masks by atlas page within a run.
                        // Combining disjoint rows keeps their paint equivalent
                        // and leaves the glyphs in their original atlas order.
                        let merged = if start == line_start
                            && let Some(([top, bottom], [old_top, old_bottom])) =
                                rows.zip(previous_rows)
                            && (top >= old_bottom || old_top >= bottom)
                            && let Some(previous) = runs.last_mut()
                            && previous.font == font
                            && previous.glyphs.end == start
                        {
                            previous.glyphs.end = glyphs.end;
                            previous_rows = Some([top.min(old_top), bottom.max(old_bottom)]);
                            true
                        } else {
                            previous_rows = rows;
                            false
                        };
                        if !merged {
                            runs.push(FontRun { font, glyphs });
                        }
                    }
                    if positions.capacity() > MAX_BATCH_GLYPHS
                        || runs.capacity() > crate::label_glyphs::Cache::MAX_POSITIONED_RUNS
                    {
                        return Ok(false);
                    }
                }
            }
            (batch, priming)
        };
        // Large glyph repertoires populate the atlas as their glyphs become
        // visible. Other documents can seed unseen runs in the original order.
        let moved_vertically = batch.update_placement(label.placement);
        let masked = if !visible_only
            && moved_vertically
            && batch.allow_outline_masks
            && !priming
            && self.can_cache_on_main_canvas()
        {
            match self.glyph_masks.draw_outline_runs(
                &mut self.canvas,
                &self.text,
                OutlineBatch {
                    runs: &runs,
                    glyphs: &positions,
                    paint,
                    scale,
                    allow_partial: batch.drew_outline_masks,
                },
            )? {
                OutlineRuns::Drawn => {
                    batch.drew_outline_masks = true;
                    true
                }
                OutlineRuns::Fallback => false,
                OutlineRuns::Unsupported => {
                    batch.allow_outline_masks = false;
                    false
                }
            }
        } else {
            false
        };
        if !masked {
            Self::submit_label_runs(&mut self.canvas, &runs, &positions, paint)?;
        }
        let line_count = lines.len() as u64;
        let mut cache = self.text.label_glyphs.borrow_mut();
        if priming {
            cache.remember_atlas_glyphs(&runs, &positions, scale);
        }
        if priming {
            for (line, (origin, _)) in batch.lines.iter().zip(lines) {
                line.remember_atlas_origin(origin.x);
            }
        }
        cache.remember_unicode(batch);
        if label.retain_positions {
            cache.remember_positioned(
                label.label,
                label.placement,
                if priming {
                    std::mem::take(&mut visible_runs)
                } else {
                    std::mem::take(&mut runs)
                },
                std::mem::take(&mut positions),
                line_count,
            );
        }
        drop(cache);
        // Retained batches own the vectors they keep. Recycle the other
        // allocations after recording, including after a native atlas fallback.
        runs.clear();
        visible_runs.clear();
        positions.clear();
        self.label_batch_scratch = BatchScratch {
            runs,
            visible_runs,
            positions,
        };
        self.record_label_batch(line_count);
        Ok(true)
    }

    pub(super) fn submit_label_runs(
        canvas: &mut crate::Canvas<crate::WGPURenderer>,
        runs: &[crate::label_glyphs::FontRun],
        glyphs: &[PositionedGlyph],
        paint: &Paint,
    ) -> Result<(), String> {
        for run in runs {
            canvas
                .fill_glyph_run(
                    run.font,
                    &[],
                    glyphs[run.glyphs.clone()].iter().cloned(),
                    paint,
                )
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        Ok(())
    }

    pub(super) fn record_label_batch(&mut self, lines: u64) {
        if lines >= 16 {
            self.glyph_masks.request_atlas_pipeline_warmup();
        }
        xrack_runtime::update_profile::glyph_batch();
        self.display_batch_stats.glyph_batches += 1;
        self.display_batch_stats.text_runs += lines;
    }
}
