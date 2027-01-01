//! Visit children in paint order and coalesce passive row and image content.

use super::*;

impl Renderer {
    pub(super) fn paint_children(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        child_range: std::ops::Range<usize>,
    ) -> Result<(), String> {
        if frame.damage.is_none()
            && let Some(drawing) =
                self.fractional_canvas_drawing_range(node, layout, child_range.clone())
        {
            self.paint_children(node, layout, path, frame, child_range.start..drawing.start)?;
            let end = drawing.end;
            self.paint_canvas_composite_group(|renderer| {
                renderer.paint_children(node, layout, path, frame, drawing)
            })?;
            return self.paint_children(node, layout, path, frame, end..child_range.end);
        }
        let paint = item_paint(node);
        if matches!(paint, ItemPaint::RangeSlider)
            && Node::RANGE_HANDLE_PARTS
                .into_iter()
                .any(|kind| node.control_part(kind).is_some())
        {
            return self.paint_custom_range_thumbs(node, layout, path, frame);
        }
        if node.has_progress_parts() {
            self.paint_progress_parts(node, layout, path, frame)?;
        }
        let PaintFrame {
            transitions,
            scale,
            theme,
            ..
        } = frame;
        let bounds = layout.bounds;
        let is_layout = xrack_layout::is_layout(node.kind);
        let slide = transitions.and_then(|transitions| transitions.at(path));
        let slide_viewport = bounds.intersect(layout.clip);
        if let Some(slide) = slide {
            let frozen_input = Interaction::default();
            let frozen = PaintFrame {
                input: &frozen_input,
                scale,
                theme,
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            for (page, offset, visible, cacheable) in slide.outgoing_layers() {
                let clip = slide.slice(bounds, visible).intersect(slide_viewport);
                if clip.width <= 0.0 || clip.height <= 0.0 {
                    continue;
                }
                self.canvas.save();
                self.canvas
                    .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                let result = self.paint_stack_layer(
                    page,
                    bounds,
                    slide.displacement(bounds, offset),
                    frozen,
                    cacheable,
                );
                self.canvas.restore();
                result?;
            }
        }
        let preview = node
            .stack_view()
            .swipe_preview
            .as_ref()
            .and_then(|preview| preview.page.as_ref());
        let motion = if node.kind == ItemKind::StackView && bounds.width > 0.0 {
            frame
                .input
                .system_back_offset(path)
                .zip(preview)
                .map(|(x, (slot, _))| {
                    (
                        *slot,
                        (-x / bounds.width).clamp(-1.0, 1.0),
                        xrack_runtime::Orientation::Horizontal,
                    )
                })
        } else {
            frame.input.swipe_page_motion(path)
        };
        let swipe_offset = motion
            .zip(preview)
            .zip(layout.swipe_preview.as_deref())
            .filter(|(((slot, _, _), (preview_slot, _)), item)| {
                slot == preview_slot && item.visible
            });
        let swipe_offset = if let Some((((_, fraction, orientation), (_, page)), item)) =
            swipe_offset
            && slide.is_none()
        {
            let (x, y) = match orientation {
                xrack_runtime::Orientation::Horizontal => (bounds.width, 0.0),
                xrack_runtime::Orientation::Vertical => (0.0, bounds.height),
            };
            let preview_input = Interaction::default();
            let frozen = PaintFrame {
                input: &preview_input,
                transitions: None,
                indicator_phase: None,
                ..frame
            };
            let fraction_to_page = fraction.signum() - fraction;
            self.canvas.save();
            self.canvas.intersect_scissor(
                slide_viewport.x,
                slide_viewport.y,
                slide_viewport.width,
                slide_viewport.height,
            );
            self.canvas
                .translate(x * fraction_to_page, y * fraction_to_page);
            let result = self.paint(page, item, &mut Vec::new(), frozen, is_layout);
            self.canvas.restore();
            result?;
            Some(Point {
                x: -x * fraction,
                y: -y * fraction,
            })
        } else {
            None
        };
        let thumb = if matches!(paint, ItemPaint::Toggle(ToggleStyle::Switch)) {
            layout.children_in_paint_order(node).find(|(_, child, _)| {
                matches!(item_paint(child), ItemPaint::Part(PartPaint::SwitchThumb))
            })
        } else {
            None
        };
        let thumb_index = thumb.map(|(index, _, _)| index);
        let offset = slide
            .map(|slide| slide.displacement(bounds, slide.incoming_offset()))
            .or(swipe_offset);
        let cull_clipped_children = matches!(
            paint,
            ItemPaint::Container(ContainerPaint::Vertical)
                | ItemPaint::ScrollView
                | ItemPaint::Flickable
        ) && layout.paint_entry_count() >= 32
            && offset.is_none();
        let clipped = |child: &Node, item: &LayoutNode| {
            !item.allows_overflow()
                && is_clipped_out(item.bounds, item.clip)
                && (child.can_skip_clipped_layout_group()
                    // Styled text has no outer shadow. Keep retained layers
                    // on the ordinary painter so they remain tracked.
                    || matches!(item_paint(child), ItemPaint::StyledText)
                        && child.opacity() == 1.0
                        && !child.boolean(Prop::CACHE_RENDERING_HINT, false))
        };
        let selected = frame
            .damage
            .and_then(|damage| damage.replay)
            .filter(|_| !self.using_capture_canvas())
            .map(|replay| {
                replay
                    .get(path.as_slice())
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            });
        let children =
            layout
                .paint_entries_trimming_edges(node, cull_clipped_children, |child, item| {
                    !item.visible || clipped(child, item)
                })
                .filter(|(path, _, _)| thumb_index.is_none() || path.direct_index() != thumb_index)
                .chain(thumb.map(|(index, child, item)| {
                    (xrack_layout::PaintPath::Child([index]), child, item)
                }))
                .take(if selected.is_some() {
                    0
                } else {
                    child_range.end
                })
                .skip(child_range.start)
                .map(|(path, child, item)| (path, child, item, path.in_layout(node), false))
                .chain(selected.into_iter().flatten().filter_map(|child| {
                    let path = child.path;
                    Some((
                        path,
                        node.at_path(path.as_slice())?,
                        layout.at_path(path.as_slice())?,
                        path.in_layout(node),
                        child.flush_before,
                    ))
                }))
                .filter(|(_, child, _, _, _)| child.kind != ItemKind::ControlBackground);
        // The color-atlas shader does not inherit the canvas's global alpha.
        let transform = canvas_transform(&self.canvas);
        let fractional_canvas_capture = self
            .canvas_composite_target
            .as_ref()
            .is_some_and(|target| target.has_fractional_viewport());
        let axis_aligned = !fractional_canvas_capture
            && offset.is_none()
            && (self.can_cache_on_main_canvas() || self.using_capture_canvas())
            && !self.retained_layers.vectors.opacity_passthrough
            && has_pixel_aligned_scale(transform, scale);
        let plain_canvas =
            axis_aligned && transform.translation() == [0.0, 0.0] && !self.using_capture_canvas();
        let rounded_batch = axis_aligned && !self.rectangle_batches.disabled;
        let square_batch = plain_canvas && rounded_batch;
        let mut prepare_opacity_for = plain_canvas.then_some((node, layout));
        let batch_images = !fractional_canvas_capture
            && self.display_batching
            && offset.is_none()
            && self.can_cache_on_main_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && image::supports_quad_transform(transform);
        let batch_groups = batch_images && !transitions.is_some_and(StackTransitions::is_active);
        let plain_table_row = self.display_batching
            && plain_canvas
            && matches!(paint, ItemPaint::TableRow)
            && self.text.text_scale() <= 1.0;
        let batch_list_rows = batch_groups
            && square_batch
            && node.kind == ItemKind::ListView
            && frame.damage.is_none()
            && layout.child_clip_shape().is_none()
            && !layout.has_ancestor_clip_chain()
            && self.text.text_scale() <= 1.;
        let batch_table_rows = batch_groups
            && plain_canvas
            && !cfg!(any(target_os = "android", target_os = "ios"))
            && matches!(paint, ItemPaint::TableView)
            && layout.table.is_some()
            && layout.child_clip_shape().is_none()
            && self.text.text_scale() <= 1.0
            && frame.damage.is_none();
        let resizing_row = batch_table_rows
            .then(|| frame.input.table_resize_row(path))
            .flatten();
        let row_enabled = layout.enabled;
        let cell_paint = std::cell::OnceCell::new();
        let batch_clip = if layout.allows_overflow() {
            layout.clip
        } else {
            layout.clip.intersect(bounds)
        };
        // Keep offscreen cache captures complete during a window repaint.
        let damage = frame.damage.filter(|_| !self.using_capture_canvas());
        if batch_images
            && damage.is_none()
            && !self.using_capture_canvas()
            && matches!(
                node.kind,
                ItemKind::Window | ItemKind::Rectangle | ItemKind::Camera2D
            )
            && child_range.start == 0
            && child_range.end >= layout.paint_entry_count()
            && self.paint_sprite_group(node, layout, batch_clip, transform, scale)?
        {
            return Ok(());
        }
        let mut display = DisplayList::new(self, batch_clip, scale);
        if batch_list_rows
            && let Some(first) = node.children.first().and_then(|row| row.children.first())
        {
            // Reserve for the materialized viewport only. Background plus
            // caption is common and avoids reallocating a large Primitive array.
            let per_row = if first.children.is_empty() { 1 } else { 2 };
            display.reserve(node.children.len().min(256) * per_row);
        } else if square_batch
            && damage.is_none()
            && node.children.len() >= 16
            && node
                .children
                .first()
                .is_some_and(|child| child.kind == ItemKind::CustomItem)
        {
            display.reserve(node.children.len().min(512));
        }
        // Once the list itself has consumed the clear, none of its row
        // descendants can be the surface skipped by replay_background.
        display.collect_surfaces = damage.is_none()
            && frame.cleared_background.is_none_or(|clear| {
                clear.surface.is_none() || clear.covers(node) && batch_list_rows
            });
        let row_address = if batch_list_rows && display.collect_surfaces {
            self.row_paint.begin_list(node)
        } else {
            None
        };
        // Cropped glyph quads can replace a band scissor when its only
        // enclosing scissor is the full device-pixel viewport.
        display.viewport_label_masks = batch_images
            && ((path.is_empty()
                && matches!(paint, ItemPaint::Window)
                && DisplayList::plain_window(node))
                || (batch_list_rows && plain_canvas))
            && damage.is_none()
            && layout.child_clip_shape().is_none()
            && batch_clip.scaled(scale)
                == Rect::new(
                    0.0,
                    0.0,
                    self.canvas.width() as f32,
                    self.canvas.height() as f32,
                );
        let batch_opacity_groups = batch_groups
            && plain_canvas
            && frame.damage.is_none()
            && !self.rectangle_batches.disabled
            && self.can_capture_transient_rectangles(scale)
            && !layout.has_ancestor_clip_chain()
            && layout.child_clip_shape().is_none()
            && !layout.allows_overflow();
        let depth = path.len();
        let mut children = children.peekable();
        let mut opacity_run = Vec::new();
        while let Some((i, node, layout, in_layout, flush_before)) = children.next() {
            if flush_before {
                display.submit(self)?;
            }
            // Hidden branches emit no commands and cannot break a batch.
            if !layout.visible
                || node.scene_texture_only()
                || is_window_overlay(node.kind)
                || matches!(
                    item_paint(node),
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
            // An offscreen container between retained items can also be
            // skipped when it cannot change an existing batch boundary.
            if cull_clipped_children && display.is_empty() && clipped(node, layout) {
                continue;
            }
            if damage.is_some_and(|rect| {
                node.opacity() != 0.0
                    && !window_damage::intersects_damage(node, layout, frame, rect)
            }) {
                // Keep disjoint runs separate when the skipped node was a
                // paint barrier in the full frame.
                display.submit(self)?;
                continue;
            }
            // MLIR has certified a passive rectangle repeat. Keep the
            // prepared sibling order and reject live unsupported brushes
            // or clips before joining the existing GPU instance stream.
            if square_batch
                && damage.is_none()
                && node.is_instance_fill()
                && let Some(mut rect) = rectangle::Solid::from_node(node, layout, scale)
                && rect.collect_square(batch_clip, scale)
            {
                if rect.visible() {
                    rect.planned = true;
                    display.push(Primitive::Rectangle(rect));
                    self.display_batch_stats.planned_fill_instances += 1;
                }
                continue;
            }
            if batch_opacity_groups && Self::is_batchable_opacity_group(node, layout, scale) {
                display.submit(self)?;
                opacity_run.push((i, node, layout, in_layout));
                while opacity_run.len() < retained_layers::MAX_OPACITY_GROUP_BATCH {
                    let Some((index, child, item, in_layout, _)) =
                        children.next_if(|(_, child, item, _, flush)| {
                            !*flush && Self::is_batchable_opacity_group(child, item, scale)
                        })
                    else {
                        break;
                    };
                    opacity_run.push((index, child, item, in_layout));
                }
                if self.draw_opacity_group_batch(&opacity_run, prepare_opacity_for, path, frame)? {
                    opacity_run.clear();
                } else {
                    if let Some((parent, parent_layout)) = prepare_opacity_for.take() {
                        self.prepare_opacity_atlas_for_children(parent, parent_layout, frame)?;
                    }
                    for (index, child, item, in_layout) in opacity_run.drain(..) {
                        path.extend_from_slice(index.as_slice());
                        let result = self.paint(child, item, path, frame, in_layout);
                        path.truncate(depth);
                        result?;
                    }
                }
                continue;
            }
            if batch_list_rows && layout.enabled == row_enabled {
                path.extend_from_slice(i.as_slice());
                let collected = !frame.input.is_hovered(path)
                    && display.try_append(|display| {
                        self.collect_list_row(
                            node,
                            layout,
                            display,
                            theme,
                            row_address,
                            i.direct_index(),
                        )
                    });
                path.truncate(depth);
                if collected {
                    self.display_batch_stats.list_rows += 1;
                    continue;
                }
            }
            if batch_table_rows
                && layout.enabled == row_enabled
                && (resizing_row.is_none() || resizing_row != node.row_key)
            {
                path.extend_from_slice(i.as_slice());
                let collected = display.try_append(|display| {
                    self.collect_passive_table_row(node, layout, path, frame, &cell_paint, display)
                });
                path.truncate(depth);
                if collected {
                    continue;
                }
            }
            if square_batch
                && damage.is_none()
                && matches!(node.kind, ItemKind::CustomItem | ItemKind::Rectangle)
                && let Some((leaf, placed)) = Self::clipped_native_leaf(node, layout, scale)
                && self.collect_native_leaf(leaf, placed, scale, &mut display)?
            {
                continue;
            }
            if rounded_batch
                && let Some(rectangle) =
                    rectangle::Solid::from_node_with_capture_clip(node, layout, scale, false)
                && (rectangle.rounded()
                    || square_batch && rectangle.collect_square(batch_clip, scale))
            {
                if rectangle.visible() {
                    display.push(Primitive::Rectangle(rectangle));
                }
                continue;
            }
            if batch_images
                && let Some(image) =
                    self.display_image(node, layout, in_layout, scale, transform, false)
            {
                display.push(image);
                continue;
            }
            if batch_images && let Some(label) = self.display_label(node, layout, theme, scale) {
                display.push(label);
                continue;
            }
            // A flat sprite layer is eligible before the generic collector
            // flattens the whole group into independent image primitives.
            if batch_groups
                && damage.is_none()
                && node.kind == ItemKind::Rectangle
                && crate::frame::sprites::Cache::candidate(node, layout)
                && !self.using_capture_canvas()
                && !layout.has_ancestor_clip_chain()
                && layout.child_clip_shape().is_none()
                && !layout.allows_overflow()
                && Self::is_unpainted_group(node, layout)
                && !self.render_graph.requires_scope(node)
            {
                display.submit(self)?;
                if self.paint_sprite_group(node, layout, batch_clip, transform, scale)? {
                    continue;
                }
            }
            if square_batch
                && batch_groups
                && self.subtree_geometry
                && damage.is_none()
                && node.kind == ItemKind::Rectangle
                && node.children.len() >= 4
                && display.collect_surfaces
                && !self.canvas.has_batch_root()
                && !layout.has_ancestor_clip_chain()
                && !layout.allows_overflow()
            {
                path.extend_from_slice(i.as_slice());
                let result = self.paint_mixed_tree(node, layout, path, frame, &mut display);
                path.truncate(depth);
                if result? {
                    continue;
                }
            }
            if batch_groups
                && !self.render_graph.requires_scope(node)
                && display.try_append(|display| {
                    // Bound the repeated work when a deep group eventually
                    // contains an element that needs the general painter.
                    self.collect_group_primitives(node, layout, display, square_batch, theme, 6)
                })
            {
                continue;
            }
            if plain_table_row && layout.enabled == row_enabled {
                path.extend_from_slice(i.as_slice());
                let collected =
                    self.append_table_cell(node, layout, path, frame, &cell_paint, &mut display);
                path.truncate(depth);
                if collected {
                    continue;
                }
            }
            if let Some((parent, parent_layout)) = prepare_opacity_for {
                let opacity = node.opacity();
                if 0.0 < opacity && opacity < 1.0 {
                    self.prepare_opacity_atlas_for_children(parent, parent_layout, frame)?;
                    prepare_opacity_for = None;
                }
            }
            display.submit(self)?;
            path.extend_from_slice(i.as_slice());
            let result = if let Some(offset) = offset {
                self.canvas.save();
                self.canvas.intersect_scissor(
                    slide_viewport.x,
                    slide_viewport.y,
                    slide_viewport.width,
                    slide_viewport.height,
                );
                self.canvas.translate(offset.x, offset.y);
                let result = self.paint(node, layout, path, frame, in_layout);
                self.canvas.restore();
                result
            } else {
                self.paint(node, layout, path, frame, in_layout)
            };
            path.truncate(depth);
            result?;
        }
        display.submit(self)
    }

    fn collect_passive_table_row<'a>(
        &self,
        item: &'a Node,
        layout: &'a LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        cell_paint: &'a std::cell::OnceCell<text::CellPaint>,
        display: &mut DisplayList<'a>,
    ) -> bool {
        // Leave row chrome and custom delegates on the ordinary painter.
        let [row] = item.children.as_slice() else {
            return false;
        };
        let [row_layout] = layout.children.as_slice() else {
            return false;
        };
        if !matches!(item_paint(item), ItemPaint::ListRow)
            || !matches!(item_paint(row), ItemPaint::TableRow)
            || item.boolean("selected", false)
            || item.boolean("current", false)
            || frame.input.is_hovered(path)
            || !item
                .properties
                .keys()
                .all(|key| matches!(key, "selected" | "current" | "row-header-text"))
            || !row.properties.keys().all(|key| key == "row-header-text")
            || !row_layout.visible
            || row_layout.enabled != layout.enabled
            || !layout.local_transform().is_identity()
            || !row_layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || row_layout.table_pane_clip().is_some()
            || layout.has_ancestor_clip_chain()
            || row_layout.has_ancestor_clip_chain()
        {
            return false;
        }
        path.push(0);
        let collected = row_layout
            .children_in_paint_order(row)
            .all(|(index, cell, item)| {
                if !item.visible || item.clip.width <= 0.0 || item.clip.height <= 0.0 {
                    return true;
                }
                if item.enabled != layout.enabled {
                    return false;
                }
                path.push(index);
                let collected =
                    self.append_table_cell(cell, item, path, frame, cell_paint, display);
                path.pop();
                collected
            });
        path.pop();
        collected
    }

    fn append_table_cell<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        path: &[usize],
        frame: PaintFrame<'_>,
        row_paint: &'a std::cell::OnceCell<text::CellPaint>,
        display: &mut DisplayList<'a>,
    ) -> bool {
        if !matches!(item_paint(node), ItemPaint::Cell { tree: false })
            || !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.has_ancestor_clip_chain()
            || layout.allows_overflow()
            || !node.properties.keys().all(|name| {
                matches!(
                    name,
                    "text" | "horizontal-alignment" | "enabled" | "editable"
                )
            })
            || frame.input.is_focused(path)
            || frame.input.editor_active(path)
            || frame.input.table_cell_editing(path)
        {
            return false;
        }
        let Some(text) = node.text(Prop::TEXT).filter(|text| !text.is_empty()) else {
            return false;
        };
        let area = xrack_layout::text_editor_viewport(node, layout.bounds);
        let clip = area.intersect(layout.clip);
        if clip.width <= 0.0 || clip.height <= 0.0 {
            // A viewport can expose cell padding without exposing any text.
            // An empty pixel-aligned scissor emits nothing and leaves the
            // neighboring rows in the same glyph batch.
            return pixel_aligned(area, frame.scale) && pixel_aligned(layout.clip, frame.scale);
        }
        // The desktop text batch checks fractional scissor coverage and
        // retains per-run clipping for glyphs near the edges.
        if cfg!(any(target_os = "android", target_os = "ios"))
            && !(pixel_aligned(area, frame.scale) && pixel_aligned(clip, frame.scale))
        {
            return false;
        }
        let text::CellPaint { paint, fonts } = row_paint.get_or_init(|| {
            let size = self.text.entry_font_size(node, layout.bounds);
            let tint = color(frame.theme.editor_foreground(node, false, layout.enabled));
            self.text.cell_paint(node, size, tint)
        });
        let measurement_scale = || {
            // Power-of-two scaling preserves the advances and their sum.
            // Match the glyph batch's size so measurement and drawing can
            // share the shaped run in either the painter build.
            if !cfg!(any(target_os = "android", target_os = "ios"))
                && text.len() <= 128
                && matches!(frame.scale, 2.0 | 4.0)
                && (1.0..=90.0).contains(&(paint.font_size() * frame.scale))
                && paint.letter_spacing() == 0.0
                && crate::has_device_scale(canvas_transform(&self.canvas), frame.scale)
            {
                cell_glyphs::measurement_scale(frame.scale)
            } else {
                1.0
            }
        };
        display.push(Primitive::Text {
            origin: entry::passive_origin(
                &self.text,
                node,
                area,
                text,
                paint,
                layout.layout_direction_override(),
                measurement_scale,
            ),
            text,
            paint,
            cell_clip: Some(clip),
            cell_fonts: Some(fonts),
        });
        true
    }

