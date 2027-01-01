//! Record, capture, and replay canvas viewport content.

use super::*;

impl Renderer {
    pub(super) fn canvas_frame_visibility(
        &self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        ancestor_shown: bool,
    ) -> (bool, bool) {
        let texture_only = node.scene_texture_only();
        let captured = texture_only && self.canvas_texture_was_drawn(scene, node, layout);
        let shown = layout.visible
            && node.opacity() != 0.0
            && (captured || (!texture_only && ancestor_shown));
        // A Canvas output captures its drawing commands. Authored children
        // only appear in the ordinary window traversal.
        let children_shown =
            shown && !(captured && xrack_runtime::canvas_drawing_start(node).is_some());
        (shown, children_shown)
    }

    pub(super) fn canvas_texture_was_drawn(
        &self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
    ) -> bool {
        layout.visible
            && node.opacity() != 0.0
            && (layout.allows_overflow() || layout.bounds.width > 0.0 && layout.bounds.height > 0.0)
            && self.scene_item_textures.has_item_capture(node)
            && self
                .canvas_texture_scene
                .as_ref()
                .is_some_and(|(current, _)| current.matches(scene))
    }

    pub(super) fn rasterize_canvas_viewport(
        &mut self,
        viewport: &CanvasViewport,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        if let Some(fonts) = viewport.fonts()
            && fonts != &self.text.canvas_fonts()
        {
            let budget = self.available_retained_capture_budget();
            if budget == 0 {
                return Ok(());
            }
            // A retained drawing may need its previous font bundle. Use
            // an offscreen renderer so the live canvas keeps its own atlas.
            let mut renderer = Renderer::with_device(crate::RenderDevice {
                instance: self.instance.clone(),
                adapter: self.adapter.clone(),
                device: self.device.clone(),
                queue: self.queue.clone(),
                compute: self.compute.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                programs: self.programs.clone(),
                system_fonts: self.system_fonts.clone(),
            })?;
            renderer.set_layer_budget(budget);
            let (scale, bold) = fonts.text_settings();
            renderer.set_font_scale(scale);
            renderer.set_system_bold_text(bold);
            return renderer.capture_canvas_viewport(viewport, frame);
        }
        self.capture_canvas_viewport(viewport, frame)
    }

    fn capture_canvas_viewport(
        &mut self,
        viewport: &CanvasViewport,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let [width, height] = viewport.size();
        let bounds = Rect::new(0.0, 0.0, width, height);
        let input = Interaction::default();
        let mut drawing = viewport.drawing.clone();
        viewport
            .fonts()
            .cloned()
            .unwrap_or_else(|| self.text.canvas_fonts())
            .apply_to_window(&mut drawing);
        let layout =
            self.layout_with_input(&drawing, xrack_layout::Size::new(width, height), &input);
        let synchronous = std::mem::replace(&mut self.canvas_tiles.synchronous, true);
        let paint = |renderer: &mut Self| {
            renderer.capture_scene_item(bounds, viewport.scale, None, |renderer| {
                renderer.paint(
                    &drawing,
                    &layout,
                    &mut Vec::new(),
                    PaintFrame {
                        input: &input,
                        scale: viewport.scale,
                        damage: None,
                        prepared_layout: None,
                        transitions: None,
                        ..frame
                    },
                    false,
                )
            })
        };
        let raster = match viewport.sources_on(&self.device) {
            Some(textures) => self.with_frozen_canvas_textures(&textures, paint),
            None => paint(self),
        };
        self.canvas_tiles.synchronous = synchronous;
        if let Some(texture) = raster? {
            *viewport.image.borrow_mut() = Some(CanvasViewportImage::Raster {
                device: self.device.clone(),
                texture,
            });
        }
        Ok(())
    }

