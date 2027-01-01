//! Collect label, image, list row, and grouped primitives.

use super::*;

impl RowPaintCache {
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.slots = 0;
        self.views.retain(|view| {
            if self.frame.wrapping_sub(view.frame) > 2 {
                return false;
            }
            self.slots += view.rows.range().len();
            true
        });
    }

    // Resolve the view once, then address retained rows by logical index,
    // independently of how the painter orders the visible children.
    pub(crate) fn begin_list(&mut self, node: &Node) -> Option<RowAddress> {
        // Retain the contiguous scrolling range in model coordinates. The
        // fixed prefix is independent of this moving cache window.
        let first = node.list_view().metrics?.first_row;
        let scope = node.list_row_renderer()?.scope();
        let pinned = node.list_view().frozen_row_count;
        let count = node.children.len().checked_sub(pinned)?;
        if count == 0 || count > 512 {
            return None;
        }
        let index = self.views.iter().position(|v| v.scope == scope);
        let old = index.map_or(0, |i| self.views[i].rows.range().len());
        let slots = self.slots - old + count;
        if slots > 512 {
            return None;
        }
        let end = first.checked_add(count)?;
        let view = index.unwrap_or_else(|| {
            self.views.push(PaintView {
                scope,
                frame: self.frame,
                rows: Default::default(),
            });
            self.views.len() - 1
        });
        self.slots = slots;
        self.views[view].frame = self.frame;
        self.views[view].rows.move_to(first..end);
        Some(RowAddress {
            view,
            first,
            pinned,
        })
    }
}

