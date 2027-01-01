//! Apply scene transforms and compositing to individual item and subtree draws.

use super::*;

impl Renderer {
    pub(super) fn paint_subtree(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        // The damage plan expands to a viewport's complete paint extent.
        // Replay that viewport with its usual clips and batch boundaries.
        let frame = if frame.damage.is_some()
            && (window_damage::is_paint_viewport(item_paint(node))
                || window_damage::is_fractional_canvas_viewport(node, layout, frame.scale))
        {
            PaintFrame {
                damage: None,
                ..frame
            }
        } else {
            frame
        };
        self.with_paint_context(node, |renderer| {
            let mut paint = |renderer: &mut Self| {
                renderer.paint_with_transform(node, layout, path, frame, in_layout)
            };
            if let Some(key) = node.text(xrack_runtime::scene_key!("__canvas-history-replay")) {
                renderer.with_canvas_viewport_replay(key, paint)
            } else {
                paint(renderer)
            }
        })
    }

    pub(super) fn with_paint_context<T>(
        &mut self,
        node: &Node,
        paint: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous_row = self.geometry_row;
        let previous_mount = self.effect_mount;
        self.geometry_row = node.routing_row_key().or(previous_row);
        self.effect_mount = node.dynamic_mount_key().or(previous_mount);
        let coverage = node
            .boolean(xrack_runtime::scene_key!("__canvas-device-coverage"), false)
            .then(|| self.canvas.set_device_pixel_coverage(true));
        let result = paint(self);
        if let Some(previous) = coverage {
            self.canvas.set_device_pixel_coverage(previous);
        }
        self.geometry_row = previous_row;
        self.effect_mount = previous_mount;
        result
    }

    fn paint_with_transform(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let local = layout.local_transform();
        let pane = layout.table_pane_clip();
        let candidate = self.subtree_geometry
            && !node.children.is_empty()
            && !path.is_empty()
            && (node.properties.has_transform()
                || self.render_graph.boundary(node)
                || node.common.animates_placement()
                || (node.children.len() >= 4
                    && !self.canvas.has_batch_root()
                    && (node.properties.contains_key(Prop::X)
                        || node.properties.contains_key(Prop::Y))))
            && layout.visible
            && pane.is_none()
            && frame.damage.is_none()
            && !self.using_capture_canvas()
            && !node.boolean(Prop::CACHE_RENDERING_HINT, false);
        if local.is_identity() && pane.is_none() && !candidate {
            return self.paint_in_space(node, layout, path, frame, in_layout);
        }
        self.canvas.save();
        if let Some((bounds, transform)) = pane {
            let corners = transform.map_corners(bounds);
            let mut mask = Path::new();
            mask.move_to(corners[0].x, corners[0].y);
            for point in &corners[1..] {
                mask.line_to(point.x, point.y);
            }
            mask.close();
            self.canvas.clip_path(&mask, FillRule::NonZero);
        }
        if !local.is_identity() {
            let transform = local.then(canvas_transform(&self.canvas));
            transform::set_canvas_transform(&mut self.canvas, transform);
        }
        let result = if candidate {
            use frame::retained_geometry::Visit;
            let root = Arc::new(self.geometry_root(layout, path));
            let previous = self.canvas.replace_batch_root(Some(root.clone()));
            let painted = match self.visit_tree(&root, node, layout) {
                Visit::Replay => Ok(()),
                visit => {
                    let result = self.paint_in_space(node, layout, path, frame, in_layout);
                    if result.is_ok()
                        && let Visit::Record(scale, marker) = visit
                    {
                        self.record_tree(root.key, scale, marker, node, layout);
                    }
                    result
                }
            };
            self.canvas.replace_batch_root(previous);
            painted
        } else {
            self.paint_in_space(node, layout, path, frame, in_layout)
        };
        self.canvas.restore();
        result
    }

