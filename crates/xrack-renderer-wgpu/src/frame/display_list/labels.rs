//! Plan display text, retain masks, and issue resident label batches.

use super::*;

pub(crate) fn label_tint(node: &Node, layout: &LayoutNode, theme: Palette) -> UiColor {
    if layout.enabled {
        node.color(Prop::COLOR).unwrap_or(theme.text)
    } else {
        theme.disabled_text
    }
}

fn append_label_mask(
    masks: &mut crate::glyph_masks::MaskBatch<'_>,
    text: &crate::TextSystem,
    run: &crate::text::PreparedLabel,
    bounds: Rect,
    r: Rect,
    dpi: f32,
) -> bool {
    let Some((origin, _)) = run.only_line() else {
        return false;
    };
    let origin = Point {
        x: bounds.x + origin.x,
        y: bounds.y + origin.y,
    };
    let edges = [r.x, r.y, r.x + r.width, r.y + r.height];
    let start = masks.quads.len();
    masks.clipped = false;
    if run.visit_glyphs(
        text.context(),
        origin,
        crate::cell_glyphs::measurement_scale(dpi),
        |font, id, x, y| masks.append(font, id, [x, y], edges, text),
    ) != Some(true)
    {
        masks.quads.truncate(start);
        return false;
    }
    true
}

impl Renderer {
    // Cold fallback fonts can split a logical line into several runs.
    // Prime the shared coverage texture without consuming any commands.
    // The normal painter remains available if a glyph cannot be cached.
    pub(in crate::frame) fn prime_mixed_labels(&mut self, list: &DisplayList<'_>) {
        let mut items = list.first.iter().chain(&list.rest);
        if !items.clone().any(|item|matches!(item,Primitive::Label{node,..} if node.text(Prop::TEXT).is_some_and(|s|!s.is_ascii()))){return;}
        let dpi = list.scale;
        let mut count = 0;
        for item in &mut items {
            let Primitive::Label {
                node,
                bounds,
                direction,
                tint,
                clip,
                ..
            } = item
            else {
                continue;
            };
            let Some(clip) = GlyphClip::project(*clip, list.transform).filter(|c| c.aligned) else {
                continue;
            };
            let run =
                self.text
                    .prepared_label(node, Size::new(bounds.width, bounds.height), *direction);
            let paint = run.paint(color(*tint));
            if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
                continue;
            }
            if let Some(mut masks) = self.glyph_masks.mixed_batch(&mut self.canvas, &paint, dpi)
                && append_label_mask(&mut masks, &self.text, &run, *bounds, clip.pixels, dpi)
            {
                count += 1;
            }
        }
        if self.glyph_masks.has_pending() {
            if count >= 16 {
                self.glyph_masks.prime_shared_phases(&self.text);
            }
            self.glyph_masks.prepare(&mut self.canvas);
        }
    }

    pub(in crate::frame) fn replacement_label(
        &mut self,
        node: &Node,
        placed: &LayoutNode,
        theme: Palette,
        dpi: f32,
    ) -> Option<(ImageId, Vec<Quad>)> {
        // Mixed-tree edits have already verified that only text changed:
        // style, coverage, direction, and placement still match the old run.
        let bounds = placed.bounds;
        if let Some((paint, run)) = self.text.edited_line(node, bounds.width, dpi) {
            let r = GlyphClip::project(bounds, canvas_transform(&self.canvas))?;
            if !r.aligned || paint.font_size() * dpi > 90. {
                return None;
            }
            let r = r.pixels;
            let edge = [r.x, r.y, r.x + r.width, r.y + r.height];
            let mut masks = self.glyph_masks.clipped_batch(&paint, dpi, true)?;
            let mut glyphs = crate::cell_glyphs::placed_glyphs(
                run.glyphs.into_iter(),
                run.baseline,
                [bounds.x, bounds.y],
                crate::cell_glyphs::measurement_scale(dpi),
            );
            if !glyphs.all(|(font, id, x, y)| masks.append(font, id, [x, y], edge, &self.text)) {
                return None;
            }
            return Some(masks.finish());
        }
        let Primitive::Label {
            bounds,
            direction,
            tint,
            clip,
            ..
        } = self.display_label(node, placed, theme, dpi)?
        else {
            return None;
        };
        let clip = GlyphClip::project(clip, canvas_transform(&self.canvas))?;
        if !clip.aligned {
            return None;
        }
        let run = self
            .text
            .prepared_label(node, Size::new(bounds.width, bounds.height), direction);
        let paint = run.paint(color(tint));
        if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
            return None;
        }
        // The changed label may use a new subpixel phase even when the
        // glyph itself is resident elsewhere. Prepare just those missing
        // tiles before sampling them in the retained run.
        let mut masks = self.glyph_masks.clipped_batch(&paint, dpi, true)?;
        if !append_label_mask(&mut masks, &self.text, &run, bounds, clip.pixels, dpi) {
            return None;
        }
        Some(masks.finish())
    }
}