    pub(super) fn display_image<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        in_layout: bool,
        scale: f32,
        transform: CanvasTransform,
        allow_opacity: bool,
    ) -> Option<Primitive<'a>> {
        let opacity = node.opacity();
        let faded = !allow_opacity && (0.0..1.0).contains(&opacity) && opacity > 0.0;
        if faded
            && (scale < 1.0
                || layout.has_ancestor_clip_chain()
                || !image::supports_quad_transform(transform))
        {
            return None;
        }
        let image = image::PlainImage::from_node(node, layout, allow_opacity || faded)?;
        let bounds = layout.bounds;
        let visible = bounds.intersect(layout.clip);
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return None;
        }
        let asset = image.asset()?;
        let aligned = image::quad_edges_are_pixel_aligned(bounds, transform);
        let presentation = image.presentation(asset.size(), in_layout);
        let clip = (!aligned || visible != bounds).then_some(visible);
        let quad = if faded {
            Some(image::QuadBounds::Antialiased {
                clip: visible,
                dpi: scale,
                opacity,
            })
        } else if aligned
            && (visible == bounds || image::quad_edges_are_pixel_aligned(visible, transform))
        {
            Some(image::QuadBounds::Aligned(clip))
        } else {
            let visible = presentation.placement(bounds).visible.intersect(visible);
            image::quad_pixel_coverage(visible, transform, scale).map(image::QuadBounds::Snapped)
        };
        let quad = quad.or_else(|| {
            (scale >= 1.0 && !layout.has_ancestor_clip_chain()).then_some(
                image::QuadBounds::Antialiased {
                    clip: visible,
                    dpi: scale,
                    opacity: 1.0,
                },
            )
        });
        if quad.is_none() && scale < 1.0 {
            return None;
        }
        Some(Primitive::Image {
            presentation,
            bounds,
            // An unaligned image stays on the original path painter with
            // its element scissor, even when collected alongside other draws.
            clip,
            quad,
            asset,
            colorize: image::Colorize::Original,
            scale: scale * layout.world_transform().max_scale(),
        })
    }

    pub(super) fn is_plain_image(node: &Node, layout: &LayoutNode) -> bool {
        image::PlainImage::from_node(node, layout, false).is_some()
    }

    pub(super) fn draw_rectangle_batch(
        &mut self,
        rectangles: &mut Vec<rectangle::Solid>,
        scale: f32,
        clip: Rect,
    ) -> Result<(), String> {
        if rectangles.first().is_some_and(rectangle::Solid::rounded) {
            self.draw_rounded_batch(rectangles, scale)?;
        } else {
            let root = self.rectangle_root(rectangles, scale);
            let previous = root.map(|r| self.canvas.replace_batch_root(Some(Arc::new(r))));
            self.rectangle_batches
                .draw_squares(&mut self.canvas, scale, clip, rectangles);
            if let Some(previous) = previous {
                self.canvas.replace_batch_root(previous);
            }
            rectangles.clear();
        }
        Ok(())
    }

    fn paint_progress_parts(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let state =
            xrack_runtime::indicator_state(node).unwrap_or(xrack_runtime::IndicatorState::Hidden);
        let phase = frame
            .indicator_phase
            .filter(|_| layout.enabled && node.boolean("animated", true));
        let fill = xrack_layout::progress_fill_bounds(
            layout.bounds,
            layout.layout_direction,
            state,
            phase,
        );
        for kind in Node::PROGRESS_PARTS {
            let moving = kind == ItemKind::ProgressFill;
            let bounds = if moving { fill } else { layout.bounds };
            let drawn = if let Some((slot, part, item)) = layout
                .children_in_paint_order(node)
                .find(|(_, part, _)| part.kind == kind)
            {
                let clip = bounds.intersect(layout.clip);
                path.push(slot);
                let result = self.paint_group(clip, 1.0, |renderer| {
                    renderer
                        .canvas
                        .translate(bounds.x - item.bounds.x, bounds.y - item.bounds.y);
                    renderer.paint(part, item, path, frame, false)
                });
                path.pop();
                result?;
                part.is_visible()
                    && part.opacity() > 0.0
                    && bounds.width > 0.0
                    && bounds.height > 0.0
            } else if moving {
                range::progress_fill(&mut self.canvas, frame.theme, node, bounds, layout.enabled)
            } else {
                range::progress_track(&mut self.canvas, frame.theme, node, bounds);
                false
            };
            self.needs_redraw |= moving
                && drawn
                && phase.is_some()
                && state == xrack_runtime::IndicatorState::Indeterminate;
        }
        Ok(())
    }
}
