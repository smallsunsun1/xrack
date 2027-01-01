//! Collect window layers, clip their contents, and discard covered regions.

use super::*;

impl PendingSurface<'_> {
    pub(crate) fn paint(
        mut self,
        renderer: &mut Renderer,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let mut paint = |renderer: &mut Renderer| {
            renderer.paint(
                self.node,
                self.layout,
                &mut self.path,
                frame,
                self.in_layout,
            )
        };
        if let Some(clip) = self.viewport_clip {
            renderer.paint_group(clip, 1.0, paint)
        } else {
            paint(renderer)
        }
    }
}

impl<'a> WindowLayers<'a> {
    pub(super) fn collect_children(
        &mut self,
        renderer: &mut Renderer,
        node: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
    ) -> Option<()> {
        for (index, child, item) in layout.paint_entries(node) {
            if !item.visible
                || child.opacity() == 0.0
                || crate::is_window_overlay(child.kind)
                || matches!(
                    item_paint(child),
                    ItemPaint::Part(
                        PartPaint::ProgressTrack
                            | PartPaint::ProgressFill
                            | PartPaint::ScrollTrack
                            | PartPaint::ScrollThumb
                    )
                )
            {
                continue;
            }
            let depth = self.path.len();
            self.path.extend_from_slice(index.as_slice());
            let collected = self.collect(renderer, child, item, frame, clip, index.in_layout(node));
            self.path.truncate(depth);
            collected?;
        }
        Some(())
    }

