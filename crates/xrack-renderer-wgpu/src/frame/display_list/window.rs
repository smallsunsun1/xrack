//! Collect and submit window display lists and their cached surfaces.

use super::*;

/// Keep the original order when compact local runs meet ordinary siblings.
/// A rounded rectangle needs a different pipeline and ends a square batch.
fn extend_rectangles<'a>(
    rectangles: &mut Vec<Solid>,
    items: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
) {
    let rounded = rectangles.first().is_some_and(Solid::rounded);
    while let Some(item) = items.peek_mut() {
        match item {
            Primitive::Rectangle(r) if r.rounded() == rounded => rectangles.push(*r),
            Primitive::SquareRun(run) if !rounded => rectangles.append(run),
            _ => break,
        }
        items.next();
    }
}

impl<'a> DisplayList<'a> {
    pub(crate) fn cached_layers(
        renderer: &mut Renderer,
        root: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        background: UiColor,
    ) -> Option<WindowComposition<'a>> {
        if layout.allows_overflow() || !Self::plain_window(root) {
            return None;
        }
        let allow_scroll_batch = frame.scale >= 1.0
            && renderer
                .device
                .features()
                .contains(wgpu::Features::IMMEDIATES)
            && renderer.scroll_images.has_layered_viewport(root);
        if !allow_scroll_batch && !large_enough(renderer.opacity_layer_count()) {
            return None;
        }
        renderer.grow_window_opacity_atlas();
        let mut collected = WindowLayers {
            background,
            allow_scroll_batch,
            ..WindowLayers::default()
        };
        collected
            .layers
            .reserve(root.children.len().min(MAX_INSTANCES));
        collected.collect_children(renderer, root, layout, frame, WindowClip::default())?;
        let WindowLayers {
            mut layers,
            mut pending,
            scopes,
            animating,
            scroll_batch_count,
            ..
        } = collected;
        if scroll_batch_count == 0 && !large_enough(layers.len()) {
            return None;
        }
        // Observe every candidate on this frame, including when only some
        // of the leaves are ready to capture.
        let stable = pending.iter_mut().fold(true, |stable, (_, layer)| {
            let PendingLayer::Surface(item) = layer else {
                return stable;
            };
            let admitted =
                renderer.admit_window_surface(item.node, item.layout, &item.path, frame.scale);
            item.live = !admitted
                && scroll_batch_count > 0
                && item.mask.is_none()
                && matches!(item_paint(item.node), ItemPaint::Label | ItemPaint::Text);
            (admitted || item.live) && stable
        });
        if !stable {
            return None;
        }
        // Admit all sibling viewports together so a newly opened pane does
        // not delay admission of the panes that follow it in paint order.
        let mut image_batches = Vec::with_capacity(scroll_batch_count);
        let mut ready_scrolls = 0;
        for (_, layer) in &pending {
            if let PendingLayer::ScrollingImages {
                node,
                layout,
                path,
                clip,
                ..
            } = layer
            {
                let scale = frame.scale;
                let transform =
                    CanvasTransform::from_coefficients(layout.world_transform().coefficients())
                        .then(xrack_layout::Transform2D::from_coefficients([
                            scale, 0.0, 0.0, scale, 0.0, 0.0,
                        ]));
                let batch = renderer
                    .retained_scroll_image_batch(node, layout, transform, *clip, scale, path)
                    .ok()?;
                ready_scrolls += usize::from(batch.is_some());
                image_batches.push(batch);
            }
        }
        if scroll_batch_count != 0 && ready_scrolls == 0 {
            return None;
        }
        let mut image_batches = image_batches.into_iter();
        let mut extra = 0;
        let mut skipped = 0;
        let mut scrolls = Vec::with_capacity(ready_scrolls);
        let mut scroll_clips = Vec::with_capacity(ready_scrolls);
        let mut changing_surfaces = Vec::new();
        for (order, layer) in pending {
            let index = order + extra - skipped;
            match layer {
                PendingLayer::Surface(item) if item.live => {
                    changing_surfaces.push((index, scrolls.len(), item));
                    skipped += 1;
                }
                PendingLayer::Opacity {
                    node,
                    layout,
                    mut path,
                    in_layout,
                    clip,
                    mask,
                } => {
                    let mut layer = renderer
                        .capture_composited_opacity(node, layout, &mut path, frame, in_layout)
                        .ok()??;
                    if !contains_rect(clip, layer.bounds) {
                        crop_cached_window_layer(&mut layer, clip, frame.scale, mask.is_some())?;
                    }
                    layers.insert(index, (layer, mask));
                }
                PendingLayer::Surface(item) => {
                    let layer = renderer.capture_window_surface(
                        item.node,
                        item.layout,
                        &item.path,
                        item.in_layout,
                        frame,
                    )?;
                    layers.insert(index, (layer, item.mask));
                }
                PendingLayer::ScrollingImages {
                    node,
                    layout,
                    path,
                    in_layout,
                    clip,
                } => {
                    if let Some(batch) = image_batches.next()? {
                        scrolls.push((index, batch));
                        scroll_clips.push(clip);
                    } else {
                        if !node.children.iter().all(passive_content) {
                            return None;
                        }
                        changing_surfaces.push((
                            index,
                            scrolls.len(),
                            PendingSurface {
                                node,
                                layout,
                                path,
                                in_layout,
                                mask: None,
                                live: true,
                                viewport_clip: Some(clip),
                            },
                        ));
                    }
                    skipped += 1;
                }
                PendingLayer::Capsule {
                    bounds,
                    tint,
                    clip,
                    clip_y,
                    mask,
                } => {
                    let parts = renderer.rectangle_batches.window_capsule(
                        (
                            &renderer.instance,
                            &renderer.device,
                            &renderer.queue,
                            renderer.backend,
                        ),
                        bounds,
                        tint,
                        frame.scale,
                        clip_y,
                    )?;
                    layers.splice(
                        index..index,
                        parts.map(|mut layer| {
                            if !contains_rect(clip, layer.bounds) {
                                layer.crop(clip);
                            }
                            (layer, mask)
                        }),
                    );
                    extra += 2;
                }
            }
        }
        let mut live_paints = Vec::new();
        let mut viewport_capture_bytes = 0;
        // Use the normal painter after composition if the surface is disjoint
        // from later native draws. Resolve later surfaces first so a raster
        // inserted here also blocks earlier overlapping surfaces.
        for (rank, (index, preceding_scrolls, item)) in
            changing_surfaces.into_iter().enumerate().rev()
        {
            let bounds = item
                .viewport_clip
                .unwrap_or_else(|| item.layout.bounds.inset(-edge_reach(frame.scale)));
            if scroll_clips[preceding_scrolls..]
                .iter()
                .any(|clip| overlaps(bounds, *clip))
                || layers[index..]
                    .iter()
                    .any(|(layer, _)| overlaps(bounds, layer.bounds))
            {
                let mask = item.mask;
                let layer = if let Some(clip) = item.viewport_clip {
                    let underlay =
                        (rank == 0 && index == 0 && preceding_scrolls == 0).then_some(background);
                    renderer.capture_window_viewport(
                        clip,
                        frame.scale,
                        underlay,
                        &mut viewport_capture_bytes,
                        |renderer| item.paint(renderer, frame),
                    )?
                } else {
                    renderer.capture_window_surface(
                        item.node,
                        item.layout,
                        &item.path,
                        item.in_layout,
                        frame,
                    )?
                };
                layers.insert(index, (layer, mask));
                for (boundary, _) in &mut scrolls[preceding_scrolls..] {
                    *boundary += 1;
                }
            } else {
                live_paints.push(item);
            }
        }
        live_paints.reverse();
        if scrolls.is_empty() {
            mark_redundant_layers(&mut layers, background, frame.scale);
        }
        let mut masks = vec![None; scopes.len()];
        for (layer, scope) in &mut layers {
            let Some(scope) = *scope else { continue };
            if layer.bounds.width <= 0.0 || layer.bounds.height <= 0.0 {
                continue;
            }
            let shapes = scopes[scope].as_ref();
            let needs_mask = |shapes| !inside_clip_interiors(shapes, layer.bounds, frame.scale);
            let samples = match shapes {
                [outer, inner] => [
                    needs_mask(std::slice::from_ref(outer)),
                    needs_mask(std::slice::from_ref(inner)),
                ],
                _ => [needs_mask(shapes), false],
            };
            if samples == [false, false] {
                continue;
            }
            if masks[scope].is_none() {
                masks[scope] = Some(renderer.window_clip_masks(shapes, frame.scale)?);
            }
            // A quad entirely inside one of the two clips only samples
            // the other mask. Quads still share the same material.
            layer.clip_samples = if masks[scope].as_ref()?.second.is_some() {
                samples
            } else {
                [true, false]
            };
        }
        let layers = layers
            .into_iter()
            .map(|(mut layer, scope)| {
                // Keep layers of a clipped scope in the same material. The
                // per-instance flag still skips sampling for interior quads.
                if layer.bounds.width > 0.0 && layer.bounds.height > 0.0 {
                    layer.mask = scope.and_then(|scope| masks[scope].clone());
                }
                layer
            })
            .collect();
        Some(WindowComposition {
            layers,
            scrolls,
            animating,
            live_paints,
        })
    }

    pub(crate) fn plain_window(root: &Node) -> bool {
        root.properties.keys().all(|name| {
            matches!(
                name,
                "background"
                    | "width"
                    | "height"
                    | "x"
                    | "y"
                    | "opacity"
                    | "enabled"
                    | "visible"
                    | "title"
                    | "default-font"
                    | "default-font-family"
                    | "default-font-size"
                    | "default-font-weight"
                    | "default-font-italic"
                    | "color-scheme"
                    | "accent-color"
                    // Native insets affect the prepared child bounds only.
                    | "__safe-area-left"
                    | "__safe-area-top"
                    | "__safe-area-right"
                    | "__safe-area-bottom"
                    | "min-width"
                    | "min-height"
                    | "max-width"
                    | "max-height"
            )
        })
    }

    pub(crate) fn window_opaque_rectangles(
        root: &Node,
        layout: &LayoutNode,
        scale: f32,
        max_instances: usize,
    ) -> Option<Vec<WindowLayer>> {
        if layout.allows_overflow() || !Self::plain_window(root) {
            return None;
        }
        let mut layers = Vec::new();
        collect_window_rectangles(root, layout, layout.clip, scale, max_instances, &mut layers)?;
        if layers.len() < MIN_INSTANCES {
            return None;
        }
        if layers
            .iter()
            .any(|layer| matches!(layer.source, WindowLayerSource::CoveredSolid { .. }))
        {
            // A rectangle on an exact pixel boundary has full coverage.
            // Submit both kinds in one ordered draw when coverage is needed.
            for layer in &mut layers {
                if let WindowLayerSource::Solid(color) = &layer.source {
                    *layer = WindowLayer::covered_solid(layer.bounds, *color, scale);
                }
            }
        }
        Some(layers)
    }

    pub(crate) fn window_image_quads(
        renderer: &mut Renderer,
        root: &Node,
        layout: &LayoutNode,
        scale: f32,
    ) -> Result<Option<WindowImageBatch>, String> {
        let (group, layout, scrolling) =
            match (root.children.as_slice(), layout.children.as_slice()) {
                ([group], [item])
                    if item.visible && WindowLayers::is_unpainted_viewport(group, item) =>
                {
                    (group, item, true)
                }
                ([group], [item])
                    if item.visible && Renderer::is_unpainted_container(group, item) =>
                {
                    (group, item, false)
                }
                _ => (root, layout, false),
            };
        if !(MIN_IMAGE_INSTANCES..=MAX_IMAGE_INSTANCES).contains(&group.children.len())
            || scale < 1.0
            || !Self::plain_window(root)
            || layout.allows_overflow()
            || layout.child_clip_shape().is_some()
        {
            return Ok(None);
        }
        // A sole transformed child inherits the window's rectangular clip.
        // A positive axis transform preserves it as the local rectangular scissor.
        let transform = CanvasTransform::from_coefficients(layout.world_transform().coefficients())
            .then(xrack_layout::Transform2D::from_coefficients([
                scale, 0.0, 0.0, scale, 0.0, 0.0,
            ]));
        let viewport = if matches!(item_paint(group), ItemPaint::ScrollView) {
            layout.scroll_viewport(xrack_runtime::Orientation::Vertical)
        } else {
            layout.bounds
        };
        let clip = layout.clip.intersect(viewport);
        if !crate::image::supports_quad_transform(transform)
            || !crate::image::quad_edges_are_pixel_aligned(clip, transform)
        {
            return Ok(None);
        }
        if scrolling
            && let Some(batch) =
                renderer.retained_scroll_image_batch(group, layout, transform, clip, scale, &[0])?
        {
            return Ok(Some(batch));
        }
        let Some([sx, sy]) = transform.axis_scales() else {
            return Ok(None);
        };
        let [tx, ty] = transform.translation();
        let mut batch = WindowQuads {
            atlas: None,
            quads: Vec::with_capacity(group.children.len()),
            leading_solids: Vec::new(),
            image_count: 0,
            opacities: Vec::new(),
            fractional_edges: Vec::new(),
            transform,
            clip,
            scale,
        };
        let complete = batch.collect(renderer, group, layout, 8)?;
        renderer.images.flush_batch_uploads(&mut renderer.canvas)?;
        let Some(atlas) = batch.atlas.filter(|_| {
            complete && batch.image_count > 0 && batch.quads.len() >= MIN_IMAGE_INSTANCES
        }) else {
            return Ok(None);
        };
        for quad in &mut batch.quads {
            quad.x0 = quad.x0 * sx + tx;
            quad.x1 = quad.x1 * sx + tx;
            quad.y0 = quad.y0 * sy + ty;
            quad.y1 = quad.y1 * sy + ty;
        }
        Ok(Some(WindowImageBatch::Visible {
            atlas,
            quads: batch.quads,
            image_count: batch.image_count,
            opacities: batch.opacities,
            fractional_edges: batch.fractional_edges,
            scale,
            // the painter composites an isolated image through a hard scissor
            // when its scissor transform is translational.
            hard_clip: sx == 1.0 && sy == 1.0,
        }))
    }

    pub(crate) fn new(renderer: &Renderer, clip: Rect, scale: f32) -> Self {
        Self {
            transform: canvas_transform(&renderer.canvas),
            clip,
            scale,
            viewport_label_masks: false,
            collect_surfaces: false,
            first: None,
            rest: Vec::new(),
        }
    }

    pub(crate) fn reserve(&mut self, count: usize) {
        self.rest.reserve_exact(count.saturating_sub(1));
    }

    pub(crate) fn push(&mut self, item: Primitive<'a>) {
        if self.first.is_none() {
            self.first = Some(item);
        } else {
            self.rest.push(item);
        }
    }

    /// A group that needs its own painter leaves the pending draw order intact.
    pub(crate) fn try_append(&mut self, append: impl FnOnce(&mut Self) -> bool) -> bool {
        let had_first = self.first.is_some();
        let len = self.rest.len();
        if append(self) {
            return true;
        }
        self.rest.truncate(len);
        if !had_first {
            self.first = None;
        }
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    pub(crate) fn submit(&mut self, renderer: &mut Renderer) -> Result<(), String> {
        let Some(first) = self.first.take() else {
            return Ok(());
        };
        debug_assert_eq!(self.transform, canvas_transform(&renderer.canvas));
        if self.rest.is_empty() && !matches!(first, Primitive::SquareRun(_)) {
            return renderer.draw_primitive(first);
        }
        let can_batch =
            renderer.display_batching && !renderer.retained_layers.vectors.opacity_passthrough;
        // A homogeneous rectangle run is already in submission order.
        // Borrow its solids instead of moving every large primitive through
        // the mixed-command iterator. Keep fractional coverage and masks on
        // the ordinary path.
        if can_batch
            && self.rest.len() >= 63
            && let Primitive::Rectangle(head) = &first
            && !head.uses_mask()
            && self
                .rest
                .iter()
                .all(|p| matches!(p,Primitive::Rectangle(r) if !r.uses_mask()))
        {
            let mut rectangles = Vec::with_capacity(self.rest.len() + 1);
            rectangles.push(*head);
            for primitive in &self.rest {
                if let Primitive::Rectangle(r) = primitive {
                    rectangles.push(*r);
                }
            }
            self.rest.clear();
            return renderer.draw_rectangle_batch(&mut rectangles, self.scale, self.clip);
        }
        // A mask miss can split the run. Keep small lists on the regular
        // batch path, where splitting often costs an extra draw.
        const MIN_CROPPED_RUNS: usize = 16;
        let crop_glyphs = self.rest.len() + 1 >= MIN_CROPPED_RUNS;
        let image_quads = can_batch && crate::image::supports_quad_transform(self.transform);
        let mut previous = batch_order(&first);
        let mixed = image_quads
            && self.rest.len() >= 3
            && self.rest.iter().any(|item| {
                let order = batch_order(item);
                let interleaved = order < previous;
                previous = order;
                interleaved
            });
        let first = if mixed {
            self.rest.insert(0, first);
            reorder_disjoint(&mut self.rest, self.transform, self.scale);
            None
        } else {
            Some(first)
        };
        let mut items = first.into_iter().chain(self.rest.drain(..)).peekable();
        let mut rectangles = Vec::new();

        while let Some(item) = items.next() {
            match item {
                Primitive::OpacityBackground(background) if can_batch => {
                    rectangles.push(background);
                    while let Some(Primitive::OpacityBackground(next)) = items.peek() {
                        rectangles.push(*next);
                        items.next();
                    }
                    renderer.draw_opacity_backgrounds(&mut rectangles, self.scale);
                }
                Primitive::Rectangle(rectangle) if can_batch => {
                    if rectangles.capacity() == 0
                        && matches!(items.peek(), Some(Primitive::Rectangle(_)))
                    {
                        rectangles.reserve_exact(items.size_hint().0.min(256) + 1);
                    }
                    rectangles.push(rectangle);
                    extend_rectangles(&mut rectangles, &mut items);
                    renderer.draw_rectangle_batch(&mut rectangles, self.scale, self.clip)?;
                }
                Primitive::SquareRun(mut run) if can_batch => {
                    extend_rectangles(&mut run, &mut items);
                    renderer.draw_rectangle_batch(&mut run, self.scale, self.clip)?;
                }
                item @ (Primitive::Image { quad: Some(_), .. } | Primitive::Icon { .. })
                    if image_quads =>
                {
                    let order = batch_order(&item);
                    if items.peek().is_none_or(|next| batch_order(next) != order) {
                        renderer.draw_primitive(item)?;
                        continue;
                    }
                    let Some(first) =
                        renderer.prepare_image_quad(&item, self.clip, self.transform)?
                    else {
                        renderer.draw_primitive(item)?;
                        continue;
                    };
                    let mut quads = Vec::new();
                    while let Some(next) = items.peek() {
                        if batch_order(next) != order {
                            break;
                        }
                        let Some(quad) =
                            renderer.prepare_image_quad(next, self.clip, self.transform)?
                        else {
                            break;
                        };
                        if first.0 != quad.0 {
                            break;
                        }
                        quads.push(quad.1);
                        items.next();
                    }
                    renderer.images.flush_batch_uploads(&mut renderer.canvas)?;
                    if quads.is_empty() {
                        renderer.draw_primitive(item)?;
                    } else {
                        quads.insert(0, first.1);
                        renderer.draw_image_batch(first.0, quads);
                    }
                }
                item @ Primitive::Label { .. }
                    if image_quads && matches!(items.peek(), Some(Primitive::Label { .. })) =>
                {
                    renderer.draw_label_batch(
                        item,
                        &mut items,
                        self.transform,
                        self.viewport_label_masks,
                        DEFERRED_LABEL_PASSES,
                    )?;
                }
                item @ Primitive::Text {
                    cell_clip: Some(_), ..
                } if can_batch => {
                    renderer.draw_clipped_text_batch(
                        item,
                        &mut items,
                        self.transform,
                        self.scale,
                        crop_glyphs,
                    )?;
                }
                Primitive::Text {
                    origin,
                    text,
                    paint,
                    cell_clip: None,
                    ..
                } if can_batch => {
                    if !matches!(items.peek(), Some(Primitive::Text { paint: next, cell_clip: None, .. }) if std::ptr::eq(paint, *next))
                    {
                        renderer.draw_primitive(Primitive::Text {
                            origin,
                            text,
                            paint,
                            cell_clip: None,
                            cell_fonts: None,
                        })?;
                        continue;
                    }
                    let mut lines = vec![(origin, text)];
                    while let Some(Primitive::Text {
                        origin,
                        text,
                        paint: next,
                        cell_clip: None,
                        ..
                    }) = items.peek()
                    {
                        if !std::ptr::eq(paint, *next) {
                            break;
                        }
                        lines.push((*origin, *text));
                        items.next();
                    }
                    if !renderer.draw_glyph_batch(&lines, paint, None)? {
                        renderer.draw_text_lines(lines, paint)?;
                    }
                }
                item => renderer.draw_primitive(item)?,
            }
        }
        Ok(())
    }
}