    pub(super) fn paint_in_space(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let opacity = node.opacity();
        if !layout.visible || opacity == 0.0 {
            return Ok(());
        }
        if let Some(result) =
            self.paint_previous_canvas_viewport(node, layout, path, frame, in_layout)
        {
            return result;
        }
        if items::canvas::has_effects(node) {
            return self.paint_canvas_effects(node, layout, path, frame, in_layout);
        }
        if node.boolean(xrack_runtime::scene_key!("__canvas-device-coverage"), false)
            && self.canvas_source_touches_fractional_edge(node, layout)
        {
            return self.paint_canvas_effects(node, layout, path, frame, in_layout);
        }
        if self.canvas_layer_capture && node.boolean(Prop::CANVAS_CONTENT, false) {
            // The outer Canvas viewport applies at composition. Any clip
            // owned by this content still applies when painting its children.
            return self.paint_element(node, layout, path, frame, in_layout);
        }
        if node.boolean(xrack_runtime::scene_key!("__canvas-path"), false) {
            // Path items have a layout frame for their coordinate mapping, but
            // the enclosing Canvas establishes their actual clip.
            return self.paint_element(node, layout, path, frame, in_layout);
        }
        if items::canvas::uses_ancestor_clip(node) {
            // A Canvas command can carry geometry outside the transformed
            // layout frame, for example after rebasing an existing path.
            let clip = if self.canvas_layer_capture {
                self.canvas_target_bounds()
            } else {
                layout.clip
            };
            return self.paint_group(clip, opacity, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        if node.kind == ItemKind::Rectangle
            && (1..=3).contains(&node.children.len())
            && node.routing_row_key().is_some()
            && frame.damage.is_none()
            && frame.cleared_background.is_none_or(|bg| !bg.covers(node))
            && self.display_batching
            && self.subtree_geometry
            && !self.using_capture_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && let Some(result) = self.paint_fill_stack(node, layout)
        {
            return result;
        }
        if !self.rectangle_batches.disabled
            && matches!(item_paint(node), ItemPaint::Rectangle)
            && has_device_scale(canvas_transform(&self.canvas), frame.scale)
            && let Some(rectangle) = rectangle::Solid::from_node(node, layout, frame.scale)
            && !rectangle.uses_mask()
        {
            if rectangle.visible() {
                self.draw_primitive(Primitive::Rectangle(rectangle))?;
            }
            return Ok(());
        }
        let content = layout.clip.intersect(layout.bounds);
        let overflow = layout.allows_overflow();
        if (content.width <= 0.0 || content.height <= 0.0)
            && !overflow
            && node.can_skip_clipped_layout_group()
        {
            return Ok(());
        }
        let shadow = shadow::OuterShadow::clipped_for_node(
            node,
            layout,
            frame.scale,
            frame.theme.role(Role::Border),
        );
        // A single tinted mask needs no separate transparent render target.
        // Other paints, descendants, tiled images and shadows still isolate.
        if opacity < 1.0
            && shadow.is_none()
            && !overflow
            && !self.using_capture_canvas()
            && !self.canvas.device_pixel_coverage()
            && canvas_transform(&self.canvas)
                .axis_scales()
                .is_some_and(|[sx, sy]| sx >= 1.0 && sy >= 1.0)
            && let Some((image, tint)) = image::faded_mask(node, layout)
        {
            let presentation = ImagePresentation::for_node(node, image.size(), in_layout);
            return self.paint_group(content, 1.0, |renderer| {
                renderer.images.draw(
                    &mut renderer.canvas,
                    &image,
                    layout.bounds,
                    frame.scale * layout.world_transform().max_scale(),
                    presentation,
                    image::Colorize::MaskLayer(tint, opacity),
                )
            });
        }
        let retain_opaque_group = self.cache_opaque_layers
            && !(frame.damage.is_some() && window_damage::can_clip_surface(node, layout, frame))
            && matches!(item_paint(node), ItemPaint::Rectangle)
            && node
                .color(Prop::BACKGROUND)
                .is_some_and(|color| color.0 & 0xff == 0xff)
            && !node.children.is_empty()
            && corner_radii(node, layout.bounds) == [0.0; 4]
            && content == layout.bounds;
        if !overflow
            && opacity.is_finite()
            && (opacity < 1.0
                || retain_opaque_group
                || node.boolean(Prop::CACHE_RENDERING_HINT, false)
                || shadow
                    .as_ref()
                    .is_some_and(|(shadow, _)| shadow.is_filtered()))
            && self.paint_retained_opacity(node, layout, path, frame, in_layout, shadow.as_ref())?
        {
            return Ok(());
        }
        if !overflow
            && opacity < 1.0
            && self.paint_transient_opacity(
                node,
                layout,
                path,
                frame,
                in_layout,
                retained_layers::OpacitySource::Transient(shadow.as_ref()),
            )?
        {
            return Ok(());
        }
        let mask = self.prepare_shadow_mask(shadow.as_ref(), layout, frame.scale, false)?;
        let shadow = shadow.as_ref().map(|(source, clip)| shadow::ShadowPaint {
            source,
            clip: *clip,
            mask,
        });
        if overflow {
            // The group must cover descendants outside the box, including their
            // paint-only effects. The enclosing viewport is its hard bound.
            return self.paint_group(layout.clip, opacity, |renderer| {
                if let Some(shadow) = shadow {
                    shadow.draw(&mut renderer.canvas);
                }
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        if shadow.is_none()
            && node.kind == ItemKind::Image
            && node.children.is_empty()
            && node
                .properties
                .get(Prop::SOURCE)
                .is_some_and(image::has_sampling_window)
        {
            // The hard sampling-window geometry owns the tile edges. A second,
            // soft item scissor would fade them on fractional pixel boundaries.
            return self.paint_group(layout.clip, opacity, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        let clip = shadow
            .as_ref()
            .map_or(content, |shadow| shadow::union(content, shadow.clip));
        self.paint_group(clip, opacity, |renderer| {
            renderer.paint_element_with_shadow(node, layout, path, frame, in_layout, shadow)
        })
    }

    pub(super) fn paint_element_with_shadow(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        shadow: Option<shadow::ShadowPaint<'_>>,
    ) -> Result<(), String> {
        if let Some(shadow) = shadow {
            shadow.draw(&mut self.canvas);
            self.paint_group(layout.clip.intersect(layout.bounds), 1.0, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            })
        } else {
            self.paint_element(node, layout, path, frame, in_layout)
        }
    }

    pub(super) fn paint_overlay_scrim(&mut self, bounds: Rect, theme: Palette, reveal: f32) {
        let mut backdrop = Path::new();
        backdrop.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let mut tint = color(theme.role(Role::Scrim));
        tint.a *= reveal;
        self.canvas.fill_path(&backdrop, &Paint::color(tint));
    }

    pub(super) fn with_canvas_pixel_offset<T>(
        &mut self,
        offset: [f32; 2],
        draw: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.canvas_text_origin;
        self.canvas_text_origin = [previous[0] + offset[0], previous[1] + offset[1]];
        let gradient_origin = self.canvas.gradient_dither_origin();
        if let Some([x, y]) = gradient_origin {
            self.canvas.set_gradient_dither_origin(Some([
                x + f64::from(offset[0]),
                y + f64::from(offset[1]),
            ]));
        }
        let result = draw(self);
        self.canvas.set_gradient_dither_origin(gradient_origin);
        self.canvas_text_origin = previous;
        result
    }

    pub(super) fn with_paint_layer<T>(
        &mut self,
        effects: &LayerEffects,
        draw: impl FnOnce(&mut Self, bool) -> T,
    ) -> T {
        let [_, _, _, _, x, y] = self.canvas.transform().0;
        let captured = self.canvas.begin_layer(effects);
        let [_, _, _, _, left, top] = self.canvas.transform().0;
        // the painter shifts the transform by the allocated layer's device origin.
        let offset = [(x - left).round(), (y - top).round()];
        let result = self.with_canvas_pixel_offset(offset, |renderer| draw(renderer, captured));
        self.canvas.end_layer();
        result
    }

    pub(super) fn paint_group(
        &mut self,
        clip: Rect,
        opacity: f32,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if opacity == 0.0 || clip.width <= 0.0 || clip.height <= 0.0 {
            return Ok(());
        }
        self.canvas.save();
        let transform = canvas_transform(&self.canvas);
        if transform.axis_scales().is_some() {
            // Intersect in device coordinates. The scissor helper would
            // otherwise invert the active transform with a cutoff that
            // drops valid, strongly minified Canvas paths.
            let clip = transform.map_rect(clip);
            self.canvas.reset_transform();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            self.canvas.set_transform(&transform::to_painter(transform));
        } else {
            if opacity < 1.0 {
                // Bound the offscreen allocation in device space while keeping
                // the exact rotated clip for the final composite.
                let capture = transform.map_rect(clip).inset(-1.0);
                self.canvas.reset_transform();
                self.canvas
                    .intersect_scissor(capture.x, capture.y, capture.width, capture.height);
                self.canvas.set_transform(&transform::to_painter(transform));
            }
            let mut mask = Path::new();
            mask.rect(clip.x, clip.y, clip.width, clip.height);
            self.canvas.clip_path(&mask, FillRule::NonZero);
        }
        let layer = opacity < 1.0;
        let inline_target = layer.then(|| self.inline_target.take());
        let previous_mask_deferral = self.glyph_masks.defer_preparation;
        // An isolated layer may suppress its draws. Pending masks should
        // only become ready after their coverage has actually been recorded.
        self.glyph_masks.defer_preparation |= layer;
        let previous_passthrough = self.retained_layers.vectors.opacity_passthrough;
        let result = if layer {
            self.with_paint_layer(
                &LayerEffects::new().with_opacity(opacity),
                |renderer, captured| {
                    if !captured {
                        // In a pass-through layer the painter multiplies alpha into each draw.
                        // A retained mask blends the coverage of several strokes at once.
                        renderer.retained_layers.vectors.opacity_passthrough = true;
                    }
                    draw(renderer)
                },
            )
        } else {
            draw(self)
        };
        self.glyph_masks.defer_preparation = previous_mask_deferral;
        self.retained_layers.vectors.opacity_passthrough = previous_passthrough;
        if let Some(target) = inline_target {
            self.inline_target = target;
        }
        self.canvas.restore();
        result
    }

    pub(super) fn paint_choice_menu(
        &mut self,
        menu: &xrack_layout::ChoiceMenu<'_>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let panel = controls::choice_surface(&mut self.canvas, menu, frame.theme);
        let input = Interaction::default();
        let option_frame = PaintFrame {
            input: &input,
            transitions: None,
            ..frame
        };
        let mut artwork = menu.control.combo_option_renderer().map(|template| {
            template
                .render_visible((0..menu.rows.len()).filter_map(|offset| menu.option_input(offset)))
                .into_iter()
        });
        self.paint_group(menu.bounds, 1.0, |renderer| {
            if menu.popup_style().is_some() {
                renderer.canvas.clip_path(&panel, FillRule::NonZero);
            }
            for offset in 0..menu.rows.len() {
                let bounds = controls::choice_content_bounds(menu, frame.theme, offset);
                if let Some(node) = artwork.as_mut().and_then(Iterator::next).flatten() {
                    let layout = xrack_layout::layout_choice_option(
                        &node,
                        bounds,
                        menu.layout_direction,
                        menu.row_enabled(offset),
                        &mut renderer.text,
                    );
                    renderer.paint_group(bounds, 1.0, |renderer| {
                        renderer.paint(&node, &layout, &mut Vec::new(), option_frame, false)
                    })?;
                } else {
                    controls::choice_row(
                        &mut renderer.canvas,
                        &renderer.text,
                        frame.theme,
                        menu,
                        offset,
                        bounds,
                    )?;
                }
                if frame.theme.differentiate_without_color {
                    controls::choice_selection_marks(
                        &mut renderer.canvas,
                        frame.theme,
                        menu,
                        offset,
                        bounds,
                    );
                }
            }
            if let Some(indicator) = menu.scroll_indicator() {
                controls::choice_indicator(&mut renderer.canvas, indicator, frame.theme);
            }
            Ok(())
        })?;
        controls::choice_border(&mut self.canvas, menu, frame.theme);
        Ok(())
    }

    pub(super) fn paint_element(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        self.paint_element_prefix(node, layout, path, frame, in_layout, usize::MAX)
    }

    pub(super) fn range_thumb_activity(path: &mut Vec<usize>, input: &Interaction) -> [bool; 2] {
        [0, 1].map(|index| {
            path.push(index);
            let active = input.is_focused(path) || input.is_pressed(path);
            path.pop();
            active
        })
    }

    pub(super) fn paint_custom_range_thumbs(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let active = Self::range_thumb_activity(path, frame.input);
        let order = if active[0] { [1, 0] } else { [0, 1] };
        for index in order {
            let kind = Node::RANGE_HANDLE_PARTS[index];
            if let Some((slot, part, item)) = layout
                .children_in_paint_order(node)
                .find(|(_, child, _)| child.kind == kind)
            {
                path.push(slot);
                let result = self.paint(part, item, path, frame, false);
                path.pop();
                result?;
            } else if let Some(thumb) = layout.child_at(index) {
                let bounds = thumb.bounds;
                range::knob(
                    &mut self.canvas,
                    frame.theme,
                    Point {
                        x: bounds.x + bounds.width * 0.5,
                        y: bounds.y + bounds.height * 0.5,
                    },
                    bounds.width.min(bounds.height) * 0.5,
                    layout.enabled,
                    active[index],
                );
            }
        }
        Ok(())
    }

    pub(super) fn with_child_clip(
        &mut self,
        clip: xrack_layout::RoundedClip,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if clip.radii == [0.0; 4] {
            self.paint_group(clip.bounds, 1.0, paint)
        } else {
            self.with_rounded_clip(clip, paint)
        }
    }

    pub(super) fn with_rounded_clip(
        &mut self,
        clip: xrack_layout::RoundedClip,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let path_clip = self.surface_paths.get(clip.bounds, clip.radii, 0.0);
        self.canvas.save();
        self.canvas.clip_path(path_clip, FillRule::NonZero);
        let result = paint(self);
        self.canvas.restore();
        result
    }
}