    pub(super) fn collect(
        &mut self,
        renderer: &mut Renderer,
        node: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
        in_layout: bool,
    ) -> Option<()> {
        if node.scene_texture_only() {
            return Some(());
        }
        let order = self.layers.len() + self.pending.len();
        if order + self.capsule_layers >= MAX_INSTANCES
            || layout.has_ancestor_clip_chain() != clip.mask.is_some()
            || clip.fractional && node.boolean("cache-rendering-hint", false)
        {
            return None;
        }
        if self.allow_scroll_batch
            && clip.mask.is_none()
            && !layout.allows_overflow()
            && layout.child_clip_shape().is_none()
            && (MIN_IMAGE_INSTANCES..=MAX_IMAGE_INSTANCES).contains(&node.children.len())
            && Self::is_unpainted_viewport(node, layout)
        {
            if self.scroll_batch_count == MAX_SCROLL_BATCHES {
                return None;
            }
            let viewport = layout.scroll_viewport(xrack_runtime::Orientation::Vertical);
            let bounds = viewport.intersect(layout.clip);
            let rect = clip.rect.map_or(bounds, |clip| bounds.intersect(clip));
            if !crate::pixel_aligned(rect, frame.scale) {
                return None;
            }
            self.pending.push((
                order,
                PendingLayer::ScrollingImages {
                    node,
                    layout,
                    path: self.path.clone(),
                    in_layout,
                    clip: rect,
                },
            ));
            self.scroll_batch_count += 1;
            return Some(());
        }
        if matches!(item_paint(node), ItemPaint::Progress(_)) {
            return self.collect_progress(node, layout, frame, clip);
        }
        if clip.mask.is_none()
            && let Some((bounds, color)) =
                crate::rectangle::Solid::from_node(node, layout, frame.scale)
                    .and_then(crate::rectangle::Solid::plain_layer)
        {
            let bounds = clip.rect.map_or(bounds, |clip| bounds.intersect(clip));
            self.layers.push((WindowLayer::solid(bounds, color), None));
            return Some(());
        }
        let visible = clip
            .rect
            .map_or(layout.clip, |clip| clip.intersect(layout.clip));
        // A pure background matching the clear color does not need an
        // atlas tile or a surface texture. Keep collecting its clipped children.
        let clear_panel = order == 0
            && !node.children.is_empty()
            && node.opacity() == 1.0
            && node.color(Prop::BACKGROUND) == Some(self.background)
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && crate::rectangle::plain_surface(node, layout);
        if !clear_panel {
            if order + self.capsule_layers + 9 <= MAX_INSTANCES
                && let Some(panel) = RoundedPanel::from_node(node, layout, frame.scale)
                && crate::pixel_aligned(visible, frame.scale)
                && let Some(parts) = renderer.rectangle_batches.window_panel(
                    (
                        &renderer.instance,
                        &renderer.device,
                        &renderer.queue,
                        renderer.backend,
                    ),
                    panel,
                    frame.scale,
                )
            {
                self.layers.extend(parts.map(|mut layer| {
                    if !contains_rect(visible, layer.bounds) {
                        layer.crop(visible);
                    }
                    (layer, clip.mask)
                }));
            } else if let Some(mut layer) =
                renderer.cached_window_layer(node, layout, &self.path, in_layout, frame)
            {
                if !contains_rect(visible, layer.bounds) {
                    crop_cached_window_layer(
                        &mut layer,
                        visible,
                        frame.scale,
                        clip.mask.is_some(),
                    )?;
                }
                let complete = !layer.surface_only || node.children.is_empty();
                self.layers.push((layer, clip.mask));
                if complete {
                    return Some(());
                }
            } else if Renderer::exact_masked_group(node, layout, frame) && passive_content(node) {
                let content = layout.bounds.intersect(visible);
                if content.width > 0.0 && content.height > 0.0 {
                    self.pending.push((
                        order,
                        PendingLayer::Opacity {
                            node,
                            layout,
                            path: self.path.clone(),
                            in_layout,
                            clip: visible,
                            mask: clip.mask,
                        },
                    ));
                }
                return Some(());
            } else if Renderer::can_cache_window_surface(node, layout, frame.scale) {
                if clip
                    .rect
                    .is_some_and(|clip| !contains_rect(clip, layout.bounds))
                {
                    return None;
                }
                self.pending.push((
                    order,
                    PendingLayer::Surface(PendingSurface {
                        node,
                        layout,
                        path: self.path.clone(),
                        in_layout,
                        mask: clip.mask,
                        live: false,
                        viewport_clip: None,
                    }),
                ));
                if node.children.is_empty() {
                    return Some(());
                }
            } else if !Renderer::is_unpainted_group(node, layout)
                && !Self::is_unpainted_viewport(node, layout)
            {
                return None;
            }
        }

        if layout.allows_overflow() {
            return None;
        }
        // A pixel-aligned scissor can be applied by trimming the child quads.
        let viewport = if matches!(item_paint(node), ItemPaint::ScrollView) {
            layout.scroll_viewport(xrack_runtime::Orientation::Vertical)
        } else {
            layout.bounds
        };
        let content = viewport.intersect(layout.clip);
        let rect = clip.rect.map_or(content, |clip| content.intersect(clip));
        let shape = layout.child_clip_shape();
        let rounded_scope = clip.mask.is_some() || shape.is_some();
        let pixel_aligned = crate::pixel_aligned(rect, frame.scale);
        if frame.scale < 1.0
            || !pixel_aligned && !(fractional_window_composition() && rounded_scope)
        {
            return None;
        }
        let mut fractional = clip.fractional || !pixel_aligned;
        let mask = if let Some(shape) = shape {
            let shape_aligned = crate::pixel_aligned(shape.bounds, frame.scale);
            if !fractional_window_composition() && !shape_aligned {
                return None;
            }
            fractional |= !shape_aligned;
            let mut shapes = clip
                .mask
                .map_or_else(Vec::new, |scope| self.scopes[scope].to_vec());
            shapes.push(shape);
            self.scopes.push(shapes.into());
            Some(self.scopes.len() - 1)
        } else {
            clip.mask
        };
        self.collect_children(
            renderer,
            node,
            layout,
            frame,
            WindowClip {
                rect: Some(rect),
                mask,
                fractional,
            },
        )
    }

    pub(super) fn is_unpainted_viewport(node: &Node, layout: &LayoutNode) -> bool {
        matches!(
            item_paint(node),
            ItemPaint::Flickable | ItemPaint::ScrollView
        ) && node.opacity() == 1.0
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && node.list_view().metrics.is_none()
            && layout.table.is_none()
            && node.scroll_target().is_none()
            && !node.has_scroll_parts()
            && layout.scroll_bars(node).next().is_none()
            && node.properties.keys().all(|name| {
                matches!(
                    name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "opacity"
                        | "visible"
                        | "enabled"
                        | "clip"
                        | "layout-direction"
                        | "content-width"
                        | "content-height"
                        | "interactive"
                        | "flick-direction"
                        | "mouse-drag-pan-enabled"
                        | "horizontal-scroll-bar-policy"
                        | "vertical-scroll-bar-policy"
                        | "reserve-scroll-bar-space"
                        | "transform-origin-x"
                        | "transform-origin-y"
                        | "transform-scale"
                        | "transform-scale-x"
                        | "transform-scale-y"
                        | "transform-rotation"
                )
            })
    }