    pub(crate) fn paint_previous_canvas_viewport(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Option<Result<(), String>> {
        if !node.properties.contains_key("canvas-content-w") {
            return None;
        }
        let bounds = layout.bounds;
        let viewport = xrack_layout::canvas_viewport_bounds(node, bounds).unwrap_or(bounds);
        let previous = self
            .canvas_viewports
            .get(node, canvas_layout_viewport_size(node, viewport))?;
        let viewport_overflows = viewport.width > bounds.width || viewport.height > bounds.height;
        let mut replay = node.clone();
        let slot = replay
            .children
            .iter()
            .position(|child| child.boolean("__canvas-content", false))?;
        let layer = &mut replay.children_mut()[slot];
        let has_saved_clip = if previous.raster_on(&self.device).is_some() {
            let rendering = if node.boolean("canvas-smooth", true) {
                ImageRendering::Smooth
            } else {
                ImageRendering::Pixelated
            };
            *layer = previous.image_node(viewport.width, viewport.height, rendering);
            replay.remove_input("background");
            true
        } else {
            let [old_width, old_height] = previous.size();
            let resized = [old_width, old_height] != [viewport.width, viewport.height];
            let saved_clip = xrack_layout::RoundedClip::content_box(
                &previous.drawing,
                Rect::new(viewport.x, viewport.y, old_width, old_height),
            );
            let current_clip = if node.boolean("clip", false) {
                xrack_layout::RoundedClip::content_box(node, bounds)
            } else {
                xrack_layout::RoundedClip {
                    bounds: viewport,
                    radii: [0.0; 4],
                }
            };
            let use_saved_frame = resized
                || previous.separate_item_bounds
                || [bounds.width, bounds.height] != [viewport.width, viewport.height]
                || saved_clip != current_clip;
            if use_saved_frame {
                // Keep the drawing and its background inside the original clip.
                let mut saved = previous.drawing.clone();
                saved.remove_input("canvas-content-w");
                saved.remove_input("canvas-content-h");
                saved.write_input("__canvas-content", true);
                if resized {
                    saved.write_input(
                        "transform",
                        xrack_runtime::Transform2D::scale(
                            f64::from(viewport.width) / f64::from(old_width),
                            f64::from(viewport.height) / f64::from(old_height),
                        ),
                    );
                }
                *layer = saved;
            } else {
                *layer = previous.drawing.children.first()?.clone();
            }
            if previous.sources_on(&self.device).is_some() || previous.typography_changed(self) {
                layer.write_input("__canvas-history-replay", previous.replay_key());
            }
            if let Some(direction) = previous.drawing.layout_direction() {
                layer.write_input("layout-direction", direction);
            }
            if use_saved_frame {
                replay.remove_input("background");
            } else if let Some(background) = previous.drawing.properties.get("background") {
                replay.write_input("background", background.to_input());
            }
            use_saved_frame
        };
        if has_saved_clip {
            replay.write_input("__canvas-replay-child", slot as i64);
        }
        replay.remove_input("canvas-content-w");
        replay.remove_input("canvas-content-h");
        replay.write_input("x", Length(0.0));
        replay.write_input("y", Length(0.0));
        let extent = if layout.allows_overflow() || (has_saved_clip && viewport_overflows) {
            Rect::new(
                bounds.x,
                bounds.y,
                bounds.width.max(viewport.width),
                bounds.height.max(viewport.height),
            )
        } else {
            bounds
        };
        let size = xrack_layout::Size::new(extent.width, extent.height);
        let projected = if extent == bounds {
            self.layout_with_input(&replay, size, frame.input)
        } else {
            // Use the viewport's full presentation area while preserving the
            // item's size for its child layout and rounded border.
            replay.retain_properties(|name, _| !name.starts_with("anchor-") && name != "transform");
            for (name, size) in [("width", bounds.width), ("height", bounds.height)] {
                replay.write_input(name, Length(f64::from(size)));
            }
            let mut surface = Node::new(ItemKind::Window, None);
            surface.push_child(replay.clone());
            self.layout_with_input(&surface, size, frame.input)
                .children
                .pop()?
        };
        Some(self.paint_group(layout.clip_rect(extent), 1.0, |renderer| {
            renderer.canvas.translate(bounds.x, bounds.y);
            renderer.paint_in_space(
                &replay,
                &projected,
                path,
                PaintFrame {
                    damage: None,
                    prepared_layout: None,
                    ..frame
                },
                in_layout,
            )
        }))
    }

    pub(crate) fn paint_canvas_replay_children(
        &mut self,
        item: ItemRef<'_, '_>,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        child_limit: usize,
        clip: xrack_layout::RoundedClip,
        slot: usize,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let Some(position) = layout
            .paint_entries(node)
            .take(child_limit)
            .position(|(path, _, _)| path.direct_index() == Some(slot))
        else {
            return self.with_child_clip(clip, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..child_limit)
            });
        };
        if position > 0 {
            self.with_child_clip(clip, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..position)
            })?;
        }
        self.paint_children(node, layout, path, frame, position..position + 1)?;
        self.with_child_clip(clip, |renderer| {
            renderer.paint_children(node, layout, path, frame, position + 1..child_limit)
        })
    }

    pub(crate) fn with_canvas_viewport_replay<T>(
        &mut self,
        key: &str,
        draw: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(viewport) = self.canvas_viewports.replay(key) else {
            return draw(self);
        };
        let sources = viewport.sources_on(&self.device);
        let paint = |renderer: &mut Self| match &sources {
            Some(textures) => renderer.with_frozen_canvas_textures(textures, draw),
            None => draw(renderer),
        };
        let Some(typography) = &viewport.typography else {
            return paint(self);
        };
        if typography.fonts == self.text.canvas_fonts() {
            return paint(self);
        }
        let mut replay = typography
            .replay
            .try_borrow_mut()
            .map_err(|_| "Canvas replay typography is already in use")?;
        let replay = replay.get_or_insert_with(|| typography.fonts.replay_text(&self.text));
        self.text.swap_canvas_replay(replay);
        let previous_context = self.canvas.use_text_context(self.text.context());
        let result = paint(self);
        if let Some(context) = previous_context {
            self.canvas.restore_text_context(context);
        }
        self.text.swap_canvas_replay(replay);
        result
    }

    pub(super) fn canvas_presentation(
        &self,
        node: &Node,
        layout: &LayoutNode,
        viewport_size: [f64; 2],
    ) -> xrack_runtime::CanvasPresentation {
        xrack_runtime::CanvasPresentation {
            scale: self.canvas_frame_scale,
            item_size: [layout.bounds.width, layout.bounds.height],
            viewport_size,
            text: canvas_drawing_has_text(node).then(|| {
                (
                    self.text.canvas_typography(),
                    layout.layout_direction_override().unwrap_or_default(),
                )
            }),
        }
    }

    pub(super) fn canvas_texture_stamps(&self, node: &Node) -> Vec<Option<(u64, u64)>> {
        let mut names = BTreeSet::new();
        if let Some(start) = xrack_runtime::canvas_drawing_start(node) {
            for child in &node.children[start..] {
                crate::items::canvas_tiles::canvas_texture_names(child, &mut names);
            }
        } else {
            crate::items::canvas_tiles::canvas_texture_names(node, &mut names);
        }
        names
            .into_iter()
            .map(|name| self.scene3d.item_color_stamp(name))
            .collect()
    }
}