impl RowItem {
    pub(super) fn capture(row: &Node, item: &Primitive<'_>) -> Option<Self> {
        fn locate(root: &Node, target: &Node, path: &mut Vec<usize>) -> bool {
            if std::ptr::eq(root, target) {
                return true;
            }
            for (i, child) in root.children.iter().enumerate() {
                path.push(i);
                if locate(child, target, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        match item {
            Primitive::Rectangle(solid) => {
                let (bounds, rgba) = solid.opaque_rect()?;
                Some(Self::Fill(bounds, UiColor(rgba)))
            }
            Primitive::Label {
                node,
                bounds,
                direction,
                clip,
                tint,
                rounded_clip: None,
                capture_slot: None,
                ..
            } => {
                let mut path = Vec::new();
                locate(row, node, &mut path).then_some(Self::Label {
                    path,
                    bounds: *bounds,
                    direction: *direction,
                    clip: *clip,
                    tint: *tint,
                })
            }
            _ => None,
        }
    }
}

impl RowPaint {
    fn replay<'a>(
        &self,
        row: &'a Node,
        placed: &LayoutNode,
        theme: Palette,
        display: &mut DisplayList<'a>,
    ) -> bool {
        if self.theme != theme
            || self.scale != display.scale
            || !self.source.matches(row)
            || !self.layout.matches_local_translation(placed)
        {
            return false;
        }
        let dx = placed.bounds.x - self.layout.bounds.x;
        let dy = placed.bounds.y - self.layout.bounds.y;
        if (dx * self.scale).fract() != 0. || (dy * self.scale).fract() != 0. {
            return false;
        }
        let moved = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.width, r.height);
        display.try_append(|display| {
            for item in &self.items {
                display.push(match item {
                    RowItem::Fill(rect, tint) => {
                        let bounds = moved(*rect);
                        let Some(solid) = Solid::from_rect(bounds, bounds, *tint, self.scale)
                        else {
                            return false;
                        };
                        Primitive::Rectangle(solid)
                    }
                    RowItem::Label {
                        path,
                        bounds,
                        clip,
                        direction,
                        tint,
                    } => {
                        let Some(node) = path.iter().try_fold(row, |n, &i| n.children.get(i))
                        else {
                            return false;
                        };
                        Primitive::Label {
                            node,
                            bounds: moved(*bounds),
                            clip: moved(*clip),
                            direction: *direction,
                            tint: *tint,
                            scale: self.scale,
                            rounded_clip: None,
                            capture_slot: None,
                        }
                    }
                });
            }
            true
        })
    }
}

impl WindowQuads {
    pub(super) fn collect(
        &mut self,
        renderer: &mut Renderer,
        node: &Node,
        layout: &LayoutNode,
        depth: usize,
    ) -> Result<bool, String> {
        for (path, child, layout) in layout.paint_entries(node) {
            let in_layout = path.in_layout(node);
            let node = child;
            let opacity = node.opacity();
            if !layout.visible || opacity == 0.0 || node.scene_texture_only() {
                continue;
            }
            if self.quads.len() + self.leading_solids.len() == MAX_IMAGE_INSTANCES {
                return Ok(false);
            }
            let visible = layout.bounds.intersect(layout.clip);
            let outside = visible.width <= 0.0 || visible.height <= 0.0;
            if !matches!(item_paint(node), ItemPaint::Image { animated: false }) {
                if let Some(solid) = Solid::from_node(node, layout, self.scale) {
                    if solid.visible() && !self.collect_solid(renderer, solid)? {
                        return Ok(false);
                    }
                    continue;
                }
                // Transparent containers contribute their clip to the prepared
                // child layouts. Walking them in paint order preserves overlap.
                if depth == 0
                    || layout.child_clip_shape().is_some()
                    || layout.allows_overflow()
                    || !Renderer::is_unpainted_group(node, layout)
                    || (!outside && !self.collect(renderer, node, layout, depth - 1)?)
                {
                    return Ok(false);
                }
                continue;
            }
            if outside && crate::image::PlainImage::from_node(node, layout, true).is_some() {
                continue;
            }
            if !opacity.is_finite() || opacity < 1.0 && layout.has_ancestor_clip_chain() {
                return Ok(false);
            }
            let Some(mut item @ Primitive::Image { quad: Some(_), .. }) =
                renderer.display_image(node, layout, in_layout, self.scale, self.transform, true)
            else {
                return Ok(false);
            };
            let mut fractional_edge = None;
            if let Primitive::Image {
                asset,
                bounds,
                presentation,
                quad: Some(coverage),
                ..
            } = &mut item
                && !matches!(coverage, QuadBounds::Aligned(_))
            {
                let placement = presentation.placement(*bounds);
                let source = asset.size();
                let clip = self.transform.map_rect(visible);
                let paint = self.transform.map_rect(placement.visible);
                let device = paint.intersect(clip);
                let pattern = self.transform.map_rect(placement.pattern);
                if layout.has_ancestor_clip_chain()
                    || device.width <= 1.0
                    || device.height <= 1.0
                    || pattern.width < source[0] as f32
                    || pattern.height < source[1] as f32
                {
                    return Ok(false);
                }
                let Some(inverse) = self.transform.inverse() else {
                    return Ok(false);
                };
                // Expand to whole device pixels, preserving the UV mapping
                // of the original unrounded image pattern.
                let raster = crate::retained_layers::device_bounds(device, 1.0);
                *coverage = QuadBounds::Snapped(inverse.map_rect(raster));
                fractional_edge = Some(ImageCoverage { paint, clip });
            }
            // Fractional image coverage stays on its existing image-only path.
            if fractional_edge.is_some()
                && self.quads.len() + self.leading_solids.len() > self.image_count
            {
                return Ok(false);
            }
            let Some((image, quad)) =
                renderer.prepare_image_quad(&item, self.clip, self.transform)?
            else {
                return Ok(false);
            };
            for (bounds, tint) in std::mem::take(&mut self.leading_solids) {
                if !self.push_solid(renderer, bounds, tint)? {
                    return Ok(false);
                }
            }
            if !self.push(renderer, image, quad, opacity, fractional_edge) {
                return Ok(false);
            }
            self.image_count += 1;
        }
        Ok(true)
    }