    fn collect_progress(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
    ) -> Option<()> {
        let bounds = layout.bounds;
        let viewport = clip
            .rect
            .map_or(layout.clip, |clip| layout.clip.intersect(clip));
        let raster = crate::retained_layers::logical_bounds(
            crate::retained_layers::device_bounds(bounds, frame.scale),
            frame.scale,
        );
        let visible = viewport.intersect(raster);
        if node.opacity() != 1.0
            || !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.allows_overflow()
            || frame.scale < 1.0
            || [bounds.x, bounds.x + bounds.width]
                .into_iter()
                .any(|x| (x * frame.scale).fract() != 0.0)
            || !crate::pixel_aligned(visible, frame.scale)
            || !node.properties.keys().all(|name| {
                matches!(
                    name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "opacity"
                        | "visible"
                        | "enabled"
                        | "layout-direction"
                        | "progress"
                        | "minimum"
                        | "maximum"
                        | "animated"
                        | "indeterminate"
                        | "track-color"
                        | "color"
                        | "min-width"
                        | "max-width"
                        | "min-height"
                        | "max-height"
                        | "preferred-width"
                        | "preferred-height"
                        | "horizontal-stretch"
                        | "vertical-stretch"
                )
            })
        {
            return None;
        }
        let content = viewport.intersect(bounds);
        if content.width <= 0.0 || content.height <= 0.0 {
            return Some(());
        }
        // A horizontal cut can affect how the path painter treats a soft
        // vertical scissor. Keep that combination on its general path.
        if content.width != bounds.width
            && [content.y, content.y + content.height]
                .into_iter()
                .any(|y| (y * frame.scale).fract() != 0.0)
        {
            return None;
        }
        let top = bounds.y * frame.scale;
        let bottom = (bounds.y + bounds.height) * frame.scale;
        let cut_top = content.y > bounds.y;
        let cut_bottom = content.y + content.height < bounds.y + bounds.height;
        // Integer cuts are applied to the composed quad. For a remaining
        // soft edge, retain one device pixel of scissor intrusion on the
        // opposite side to keep coverage active in the tile. Deeper cuts
        // share the same tile and only change the subsequent quad crop.
        let clip_y = if cut_top && !cut_bottom && bottom.fract() != 0.0 {
            let top = top.floor() + 1.0;
            [top / frame.scale, (bottom - top) / frame.scale]
        } else if cut_bottom && !cut_top && top.fract() != 0.0 {
            let bottom = bottom.ceil() - 1.0;
            [bounds.y, (bottom - top) / frame.scale]
        } else {
            [bounds.y, bounds.height]
        };
        let state = xrack_runtime::indicator_state(node)?;
        let phase = frame
            .indicator_phase
            .filter(|_| layout.enabled && node.boolean("animated", true));
        let fill =
            xrack_layout::progress_fill_bounds(bounds, layout.layout_direction, state, phase);
        let track_color = color(crate::range::progress_track_color(frame.theme, node));
        let fill_color = color(crate::range::indicator_foreground(
            frame.theme,
            node,
            layout.enabled,
        ));
        for (bounds, tint) in [(bounds, track_color), (fill, fill_color)] {
            if bounds.width <= 0.0 || tint.a == 0.0 {
                continue;
            }
            crate::rectangle::RectangleBatches::capsule_template_width(bounds, frame.scale)?;
            let order = self.layers.len() + self.pending.len();
            if order + self.capsule_layers + 3 > MAX_INSTANCES {
                return None;
            }
            self.pending.push((
                order,
                PendingLayer::Capsule {
                    bounds,
                    tint,
                    clip: visible,
                    clip_y,
                    mask: clip.mask,
                },
            ));
            self.capsule_layers += 2;
        }
        self.animating |= phase.is_some()
            && matches!(state, xrack_runtime::IndicatorState::Indeterminate)
            && fill.width > 0.0
            && fill.height > 0.0
            && fill_color.a > 0.0;
        Some(())
    }
}

