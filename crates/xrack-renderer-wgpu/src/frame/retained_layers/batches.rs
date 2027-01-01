//! Batch compatible opacity groups, transient rectangles, and atlas draws.

use super::*;

impl Renderer {
    pub(crate) fn plan_opacity_atlas_for_rectangles(
        &self,
        bounds: impl Iterator<Item = Rect>,
        scale: f32,
    ) -> Option<RectangleOpacityAtlasPlan> {
        let limit = self.opacity_atlas_limit();
        let mut demand = OpacityDemand::default();
        for bounds in bounds {
            let raster = device_bounds(bounds, scale);
            let (width, height) = (raster.width as u32, raster.height as u32);
            if opacity_tile_fits(width, height, limit) {
                demand.record(width, height);
            }
        }
        if demand.groups < 2 {
            return None;
        }
        let edge = demand.atlas_edge(0, 0, limit);
        let pixels = u64::from(edge) * u64::from(edge);
        let atlas = self.retained_layers.opacity_atlas.as_ref();
        let available = atlas.is_none_or(|atlas| !atlas.cleared);
        Some(RectangleOpacityAtlasPlan {
            edge,
            covers_batch: demand.pixels <= pixels
                && available
                && (atlas.is_some_and(|atlas| atlas.texture.width() >= edge)
                    || pixels * 4 <= self.opacity_atlas_replacement_budget()),
        })
    }

    pub(crate) fn can_capture_transient_rectangles(&self, scale: f32) -> bool {
        scale >= 1.0
            && !cfg!(any(target_os = "ios", target_os = "android"))
            && !self.retained_layers.opacity_atlas_disabled
            && self.can_retain_layer(scale)
            && !self.retained_layers.vectors.opacity_passthrough
    }

    fn reserve_transient_rectangle(
        &mut self,
        rectangle: crate::rectangle::Solid,
        scale: f32,
    ) -> Option<OpacityRectangle> {
        let (clip, opacity) = rectangle.opacity_capture();
        let device = device_bounds(clip, scale);
        let [width, height] = [device.width as u32, device.height as u32];
        let Some(atlas) = self.retained_layers.opacity_atlas.as_mut() else {
            return None;
        };
        let edge = atlas.texture.width();
        if !opacity_tile_fits(width, height, edge) {
            return None;
        }
        self.retained_layers.opacity_demand.record(width, height);
        let Some((x, y)) = atlas.allocate_slot(width as usize, height as usize) else {
            return None;
        };
        let raster = logical_bounds(device, scale);
        let tile =
            OpacityTilePlacement::new(atlas.image, edge, scale, raster, [x as u32, y as u32]);
        atlas.last_frame = self.retained_layers.frame_number;
        Some(OpacityRectangle {
            tile,
            rectangle,
            clip,
            opacity,
        })
    }

    pub(crate) fn draw_transient_rectangles(
        &mut self,
        rectangles: &mut Vec<crate::rectangle::Solid>,
        scale: f32,
        plan: Option<&RectangleOpacityAtlasPlan>,
    ) -> Result<(), String> {
        if rectangles.is_empty() {
            return Ok(());
        }
        if let Some(plan) = plan
            && self
                .retained_layers
                .opacity_atlas
                .as_ref()
                .is_none_or(|atlas| !atlas.cleared && atlas.texture.width() < plan.edge)
        {
            self.create_opacity_atlas(plan.edge);
        }
        let mut tiles = Vec::new();
        for rectangle in rectangles.drain(..) {
            if let Some(tile) = self.reserve_transient_rectangle(rectangle, scale) {
                tiles.push(tile);
                continue;
            }
            self.draw_transient_rectangle_tiles(&mut tiles)?;
            rectangle.draw(&mut self.canvas);
        }
        self.draw_transient_rectangle_tiles(&mut tiles)
    }