    fn collect_solid(&mut self, renderer: &mut Renderer, solid: Solid) -> Result<bool, String> {
        let Some((bounds, tint)) = solid.opaque_rect() else {
            return Ok(false);
        };
        if renderer.rectangle_batches.disabled
            || !self.fractional_edges.is_empty()
            || !contains_rect(self.clip, bounds)
            || !crate::image::quad_edges_are_pixel_aligned(bounds, self.transform)
        {
            return Ok(false);
        }
        let tint = UiColor(tint);
        if self.image_count == 0 {
            // Delay resource allocation until this is a mixed image batch.
            self.leading_solids.push((bounds, tint));
            return Ok(true);
        }
        self.push_solid(renderer, bounds, tint)
    }

    fn push_solid(
        &mut self,
        renderer: &mut Renderer,
        bounds: Rect,
        tint: UiColor,
    ) -> Result<bool, String> {
        let Some((atlas, quad)) = renderer.images.batch_solid_quad(
            &renderer.device,
            &mut renderer.canvas,
            bounds,
            tint,
        )?
        else {
            return Ok(false);
        };
        Ok(self.push(renderer, atlas, quad, 1.0, None))
    }

    pub(super) fn push(
        &mut self,
        renderer: &Renderer,
        atlas: ImageId,
        quad: Quad,
        opacity: f32,
        edge: Option<ImageCoverage>,
    ) -> bool {
        if self.atlas.map_or_else(
            || renderer.images.source_atlas(atlas).is_none(),
            |current| current != atlas,
        ) {
            return false;
        }
        self.atlas = Some(atlas);
        if !self.opacities.is_empty() || opacity < 1.0 {
            self.opacities.resize(self.quads.len(), 1.0);
            self.opacities.push(opacity);
        }
        if !self.fractional_edges.is_empty() || edge.is_some() {
            self.fractional_edges.resize_with(self.quads.len(), || None);
            self.fractional_edges.push(edge);
        }
        self.quads.push(quad);
        true
    }
}

impl Renderer {
    pub(crate) fn display_label_at<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        bounds: Rect,
        clip: Rect,
        theme: Palette,
        scale: f32,
    ) -> Option<Primitive<'a>> {
        if !Self::plain_label_layout(layout) {
            return None;
        }
        let simple = !xrack_layout::uses_label_layout(node);
        if simple
            && (!matches!(item_paint(node), ItemPaint::Text)
                || node.text(Prop::TEXT).is_none_or(|text| {
                    text.is_empty() || text.len() > 128 || text.contains(['\r', '\n', '\t'])
                }))
        {
            return None;
        }
        let tint = self
            .text
            .plain_label_tint(node, || Self::plain_label_node(node))?;
        if simple {
            let label = self.text.prepared_label(
                node,
                Size::new(bounds.width, bounds.height),
                layout.layout_direction_override(),
            );
            if !label.matches_plain_line(&self.text, node.text(Prop::TEXT)?, bounds.width) {
                return None;
            }
        }
        let tint = if layout.enabled {
            tint.unwrap_or(theme.text)
        } else {
            theme.disabled_text
        };
        Some(Primitive::Label {
            node,
            bounds,
            direction: layout.layout_direction_override(),
            clip: clip.intersect(bounds),
            rounded_clip: None,
            tint,
            scale,
            capture_slot: None,
        })
    }

    pub(crate) fn is_plain_label(node: &Node, layout: &LayoutNode) -> bool {
        Self::plain_label_layout(layout) && Self::plain_label_node(node)
    }

    fn plain_label_layout(layout: &LayoutNode) -> bool {
        layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && !layout.allows_overflow()
    }

    fn plain_label_node(node: &Node) -> bool {
        node.opacity() == 1.0 && Self::plain_label_content(node)
    }

    pub(crate) fn plain_label_content(node: &Node) -> bool {
        matches!(item_paint(node), ItemPaint::Label | ItemPaint::Text)
            && node.children.is_empty()
            && node.list_view().metrics.is_none()
            && node.properties.keys().all(|name| {
                matches!(
                    name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "visible"
                        | "enabled"
                        | "opacity"
                        | "text"
                        | "color"
                        | "font-family"
                        | "font-size"
                        | "font-weight"
                        | "font-italic"
                        | "wrap"
                        | "overflow"
                        | "max-lines"
                        | "horizontal-alignment"
                        | "vertical-alignment"
                        | "layout-direction"
                        | "min-width"
                        | "min-height"
                        | "max-width"
                        | "max-height"
                        | "preferred-width"
                        | "preferred-height"
                        | "horizontal-stretch"
                        | "vertical-stretch"
                )
            })
    }

    pub(crate) fn paint_label(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        tint: UiColor,
        scale: f32,
    ) -> Result<(), String> {
        self.paint_label_at(
            node,
            layout.bounds,
            layout.layout_direction_override(),
            tint,
            scale,
        )
    }

    pub(crate) fn paint_label_at(
        &mut self,
        node: &Node,
        bounds: Rect,
        direction: Option<LayoutDirection>,
        tint: UiColor,
        scale: f32,
    ) -> Result<(), String> {
        let label =
            self.text
                .prepared_label(node, Size::new(bounds.width, bounds.height), direction);
        let paint = label.paint(color(tint));
        // A scrolling list can interleave backgrounds and short labels, so
        // adjacent labels cannot always be merged. Retain the label's shaped
        // run and place its glyphs at the new row origin on every replay.
        if !cfg!(any(target_os = "android", target_os = "ios"))
            && self.display_batching
            && !self.using_capture_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && let Some((offset, line)) = label.only_line()
            && (4..=64).contains(&line.len())
            && line.bytes().all(|b| (b' '..=b'~').contains(&b))
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.text_decoration().is_none()
            && paint.letter_spacing() == 0.
            && paint.font_size() * scale <= 90.
            && crate::has_device_scale(canvas_transform(&self.canvas), scale)
        {
            let origin = Point {
                x: bounds.x + offset.x,
                y: bounds.y + offset.y,
            };
            let mut font = None;
            let mut positions = Vec::with_capacity(line.len());
            let placed =
                label.visit_glyphs(self.text.context(), origin, scale, |f, glyph_id, x, y| {
                    if font.is_some_and(|prior| prior != f) {
                        return false;
                    }
                    font = Some(f);
                    positions.push(PositionedGlyph { x, y, glyph_id });
                    true
                });
            if placed == Some(true)
                && let Some(font) = font
            {
                self.canvas
                    .fill_glyph_run(font, &[], positions, &paint)
                    .map_err(|e| format!("text drawing failed: {e}"))?;
                self.display_batch_stats.placed_labels += 1;
                return Ok(());
            }
        }
        let position = (label.lines().len() >= 16
            && !cfg!(any(target_os = "android", target_os = "ios"))
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && self.display_batching
            && !self.using_capture_canvas()
            && !self.glyph_masks.defer_preparation
            && !self.retained_layers.vectors.opacity_passthrough
            && crate::has_device_scale(canvas_transform(&self.canvas), scale))
        .then(|| crate::label_glyphs::Placement {
            origin: [bounds.x.to_bits(), bounds.y.to_bits()],
            scale: scale.to_bits(),
            target_height: self.canvas.height(),
            registered_fonts: self.text.registered_font_counts(),
        });
        let label_batch = position.map(|placement| {
            let reuse = self
                .text
                .label_glyphs
                .borrow_mut()
                .observe_position(&label, placement);
            LabelBatchContext {
                label: &label,
                placement,
                retain_positions: reuse.positioned,
                reuse_unicode: reuse.unicode,
            }
        });
        if let Some(position) = position {
            let drawn = {
                let mut cache = self.text.label_glyphs.borrow_mut();
                if let Some(batch) = cache.positioned(&label, position) {
                    // Replay positioned labels through the same native atlas
                    // as a fresh draw. Baking coverage a second time can drop
                    // faint edges, especially with a translucent text color.
                    Self::submit_label_runs(&mut self.canvas, &batch.runs, &batch.glyphs, &paint)?;
                    Some(batch.lines)
                } else {
                    None
                }
            };
            if let Some(lines) = drawn {
                self.record_label_batch(lines);
                return Ok(());
            }
        }
        let mut lines = label
            .lines()
            .filter(|(_, text)| !text.is_empty())
            .map(|(origin, text)| {
                (
                    Point {
                        x: bounds.x + origin.x,
                        y: bounds.y + origin.y,
                    },
                    text,
                )
            })
            .peekable();
        let Some(first) = lines.next() else {
            return Ok(());
        };
        let batch = self.display_batching
            && !self.retained_layers.vectors.opacity_passthrough
            && lines.peek().is_some();
        let lines = std::iter::once(first).chain(lines);
        if batch {
            let lines: Vec<_> = lines.collect();
            if self.draw_glyph_batch(&lines, &paint, label_batch)? {
                return Ok(());
            }
            return self.draw_text_lines(lines, &paint);
        }
        self.draw_text_lines(lines, &paint)
    }

    pub(super) fn draw_text_lines<'a>(
        &mut self,
        lines: impl IntoIterator<Item = (Point, &'a str)>,
        paint: &Paint,
    ) -> Result<(), String> {
        for (origin, text) in lines {
            self.draw_primitive(Primitive::Text {
                origin,
                text,
                paint,
                cell_clip: None,
                cell_fonts: None,
            })?;
        }
        Ok(())
    }

    /// Flatten only passive, fully visible list wrappers. A partial row needs
    /// the normal scoped clip and an active row needs its selection chrome.
    pub(crate) fn collect_list_row<'a>(
        &mut self,
        row: &'a Node,
        placed: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        theme: Palette,
        address: Option<RowAddress>,
        index: Option<usize>,
    ) -> bool {
        let Some((address, index)) = address.zip(index) else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(key) = row.routing_row_key() else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(index) = index.checked_sub(address.pinned) else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(position) = address.first.checked_add(index) else {
            return false;
        };
        let Some(view) = self.row_paint.views.get(address.view) else {
            return false;
        };
        if let Some(plan) = view.rows.get(position)
            && plan.key == key
            && plan.replay(row, placed, theme, display)
        {
            self.display_batch_stats.translated_rows += 1;
            return true;
        }
        let before = display.rest.len() + usize::from(display.first.is_some());
        if !self.flatten_list_row(row, placed, display, theme) {
            return false;
        }
        let added = display.rest.len() + usize::from(display.first.is_some()) - before;
        if (1..=32).contains(&added)
            && placed.matches_local_translation(placed)
            && let Some(slot) = self.row_paint.views[address.view].rows.slot_mut(position)
            && let Some(items) = display
                .first
                .iter()
                .chain(&display.rest)
                .skip(before)
                .map(|primitive| RowItem::capture(row, primitive))
                .collect::<Option<Vec<_>>>()
        {
            *slot = Some(Box::new(RowPaint {
                key,
                source: row.snapshot_identity(),
                layout: placed.clone(),
                theme,
                scale: display.scale,
                items,
            }));
        }
        true
    }

    fn flatten_list_row<'a>(
        &self,
        row: &'a Node,
        placed: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        theme: Palette,
    ) -> bool {
        if !matches!(item_paint(row), ItemPaint::ListRow)
            || !row.properties.iter().all(|(name, value)| {
                matches!(name, "selected" | "current")
                    && !matches!(value, xrack_runtime::PropertyRef::Bool(true))
            })
            || placed.bounds.intersect(placed.clip) != placed.bounds
            || !placed.local_transform().is_identity()
            || placed.child_clip_shape().is_some()
            || placed.table_pane_clip().is_some()
            || placed.has_ancestor_clip_chain()
        {
            return false;
        }
        let ([node], [layout]) = (row.children.as_slice(), placed.children.as_slice()) else {
            return false;
        };
        if !layout.visible
            || layout.enabled != placed.enabled
            || node.scene_texture_only()
            || node.is_item_delegate()
        {
            return false;
        }
        if let Some(rect) = crate::rectangle::Solid::from_node(node, layout, display.scale)
            && rect.collect_square(display.clip, display.scale)
        {
            if rect.visible() {
                display.push(Primitive::Rectangle(rect));
            }
            return true;
        }
        if let Some(label) = self.display_label(node, layout, theme, display.scale) {
            display.push(label);
            return true;
        }
        self.collect_group_primitives(node, layout, display, true, theme, 4)
    }

    pub(crate) fn collect_group_primitives<'a>(
        &self,
        node: &'a Node,
        layout: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        square_batch: bool,
        theme: Palette,
        depth: usize,
    ) -> bool {
        if depth == 0 || layout.child_clip_shape().is_some() {
            return false;
        }
        if node.properties.contains_key(Prop::BACKGROUND) {
            // Ordinary cards do not need a separate canvas traversal for
            // each background and label. Preserve the original shape and
            // scissor, including partial rows. try_append rolls everything
            // back if a descendant needs effects or its own paint context.
            if !display.collect_surfaces
                || !square_batch
                || node.is_item_delegate()
                || node.boolean("__canvas-device-coverage", false)
                || layout.has_ancestor_clip_chain()
                || !layout.local_transform().is_identity()
                || layout.table_pane_clip().is_some()
                || layout.scroll.is_some()
                || node.opacity() != 1.0
                || !crate::rectangle::plain_surface(node, layout)
            {
                return false;
            }
            let Some(tint) = node.color(Prop::BACKGROUND) else {
                return false;
            };
            let bounds = layout.bounds;
            let clip = layout.clip.intersect(bounds);
            let radii = xrack_layout::corner_radii(node, bounds);
            if radii == [0.; 4]
                && tint.0 & 255 == 255
                && let Some(fill) = Solid::from_rect(bounds, clip, tint, display.scale)
            {
                display.push(Primitive::Rectangle(fill));
            } else {
                display.push(Primitive::RoundedSurface {
                    bounds,
                    clip,
                    radii,
                    tint: color(tint),
                });
            }
        } else if !Self::is_unpainted_group(node, layout) {
            return false;
        }

        // The child layout already includes this group's rectangular clip.
        // Preserve child paint order and emit nothing unless the group fits.
        layout.paint_entries(node).all(|(path, child, item)| {
            if !item.visible || child.scene_texture_only() {
                return true;
            }
            let primitive = match item_paint(child) {
                ItemPaint::Rectangle if square_batch => {
                    let rect = crate::rectangle::Solid::from_node(child, item, display.scale)
                        .filter(|rect| rect.collect_square(display.clip, display.scale));
                    if rect.is_some_and(|rect| !rect.visible()) {
                        return true;
                    }
                    rect.map(Primitive::Rectangle)
                }
                ItemPaint::Image { animated: false } => self.display_image(
                    child,
                    item,
                    path.in_layout(node),
                    display.scale,
                    display.transform,
                    false,
                ),
                ItemPaint::Text | ItemPaint::Label => {
                    self.display_label(child, item, theme, display.scale)
                }
                _ => None,
            };
            if let Some(primitive) = primitive {
                display.push(primitive);
                return true;
            }
            self.collect_group_primitives(child, item, display, square_batch, theme, depth - 1)
        })
    }

    pub(crate) fn is_unpainted_group(node: &Node, layout: &LayoutNode) -> bool {
        layout.local_transform().is_identity() && Self::is_unpainted_container(node, layout)
    }

    pub(super) fn is_unpainted_container(node: &Node, layout: &LayoutNode) -> bool {
        node.opacity() == 1.0
            && !node.properties.contains_key(Prop::BACKGROUND)
            && Self::plain_paint_group(node, layout)
    }

    pub(crate) fn plain_paint_group(node: &Node, layout: &LayoutNode) -> bool {
        if !matches!(
            item_paint(node),
            ItemPaint::Rectangle
                | ItemPaint::Container(
                    ContainerPaint::Horizontal | ContainerPaint::Vertical | ContainerPaint::Grid
                )
        ) || layout.table_pane_clip().is_some()
            || layout.scroll.is_some()
            || layout.table.is_some()
            || node.list_view().metrics.is_some()
            || !node.properties.entries().all(|(key, _)| {
                matches!(
                    key.id(),
                    Some(
                        Prop::X
                            | Prop::Y
                            | Prop::WIDTH
                            | Prop::HEIGHT
                            | Prop::Z
                            | Prop::OPACITY
                            | Prop::BACKGROUND
                            | Prop::VISIBLE
                            | Prop::ENABLED
                            | Prop::CLIP
                            | Prop::SPACING
                            | Prop::BORDER_RADIUS
                            | Prop::BORDER_TOP_LEFT_RADIUS
                            | Prop::BORDER_TOP_RIGHT_RADIUS
                            | Prop::BORDER_BOTTOM_RIGHT_RADIUS
                            | Prop::BORDER_BOTTOM_LEFT_RADIUS
                            | Prop::PADDING
                            | Prop::PADDING_LEFT
                            | Prop::PADDING_TOP
                            | Prop::PADDING_RIGHT
                            | Prop::PADDING_BOTTOM
                            | Prop::MIN_WIDTH
                            | Prop::MIN_HEIGHT
                            | Prop::MAX_WIDTH
                            | Prop::MAX_HEIGHT
                            | Prop::HORIZONTAL_STRETCH
                            | Prop::VERTICAL_STRETCH
                            | Prop::HORIZONTAL_ALIGNMENT
                            | Prop::VERTICAL_ALIGNMENT
                            | Prop::LAYOUT_DIRECTION
                            | Prop::TRANSFORM_ORIGIN_X
                            | Prop::TRANSFORM_ORIGIN_Y
                            | Prop::TRANSFORM_SCALE
                            | Prop::TRANSFORM_SCALE_X
                            | Prop::TRANSFORM_SCALE_Y
                            | Prop::TRANSFORM_ROTATION
                    )
                ) || matches!(key.name(), "preferred-width" | "preferred-height")
            })
        {
            return false;
        }
        true
    }

    pub(crate) fn prepare_image_quad(
        &mut self,
        item: &Primitive<'_>,
        clip: Rect,
        transform: CanvasTransform,
    ) -> Result<Option<(ImageId, Quad)>, String> {
        use xrack_layout::ImagePresentation;
        use xrack_runtime::ImageFit;

        let (bounds, coverage, asset, presentation) = match item {
            Primitive::Image {
                bounds,
                asset,
                presentation,
                colorize: crate::image_colorize::Colorize::Original,
                quad: Some(rect),
                ..
            } => (*bounds, *rect, asset, *presentation),
            Primitive::Icon {
                bounds,
                asset,
                enabled: true,
                tint: None,
                ..
            } => (
                *bounds,
                QuadBounds::Aligned(None),
                *asset,
                ImagePresentation::whole(asset.size(), ImageFit::Contain),
            ),
            _ => return Ok(None),
        };
        self.images.batch_quad(
            &self.device,
            &mut self.canvas,
            ImageQuad {
                asset,
                bounds,
                clip,
                coverage,
                rounded_clip: None,
                presentation,
                transform,
            },
        )
    }

    pub(crate) fn draw_image_batch(&mut self, image_id: ImageId, quads: Vec<Quad>) {
        self.draw_image_batch_with_uv_axes(image_id, &quads, &[]);
    }

    pub(crate) fn draw_image_batch_with_uv_axes(
        &mut self,
        image_id: ImageId,
        quads: &[Quad],
        swapped: &[bool],
    ) {
        xrack_runtime::update_profile::quad_batch(quads.len());
        self.display_batch_stats.image_batches += 1;
        self.display_batch_stats.images += quads.len() as u64;
        self.canvas.draw_image_quads(image_id, quads, swapped);
    }
}