pub(crate) fn fractional_window_composition() -> bool {
    false
}

pub(super) fn crop_cached_window_layer(
    layer: &mut WindowLayer,
    clip: Rect,
    scale: f32,
    rounded_scope: bool,
) -> Option<()> {
    if scale >= 1.0 && crate::pixel_aligned(clip, scale) {
        layer.crop(clip);
        return Some(());
    }
    if !fractional_window_composition()
        || !rounded_scope
        || scale < 1.0
        || !matches!(&layer.source, WindowLayerSource::Texture(_))
    {
        return None;
    }
    // Preserve the boundary pixel for the compositor's coverage calculation.
    let device = crate::retained_layers::device_bounds(clip, scale);
    let raster = crate::retained_layers::logical_bounds(device, scale);
    layer.crop(raster);
    layer.edge_clip = Some(
        layer
            .edge_clip
            .map_or(clip, |current| current.intersect(clip)),
    );
    Some(())
}

pub(crate) fn contains_rect(clip: Rect, bounds: Rect) -> bool {
    bounds.x >= clip.x
        && bounds.y >= clip.y
        && bounds.x + bounds.width <= clip.x + clip.width
        && bounds.y + bounds.height <= clip.y + clip.height
}

pub(super) fn mark_redundant_layers(
    layers: &mut [(WindowLayer, Option<usize>)],
    background: UiColor,
    scale: f32,
) {
    let mut clear_prefix = (background.0 & 255) == 255;
    let clear = color(background);
    for (layer, _) in layers.iter_mut() {
        if !(layer.bounds.width > 0.0 && layer.bounds.height > 0.0) {
            continue;
        }
        if clear_prefix
            && match &layer.source {
                WindowLayerSource::Solid(fill) => {
                    [fill.r, fill.g, fill.b] == [clear.r, clear.g, clear.b]
                }
                WindowLayerSource::TintedAlpha { tint, .. } => *tint == background.0 >> 8,
                WindowLayerSource::Texture(_) | WindowLayerSource::CoveredSolid { .. } => false,
            }
        {
            layer.bounds.width = 0.0;
        } else {
            clear_prefix = false;
        }
    }

    let mut occluders = [Rect::default(); MAX_OCCLUDERS];
    let mut count = 0;
    let area = |rect: Rect| rect.width * rect.height;
    let min_area = MIN_OCCLUDER_PIXELS / (scale * scale);
    // Keep the layer owners even when their draws are culled so their
    // textures remain ready when the covering rectangle moves away.
    for (layer, scope) in layers.iter_mut().rev() {
        if !(layer.bounds.width > 0.0 && layer.bounds.height > 0.0) {
            continue;
        }
        if occluders[..count]
            .iter()
            .any(|&cover| contains_rect(cover, layer.bounds))
        {
            layer.bounds.width = 0.0;
            continue;
        }
        if scope.is_some()
            || !matches!(&layer.source, WindowLayerSource::Solid(fill) if fill.a == 1.0)
            || area(layer.bounds) < min_area
        {
            continue;
        }
        if count < MAX_OCCLUDERS {
            occluders[count] = layer.bounds;
            count += 1;
        } else if let Some(smallest) = occluders
            .iter_mut()
            .min_by(|a, b| area(**a).total_cmp(&area(**b)))
            && area(layer.bounds) > area(*smallest)
        {
            *smallest = layer.bounds;
        }
    }
}

pub(super) fn inside_clip_interiors(shapes: &[RoundedClip], bounds: Rect, scale: f32) -> bool {
    // Leave a device pixel around the draw for the clip's soft edge.
    // The two central strips of a rounded rectangle have full coverage.
    let inset = bounds.inset(-1.0 / scale);
    shapes.iter().all(|shape| {
        let [tl, tr, br, bl] = shape.radii;
        let top = tl.max(tr);
        let bottom = bl.max(br);
        let left = tl.max(bl);
        let right = tr.max(br);
        let bounds = shape.bounds;
        let horizontal = Rect::new(
            bounds.x,
            bounds.y + top,
            bounds.width,
            bounds.height - top - bottom,
        );
        let vertical = Rect::new(
            bounds.x + left,
            bounds.y,
            bounds.width - left - right,
            bounds.height,
        );
        contains_rect(horizontal, inset) || contains_rect(vertical, inset)
    })
}