    fn draw_transient_rectangle_tiles(
        &mut self,
        rectangles: &mut Vec<OpacityRectangle>,
    ) -> Result<(), String> {
        let Some(first) = rectangles.first().map(|rectangle| rectangle.tile) else {
            return Ok(());
        };
        if !self.record_opacity_tiles(first, |renderer| {
            for rectangle in rectangles.iter() {
                let tile = rectangle.tile;
                renderer.position_capture_tile(tile);
                let clip = tile.raster;
                renderer
                    .canvas
                    .scissor(clip.x, clip.y, clip.width, clip.height);
                rectangle.rectangle.draw_unfaded(&mut renderer.canvas);
            }
            Ok(())
        })? {
            for rectangle in rectangles.drain(..) {
                rectangle.rectangle.draw(&mut self.canvas);
            }
            return Ok(());
        }
        for rectangle in rectangles.drain(..) {
            self.draw_opacity_tile(rectangle.tile, rectangle.clip, rectangle.opacity, false);
        }
        Ok(())
    }

    fn is_plain_opacity_group(node: &Node, item: &LayoutNode, scale: f32) -> bool {
        let opacity = node.opacity();
        if node.kind != xrack_runtime::ItemKind::Rectangle
            || !(0.0 < opacity && opacity < 1.0)
            || node.children.is_empty()
            || !item.visible
            || node.scene_texture_only()
            || !shadow::nonempty(item.bounds.intersect(item.clip))
            || !Self::plain_paint_group(node, item)
            || item.has_ancestor_clip_chain()
            || item.allows_overflow()
            || !item.local_transform().is_identity()
        {
            return false;
        }
        if item.child_clip_shape().is_some() {
            return passive_content(node);
        }
        let Some(tint) = node.color("background") else {
            return !node.properties.contains_key("background");
        };
        let radii = xrack_layout::corner_radii(node, item.bounds);
        radii == [0.0; 4]
            || (contains_rect(item.clip, item.bounds)
                && crate::rectangle::Solid::capture_background(
                    item.bounds,
                    item.clip,
                    radii,
                    tint,
                    scale,
                )
                .is_some())
    }

    fn is_direct_opacity_child(child: &Node, placed: &LayoutNode) -> bool {
        child.opacity() == 1.0
            && child.children.is_empty()
            && placed.local_transform().is_identity()
            && !placed.has_ancestor_clip_chain()
            && placed.child_clip_shape().is_none()
            && !placed.allows_overflow()
            && placed.table_pane_clip().is_none()
    }

    pub(crate) fn is_batchable_opacity_group(node: &Node, item: &LayoutNode, scale: f32) -> bool {
        Self::is_plain_opacity_group(node, item, scale)
            && (item.child_clip_shape().is_some()
                || item.paint_entries(node).all(|(_, child, placed)| {
                    if !placed.visible || child.opacity() == 0.0 || child.scene_texture_only() {
                        return true;
                    }
                    Self::is_direct_opacity_child(child, placed)
                        && match item_paint(child) {
                            ItemPaint::Rectangle => {
                                child.color("background").is_some()
                                    && crate::rectangle::plain_surface(child, placed)
                            }
                            ItemPaint::Image { animated: false } => {
                                Self::is_plain_image(child, placed)
                            }
                            ItemPaint::Label => Self::is_plain_label(child, placed),
                            _ => false,
                        }
                }))
    }