fn collect_window_rectangles(
    parent: &Node,
    layout: &LayoutNode,
    clip: Rect,
    scale: f32,
    max_instances: usize,
    layers: &mut Vec<WindowLayer>,
) -> Option<()> {
    for (_, node, item) in layout.paint_entries(parent) {
        if !item.visible || node.scene_texture_only() {
            continue;
        }
        if let Some(rectangle) = Solid::from_node(node, item, scale) {
            if rectangle.visible() {
                if layers.len() == max_instances || !contains_rect(clip, rectangle.square_bounds()?)
                {
                    return None;
                }
                // Reserve only after the window really produced a run.
                // Mixed windows usually reject this path at the first item.
                if layers.len() == MIN_INSTANCES && layers.capacity() == layers.len() {
                    let estimate = layout.paint_entry_count().min(max_instances).min(4096);
                    layers.reserve_exact(estimate.saturating_sub(layers.len()));
                }
                layers.push(rectangle.window_opaque_layer(clip, scale)?);
            }
        } else if Renderer::is_unpainted_group(node, item)
            && !item.allows_overflow()
            && item.child_clip_shape().is_none()
        {
            // Transparent groups add their rectangular clip to child layout.
            // The flattened draw inherits the same window scissor as its parent.
            collect_window_rectangles(node, item, clip, scale, max_instances, layers)?;
        } else {
            return None;
        }
    }
    Some(())
}