impl Renderer {
    // On a device-pixel viewport a resident mask can be cropped while
    // projecting its glyph. Avoid the intermediate per-band position lists
    // and second atlas walk. Shared rows may schedule missing masks together.
    // Leave the first unsupported label for the general painter.
    fn draw_resident_labels<'a>(
        &mut self,
        first: &Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
    ) -> Result<bool, String> {
        let Primitive::Label {
            node,
            bounds,
            direction,
            scale,
            tint,
            capture_slot: None,
            rounded_clip: None,
            ..
        } = first
        else {
            return Ok(false);
        };
        let dpi = *scale;
        if !matches!(dpi, 1.0 | 2.0 | 4.0) || !crate::has_device_scale(transform, dpi) {
            return Ok(false);
        }
        let text = &self.text;
        let recording = self.mixed_trees.record_ends.is_some();
        let size = Size::new(bounds.width, bounds.height);
        let label = if recording {
            text.prepared_label(node, size, *direction)
        } else if let Some(label) = text.cached_prepared_label(node, size, *direction) {
            label
        } else {
            return Ok(false);
        };
        let paint = label.paint(color(*tint));
        if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
            return Ok(false);
        }
        let scroll = !recording
            && node.has_shared_storage()
            && self.glyph_masks.can_prepare_during_paint(true);
        let Some(mut masks) = self.glyph_masks.clipped_batch(&paint, dpi, scroll) else {
            return Ok(false);
        };
        let mut regions = PaintRegions::default();
        let mut cropped = 0;
        let mut append = |next: &Primitive<'a>| {
            let Primitive::Label {
                node,
                bounds,
                direction,
                scale,
                tint: ink,
                clip,
                capture_slot: None,
                rounded_clip: None,
                ..
            } = next
            else {
                return false;
            };
            if ink != tint || *scale != dpi {
                return false;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                return false;
            };
            if !clip.aligned || regions.overlaps(clip.pixels) {
                return false;
            }
            // A newly visible row may not have a cached label yet, even
            // though all its glyphs are already resident.
            let run = text.prepared_label(node, Size::new(bounds.width, bounds.height), *direction);
            if run.font != label.font {
                return false;
            }
            let start = masks.quads.len();
            let r = clip.pixels;
            let prepare = |batch: &mut crate::glyph_masks::MaskBatch<'_>| {
                append_label_mask(batch, text, &run, *bounds, r, dpi)
            };
            let ready = if !recording && node.has_shared_storage() {
                masks.scroll_line(&run, *bounds, r, prepare)
            } else {
                prepare(&mut masks)
            };
            if !ready {
                return false;
            }
            if let Some(ends) = &mut self.mixed_trees.record_ends {
                ends.push(masks.quads.len());
            }
            if masks.quads.len() != start {
                regions.add(r);
            }
            cropped += u64::from(masks.clipped);
            true
        };
        if !append(first) || !rest.peek().is_some_and(&mut append) {
            return Ok(false);
        }
        rest.next();
        let mut runs = 2;
        while rest.peek().is_some_and(&mut append) {
            rest.next();
            runs += 1;
        }
        if scroll {
            masks.prime_columns(text);
        }
        self.display_batch_stats.reused_mask_lines += masks.translated;
        let (image, quads) = masks.finish();
        if !quads.is_empty() {
            // Resolve incoming glyphs in one atlas pass while all visible
            // rows can still share their original compact draw.
            if scroll && self.glyph_masks.has_pending() {
                self.glyph_masks.prime_shared_phases(&self.text);
                if !self.glyph_masks.prepare(&mut self.canvas) {
                    return Err("failed to prepare scrolling glyph masks".into());
                }
                self.display_batch_stats.scroll_mask_passes += 1;
            }
            crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, &paint);
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
            self.display_batch_stats.clipped_text_runs += cropped;
        }
        Ok(true)
    }

    pub(super) fn draw_label_batch<'a>(
        &mut self,
        first: Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
        viewport_label_masks: bool,
        deferred_passes: usize,
    ) -> Result<(), String> {
        const MAX_DEFERRED_LABELS: usize = 256;
        if viewport_label_masks && self.draw_resident_labels(&first, rest, transform)? {
            return Ok(());
        }
        let Primitive::Label {
            node,
            bounds,
            direction,
            clip,
            rounded_clip: None,
            tint,
            scale: dpi,
            capture_slot,
        } = &first
        else {
            return self.draw_primitive(first);
        };
        let Some([scale, sy]) = transform.axis_scales() else {
            return self.draw_primitive(first);
        };
        // Match the painter's 1/16-step glyph atlas and account for the residual
        // transform when checking the resulting quads in device pixels.
        let atlas_scale = (scale * 16.0 + 0.5).trunc() / 16.0;
        let size = self.text.font_size(node);
        if scale != sy
            || scale < 1.0 / 16.0
            || *dpi < 1.0
            || size * atlas_scale > 90.0
            || !matches!(rest.peek(), Some(Primitive::Label { .. }))
        {
            return self.draw_primitive(first);
        }
        let Some(clip) = GlyphClip::project(*clip, transform) else {
            return self.draw_primitive(first);
        };
        let style = self.text.font_attributes(Some(node));
        let font = self.text.label_font(style, size);
        let cached = |node: &Node, bounds: Rect, direction| {
            self.text
                .cached_prepared_label(node, Size::new(bounds.width, bounds.height), direction)
        };
        let prepare = |node: &Node, bounds: Rect, direction| {
            self.text.prepared_label_with_font(
                node,
                Size::new(bounds.width, bounds.height),
                direction,
                font,
            )
        };
        let first_label = cached(node, *bounds, *direction)
            .filter(|label| label.font == font)
            .unwrap_or_else(|| prepare(node, *bounds, *direction));
        let paint = first_label.paint(color(*tint));
        let append = |label: &crate::text::PreparedLabel,
                      bounds: Rect,
                      clip: GlyphClip,
                      dpi: f32,
                      batch: &mut GlyphBatch| {
            // Glyphs from different lines can overlap, while an atlas batch
            // groups drawing by texture.
            let Some((origin, text)) = label.only_line() else {
                return false;
            };
            self.append_clipped_glyphs(
                ClippedGlyphLine {
                    origin: Point {
                        x: bounds.x + origin.x,
                        y: bounds.y + origin.y,
                    },
                    text,
                    clip,
                    cell: None,
                    label: Some(label),
                    shared_scissor: crate::has_device_scale(transform, dpi),
                },
                &paint,
                transform,
                atlas_scale,
                dpi,
                batch,
            )
        };
        let mut batch = GlyphBatch::default();
        if !append(&first_label, *bounds, clip, *dpi, &mut batch) {
            return self.draw_primitive(first);
        }
        // A cold mask can fall through the resident path after a partial
        // match. Only boundaries of the successful batch are meaningful.
        let mut recorded = self
            .mixed_trees
            .record_ends
            .as_ref()
            .map(|v| Vec::with_capacity(v.capacity()));
        if let Some(ends) = &mut recorded {
            ends.push(batch.positions.len());
        }
        let mut count = 1;
        let mut deferred = Vec::new();
        let mut mixed_styles = false;
        let mut deferred_clips = PaintRegions::default();
        let fringe = edge_reach(*dpi);
        let mut current_slot = *capture_slot;
        while let Some(Primitive::Label {
            node,
            bounds,
            direction,
            clip,
            rounded_clip: None,
            tint: next_tint,
            scale,
            capture_slot,
        }) = rest.peek()
        {
            if current_slot != *capture_slot {
                if current_slot.is_none() || capture_slot.is_none() {
                    break;
                }
                // Captures visit labels in slot order, including deferred
                // labels. Only labels within the current slot can overlap.
                batch.clips.clear();
                deferred_clips.clear();
                current_slot = *capture_slot;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                break;
            };
            let overlap_bounds =
                (!deferred_clips.bounds.is_empty()).then(|| sampled_bounds(clip.pixels, fringe));
            let cached_label = if *next_tint == *tint {
                cached(node, *bounds, *direction)
            } else {
                None
            };
            let same_style = *next_tint == *tint
                && cached_label.as_ref().map_or_else(
                    || {
                        self.text.font_attributes(Some(node)) == style
                            && self.text.font_size(node) == size
                    },
                    |label| label.font == font,
                );
            if same_style
                && !overlap_bounds.is_some_and(|bounds| deferred_clips.overlaps(bounds))
                && append(
                    &cached_label.unwrap_or_else(|| prepare(node, *bounds, *direction)),
                    *bounds,
                    clip,
                    *scale,
                    &mut batch,
                )
            {
                if let Some(ends) = &mut recorded {
                    ends.push(batch.positions.len());
                }
                rest.next();
                count += 1;
            } else {
                // Keep a clipped label in paint order relative to every later
                // label it can overlap, even if disjoint glyphs can pass it.
                if deferred.len() == MAX_DEFERRED_LABELS {
                    break;
                }
                mixed_styles |= !same_style;
                deferred_clips
                    .add(overlap_bounds.unwrap_or_else(|| sampled_bounds(clip.pixels, fringe)));
                deferred.extend(rest.next());
            }
        }
        self.mixed_trees.record_ends =
            recorded.filter(|_| batch.scissors.is_empty() && deferred.is_empty());
        if count == 1 {
            self.draw_primitive(first)?;
        } else {
            self.draw_positioned_batch(batch, &paint, count, viewport_label_masks.then_some(*dpi))?;
        }
        // Deferred labels retain their order, so a second style can use the
        // same overlap checks. Bound the number of scans for many unique styles.
        if mixed_styles && deferred_passes > 0 && deferred.len() > 1 {
            let mut labels = deferred.into_iter().peekable();
            while let Some(label) = labels.next() {
                self.draw_label_batch(
                    label,
                    &mut labels,
                    transform,
                    viewport_label_masks,
                    deferred_passes - 1,
                )?;
            }
        } else {
            for label in deferred {
                self.draw_primitive(label)?;
            }
        }
        Ok(())
    }
}