    pub(crate) fn draw_window_opacity_groups(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<bool, String> {
        if !(MIN_OPACITY_GROUP_BATCH..=MAX_OPACITY_GROUP_BATCH)
            .contains(&layout.paint_entry_count())
            || !self.display_batching
            || self.rectangle_batches.disabled
            || !self.can_capture_transient_rectangles(frame.scale)
            || frame.damage.is_some()
            || frame
                .transitions
                .is_some_and(crate::StackTransitions::is_active)
            || !DisplayList::plain_window(root)
            || layout.has_ancestor_clip_chain()
            || layout.child_clip_shape().is_some()
            || layout.allows_overflow()
            || canvas_transform(&self.canvas).translation() != [0.0, 0.0]
        {
            return Ok(false);
        }
        let mut groups = Vec::with_capacity(layout.paint_entry_count());
        for (index, node, item) in layout.paint_entries(root) {
            if !item.visible
                || node.opacity() == 0.0
                || node.scene_texture_only()
                || !shadow::nonempty(item.bounds.intersect(item.clip))
            {
                continue;
            }
            if !Self::is_plain_opacity_group(node, item, frame.scale) {
                return Ok(false);
            }
            groups.push((index, node, item, index.in_layout(root)));
        }
        self.draw_opacity_group_batch(&groups, None, &mut Vec::new(), frame)
    }

    /// Paint a run of opacity groups into disjoint atlas slots in one
    /// display list. The destination still composites each group as a unit.
    pub(crate) fn draw_opacity_group_batch(
        &mut self,
        children: &[(PaintPath, &Node, &LayoutNode, bool)],
        parent_hint: Option<(&Node, &LayoutNode)>,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<bool, String> {
        let scale = frame.scale;
        if children.len() < MIN_OPACITY_GROUP_BATCH || !self.can_capture_transient_rectangles(scale)
        {
            return Ok(false);
        }
        let transform = canvas_transform(&self.canvas);
        let limit = self.opacity_atlas_limit();
        let mut demand = OpacityDemand::default();
        let mut groups = Vec::with_capacity(children.len());
        for &(index, node, item, in_layout) in children {
            let clip = item.bounds.intersect(item.clip);
            let device = device_bounds(clip, scale);
            let [width, height] = [device.width as u32, device.height as u32];
            if !opacity_tile_fits(width + 2, height + 2, limit) {
                return Ok(false);
            }
            demand.record(width + 2, height + 2);
            groups.push((index, node, item, clip, device, node.opacity(), in_layout));
        }
        let existing = self.retained_layers.opacity_atlas.as_ref();
        let in_use = existing.is_some_and(|atlas| atlas.cleared);
        let existing_edge = existing.map_or(0, |atlas| atlas.texture.width());
        let mut estimate = self.retained_layers.previous_opacity_demand;
        if !in_use
            && estimate.groups == 0
            && let Some((parent, parent_layout)) = parent_hint
            && parent.children.len() > children.len()
        {
            // Reserve for later runs separated by other painters, even on
            // the first frame when there is no demand history.
            for (_, node, item) in parent_layout.paint_entries(parent) {
                if Self::is_batchable_opacity_group(node, item, scale) {
                    let device = device_bounds(item.bounds.intersect(item.clip), scale);
                    let width = device.width as u32 + 2;
                    let height = device.height as u32 + 2;
                    if opacity_tile_fits(width, height, limit) {
                        estimate.record(width, height);
                    }
                }
            }
        }
        let edge = if in_use {
            existing_edge
        } else {
            existing_edge
                .max(demand.atlas_edge(0, 0, limit))
                .max(estimate.atlas_edge(0, 0, limit))
        };
        if u64::from(edge) * u64::from(edge) * 4 > self.opacity_atlas_replacement_budget() {
            return Ok(false);
        }
        // Rebuild the packing from committed sizes so a failed placement
        // cannot reserve slots needed by the ordinary painter.
        let mut packing = Atlas::new(edge as usize, edge as usize);
        let committed = existing
            .filter(|atlas| atlas.cleared)
            .map_or(&[][..], |atlas| atlas.allocations.as_slice());
        let mut allocations = Vec::with_capacity(committed.len() + groups.len());
        for &(width, height) in committed {
            if packing.add_rect(width, height).is_none() {
                return Ok(false);
            }
        }
        allocations.extend_from_slice(committed);
        let atlas_clip = Rect::new(0.0, 0.0, edge as f32 / scale, edge as f32 / scale);
        let mut primitives = Vec::with_capacity(groups.len());
        let mut tiles = Vec::with_capacity(groups.len());
        let mut clipped_groups = Vec::new();
        let mut clipped_labels = Vec::new();
        for (index, node, item, clip, device, opacity, in_layout) in groups {
            // The transparent margin is disjoint from the other tiles even
            // when the source rectangle's antialias fringe crosses an edge.
            let size = (device.width as usize + 2, device.height as usize + 2);
            let Some((x, y)) = packing.add_rect(size.0, size.1) else {
                // Include this run when sizing the atlas for the next frame.
                self.retained_layers.opacity_demand.merge(demand);
                return Ok(false);
            };
            allocations.push(size);
            let position = [x as u32 + 1, y as u32 + 1];
            let slot = tiles.len();
            let raster = logical_bounds(device, scale);
            tiles.push((position, raster, clip, opacity));
            let dx = position[0] as f32 / scale - raster.x;
            let dy = position[1] as f32 / scale - raster.y;
            let moved = |rect: Rect| Rect::new(rect.x + dx, rect.y + dy, rect.width, rect.height);
            if let Some(shape) = item.child_clip_shape() {
                // Keep the original clip on the prefix. Trailing labels can
                // be submitted together after the other draws in their slots.
                let start = clipped_labels.len();
                let mut order = item.paint_entries(node);
                let child_limit = loop {
                    let Some((_, child, placed)) = order.next_back() else {
                        break 0;
                    };
                    let clip = placed.bounds.intersect(placed.clip).intersect(raster);
                    let interior = shape.contains_rect(clip.inset(-1.0 / scale));
                    let label = (node.stack_view().swipe_preview.is_none()
                        && placed.visible
                        && !child.scene_texture_only()
                        && matches!(item_paint(child), ItemPaint::Label)
                        && shadow::nonempty(clip)
                        && interior)
                        .then(|| {
                            self.display_label_at(
                                child,
                                placed,
                                moved(placed.bounds),
                                moved(clip),
                                frame.theme,
                                scale,
                            )
                        })
                        .flatten();
                    let Some(mut label) = label else {
                        break if clipped_labels.len() == start {
                            usize::MAX
                        } else {
                            order.count() + 1
                        };
                    };
                    if let crate::Primitive::Label { capture_slot, .. } = &mut label {
                        *capture_slot = Some(slot);
                    }
                    clipped_labels.push(label);
                };
                clipped_labels[start..].reverse();
                clipped_groups.push(ClippedOpacityGroup {
                    slot,
                    path: index,
                    node,
                    layout: item,
                    shape,
                    in_layout,
                    children: 0..child_limit,
                });
                continue;
            }
            if node.properties.contains_key("background") {
                let radii = xrack_layout::corner_radii(node, item.bounds);
                let clip = if radii == [0.0; 4] {
                    item.clip.intersect(raster)
                } else {
                    // Preserve the room for the rounded antialias fringe.
                    // Packing leaves a transparent device pixel around each slot.
                    item.clip
                };
                let Some(rect) = node.color("background").and_then(|tint| {
                    crate::rectangle::Solid::capture_background(
                        moved(item.bounds),
                        moved(clip),
                        radii,
                        tint,
                        scale,
                    )
                }) else {
                    return Ok(false);
                };
                let primitive = if rect.rounded() {
                    crate::Primitive::OpacityBackground(rect)
                } else {
                    crate::Primitive::Rectangle(rect)
                };
                primitives.push((slot, primitive));
            }
            for (path, child, placed) in item.paint_entries(node) {
                if !placed.visible || child.opacity() == 0.0 || child.scene_texture_only() {
                    continue;
                }
                if !Self::is_direct_opacity_child(child, placed)
                    || placed.bounds.x < raster.x
                    || placed.bounds.y < raster.y
                    || placed.bounds.x + placed.bounds.width > raster.x + raster.width
                    || placed.bounds.y + placed.bounds.height > raster.y + raster.height
                {
                    return Ok(false);
                }
                let bounds = moved(placed.bounds);
                let clip = moved(placed.clip.intersect(raster));
                let primitive = match item_paint(child) {
                    ItemPaint::Label => {
                        self.display_label_at(child, placed, bounds, clip, frame.theme, scale)
                    }
                    ItemPaint::Rectangle => {
                        let radii = xrack_layout::corner_radii(child, placed.bounds);
                        if radii != [0.0; 4] {
                            // The leaf can inherit a tight fractional clip
                            // from its card. Preserve its path scissor.
                            if !crate::rectangle::plain_surface(child, placed) {
                                return Ok(false);
                            }
                            child
                                .color("background")
                                .map(|tint| crate::Primitive::RoundedSurface {
                                    bounds,
                                    clip: bounds.intersect(clip),
                                    radii,
                                    tint: crate::color(tint),
                                })
                        } else {
                            let mut translated = placed.clone();
                            translated.bounds = bounds;
                            translated.clip = clip;
                            crate::rectangle::Solid::from_node(child, &translated, scale)
                                .map(crate::Primitive::Rectangle)
                        }
                    }
                    ItemPaint::Image { animated: false } => {
                        let mut translated = placed.clone();
                        translated.bounds = bounds;
                        translated.clip = clip;
                        let in_layout = path.direct_index().is_none() && path.in_layout(node);
                        self.display_image(child, &translated, in_layout, scale, transform, false)
                    }
                    _ => None,
                };
                let Some(primitive) = primitive else {
                    return Ok(false);
                };
                primitives.push((slot, primitive));
            }
        }
        if primitives.is_empty() && clipped_groups.is_empty() {
            return Ok(false);
        }
        // Atlas slots (including their fringes) are disjoint. Group runs by
        // material when doing so preserves the order inside every slot.
        if primitives.windows(2).all(|pair| {
            pair[0].0 != pair[1].0 || batch_order(&pair[0].1) <= batch_order(&pair[1].1)
        }) {
            primitives.sort_by_key(|(_, primitive)| batch_order(primitive));
        }
        let mut list = DisplayList::new(self, atlas_clip, scale);
        for (slot, mut primitive) in primitives {
            if let crate::Primitive::Label { capture_slot, .. } = &mut primitive {
                *capture_slot = Some(slot);
            }
            list.push(primitive);
        }
        let mut label_list = DisplayList::new(self, atlas_clip, scale);
        for label in clipped_labels {
            label_list.push(label);
        }
        if self
            .retained_layers
            .opacity_atlas
            .as_ref()
            .is_none_or(|atlas| atlas.texture.width() < edge)
        {
            self.create_opacity_atlas(edge);
        }
        let Some(atlas) = self.retained_layers.opacity_atlas.as_mut() else {
            return Ok(false);
        };
        if atlas.texture.width() != edge {
            return Ok(false);
        }
        let image = atlas.image;
        let tile =
            |position, raster| OpacityTilePlacement::new(image, edge, scale, raster, position);
        let first = tile(tiles[0].0, tiles[0].1);
        if !self.record_opacity_tiles(first, |renderer| {
            renderer.canvas.reset();
            renderer.canvas.scale(scale, scale);
            std::mem::swap(
                &mut renderer.rectangle_batches,
                &mut renderer.retained_layers.capture_rectangles,
            );
            let recorded = list.submit(renderer).and_then(|()| {
                // A leading image may share the rounded outline. Paint the
                // surfaces below those images before recording the shared batch.
                let mut rounded_image = None;
                let mut rounded_tiles = Vec::new();
                let can_batch_images = true;
                for group in clipped_groups.iter_mut().filter(|_| can_batch_images) {
                    let (position, raster, _, _) = tiles[group.slot];
                    let placement = tile(position, raster);
                    let Some((image, image_tile)) =
                        renderer.prepare_opacity_group_image(group, placement, atlas_clip)?
                    else {
                        continue;
                    };
                    debug_assert!(rounded_image.is_none_or(|previous| previous == image));
                    rounded_image = Some(image);
                    rounded_tiles.push(image_tile);
                    group.children.start = 1;
                    group.children.end = group
                        .children
                        .end
                        .min(group.layout.paint_entries(group.node).count());
                    if group.node.properties.contains_key("background") {
                        renderer.canvas.save();
                        renderer.canvas.translate(
                            placement.offset.x - raster.x,
                            placement.offset.y - raster.y,
                        );
                        let depth = path.len();
                        path.extend_from_slice(group.path.as_slice());
                        let result = renderer.with_paint_context(group.node, |renderer| {
                            renderer.paint_group(raster, 1.0, |renderer| {
                                renderer.replay_captured_surface(
                                    ItemRef {
                                        node: group.node,
                                        layout: group.layout,
                                    },
                                    path,
                                    frame,
                                    group.in_layout,
                                )
                            })
                        });
                        path.truncate(depth);
                        renderer.canvas.restore();
                        result?;
                    }
                }
                if let Some(image) = rounded_image {
                    renderer.images.flush_batch_uploads(&mut renderer.canvas)?;
                    renderer.draw_image_batch(image, rounded_tiles);
                }
                // The slots do not overlap. The remaining draws retain their
                // original order and per-child coverage within each slot.
                for group in clipped_groups {
                    if group.children.start == 1 && group.children.is_empty() {
                        continue;
                    }
                    let (position, raster, _, _) = tiles[group.slot];
                    renderer.position_capture_tile(tile(position, raster));
                    let depth = path.len();
                    path.extend_from_slice(group.path.as_slice());
                    let result = renderer.with_paint_context(group.node, |renderer| {
                        renderer.paint_group(raster, 1.0, |renderer| {
                            if group.children.start == 0 {
                                renderer.paint_element_prefix(
                                    group.node,
                                    group.layout,
                                    path,
                                    frame,
                                    group.in_layout,
                                    group.children.end,
                                )
                            } else {
                                renderer.with_rounded_clip(group.shape, |renderer| {
                                    renderer.paint_children(
                                        group.node,
                                        group.layout,
                                        path,
                                        frame,
                                        group.children,
                                    )
                                })
                            }
                        })
                    });
                    path.truncate(depth);
                    result?;
                }
                if !label_list.is_empty() {
                    renderer.canvas.reset();
                    renderer.canvas.scale(scale, scale);
                    label_list.submit(renderer)?;
                }
                renderer
                    .rectangle_batches
                    .upload_capture_palette(&mut renderer.canvas)
            });
            std::mem::swap(
                &mut renderer.rectangle_batches,
                &mut renderer.retained_layers.capture_rectangles,
            );
            recorded
        })? {
            return Ok(false);
        }
        if let Some(atlas) = self.retained_layers.opacity_atlas.as_mut() {
            atlas.slots = packing;
            atlas.allocations = allocations;
            atlas.last_frame = self.retained_layers.frame_number;
        }
        self.retained_layers.opacity_demand.merge(demand);
        for (position, raster, clip, opacity) in tiles {
            self.draw_opacity_tile(tile(position, raster), clip, opacity, false);
        }
        Ok(true)
    }

    fn prepare_opacity_group_image(
        &mut self,
        group: &ClippedOpacityGroup<'_>,
        tile: OpacityTilePlacement,
        atlas_clip: Rect,
    ) -> Result<Option<(ImageId, image::RoundedImageTile)>, String> {
        let Some((path, node, layout)) = group.layout.paint_entries(group.node).next() else {
            return Ok(None);
        };
        let shape = group.shape;
        if group.children.is_empty()
            || group.node.stack_view().swipe_preview.is_some()
            || !layout.visible
            || node.scene_texture_only()
            || !matches!(item_paint(node), ItemPaint::Image { animated: false })
            || !contains_rect(layout.clip, shape.bounds)
            || !contains_rect(tile.raster, shape.bounds)
        {
            return Ok(None);
        }
        let in_layout = path.direct_index().is_none() && path.in_layout(group.node);
        let Some(plain) = image::PlainImage::from_node(node, layout, in_layout) else {
            return Ok(None);
        };
        let Some(asset) = plain.asset() else {
            return Ok(None);
        };
        let offset = Point {
            x: tile.offset.x - tile.raster.x,
            y: tile.offset.y - tile.raster.y,
        };
        let moved = |rect: Rect| {
            Rect::new(
                rect.x + offset.x,
                rect.y + offset.y,
                rect.width,
                rect.height,
            )
        };
        let bounds = moved(layout.bounds);
        let shape = RoundedClip {
            bounds: moved(shape.bounds),
            ..shape
        };
        let transform = canvas_transform(&self.canvas);
        self.images.batch_rounded_image(
            &self.device,
            &mut self.canvas,
            image::ImageQuad {
                asset: &asset,
                bounds,
                clip: atlas_clip,
                coverage: image::QuadBounds::Antialiased {
                    clip: shape.bounds,
                    dpi: tile.scale,
                    opacity: 1.0,
                },
                rounded_clip: Some(shape),
                presentation: plain.presentation(asset.size(), false),
                transform,
            },
        )
    }

    pub(super) fn record_opacity_tile(
        &mut self,
        tile: OpacityTilePlacement,
        capture_clip: Rect,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<bool, String> {
        self.record_opacity_tiles(tile, |renderer| {
            renderer.position_capture_tile(tile);
            renderer.paint_group(capture_clip, 1.0, draw)
        })
    }

    fn position_capture_tile(&mut self, tile: OpacityTilePlacement) {
        self.canvas.reset();
        self.canvas.scale(tile.scale, tile.scale);
        self.canvas
            .translate(tile.offset.x - tile.raster.x, tile.offset.y - tile.raster.y);
    }

    pub(super) fn record_opacity_tiles(
        &mut self,
        tile: OpacityTilePlacement,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<bool, String> {
        let Some(atlas) = self.retained_layers.opacity_atlas.as_mut() else {
            return Ok(false);
        };
        let was_pending = atlas.pending;
        let clear = !atlas.cleared;
        atlas.pending = true;
        atlas.cleared = true;
        let recorded = self.with_capture_canvas(|renderer| {
            if !was_pending {
                renderer.canvas.set_size(tile.edge, tile.edge, tile.scale);
                renderer.images.begin_frame();
                renderer
                    .retained_layers
                    .capture_rectangles
                    .begin_frame(false);
            }
            if clear {
                renderer.canvas.reset();
                renderer
                    .canvas
                    .clear_rect(0, 0, tile.edge, tile.edge, Color::rgba(0, 0, 0, 0));
            }
            draw(renderer)
        });
        match recorded {
            Err(error) => {
                self.submit_opacity_atlas();
                Err(error)
            }
            Ok(None) => {
                if let Some(atlas) = &mut self.retained_layers.opacity_atlas {
                    atlas.pending = was_pending;
                    atlas.cleared = !clear;
                }
                Ok(false)
            }
            Ok(Some(())) => Ok(true),
        }
    }

    pub(super) fn draw_opacity_tile(
        &mut self,
        tile: OpacityTilePlacement,
        clip: Rect,
        opacity: f32,
        antialias: bool,
    ) {
        let raster = tile.raster;
        let mut path = Path::new();
        path.rect(raster.x, raster.y, raster.width, raster.height);
        let extent = tile.edge as f32 / tile.scale;
        let mut paint = Paint::image(
            tile.image,
            raster.x - tile.offset.x,
            raster.y - tile.offset.y,
            extent,
            extent,
            0.0,
            opacity,
        );
        paint.set_anti_alias(antialias);
        if raster == clip {
            self.canvas.fill_path(&path, &paint);
        } else {
            self.canvas.save();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            self.canvas.fill_path(&path, &paint);
            self.canvas.restore();
        }
        if self
            .retained_layers
            .opacity_atlas
            .as_ref()
            .is_some_and(|atlas| atlas.image == tile.image)
        {
            self.retained_layers.opacity_atlas_stats.groups += 1;
        }
    }

    pub(super) fn opacity_atlas_replacement_budget(&self) -> u64 {
        let previous = self
            .retained_layers
            .opacity_atlas
            .as_ref()
            .map_or(0, |atlas| {
                u64::from(atlas.texture.width()) * u64::from(atlas.texture.height()) * 4
            });
        let used = self.retained_layers.resident_bytes() - previous;
        self.retained_layers.budget.saturating_sub(used)
    }
}
