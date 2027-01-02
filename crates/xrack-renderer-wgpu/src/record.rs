//! Record frame operations in display order and capture profiling information.

use super::*;

impl Renderer {
    /// The comparison base advances even if an existing window image can
    /// be transferred without recording any new painter commands.
    pub(super) fn synchronize_scene(&mut self, scene: &Node) {
        if self.subtree_geometry {
            self.render_graph
                .synchronize_delta(scene, &self.scene_delta);
        }
        if self.cache_opaque_layers || self.inspect_scene {
            self.scene_changes = self.render_scene.synchronize_delta(
                scene,
                self.scene_generation,
                &self.scene_delta,
            );
        }
    }

    pub(super) fn record_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer: Option<FrameOutput<'_>>,
        mut capture_damage: Option<&mut window_damage::WindowCaptureDamage<'_>>,
    ) -> Result<(), String> {
        let warmup_start = self
            .glyph_masks
            .atlas_pipeline_warmup_pending()
            .then(Instant::now);
        self.submit_opacity_atlas();
        let inspection_outline = self.inspection_outline.take();
        let PaintFrame {
            input,
            scale,
            theme,
            ..
        } = frame;
        self.text.set_window(scene);
        self.canvas_tiles.begin_frame();
        let canvas_changed = !Rc::ptr_eq(&self.canvas_font_context, self.text.context_key());
        if canvas_changed {
            self.canvas = self
                .create_auxiliary_canvas()
                .map_err(|error| error.to_string())?;
            self.canvas_font_context = self.text.context_key().clone();
            self.text.label_glyphs.get_mut().reset_canvas();
            self.glyph_masks = Default::default();
            self.images = image::Images::default();
            self.scroll_images = Default::default();
            self.retained_layers.reset_canvas();
            self.canvas_tiles.reset_canvas();
            self.viewport_textures.reset_canvas();
            self.scene_item_textures.clear();
        }
        self.spatial_snapshots.begin_frame(canvas_changed);
        self.builtin_nodes.begin_frame();
        self.glyph_masks.begin_frame();
        self.vector_paths.begin_frame();
        self.rectangle_batches.begin_frame(canvas_changed);
        self.flat_batches.begin_frame();
        self.paint_trees.begin_frame(frame.scale);
        self.synchronize_scene(scene);
        self.mixed_trees.begin_frame(canvas_changed);
        self.fill_commands.begin_frame();
        self.sprites.begin_frame(canvas_changed);
        self.row_paint.begin_frame();
        self.scene3d.transient_textures.begin_frame();
        self.viewport_textures.begin_frame();
        let gpu_supported = self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY);
        self.scene3d
            .begin_frame(scene, gpu_supported, self.clock.elapsed());
        self.needs_redraw = false;
        {
            let _poll = encoding::span(encoding::Phase::Poll);
            self.poll_viewport_gpu_timing();
        }
        self.viewport_gpu_timing
            .start_render(self.scene3d.viewport_collector.gpu_frame());
        if let Some(t) = &mut self.scene3d.triangle_calibration
            && let Some(tx) = t.begin(&mut self.scene3d.stats)
        {
            self.viewport_gpu_timing.measure_geometry(tx);
        }
        #[cfg(xrg_live)]
        let reserved = self
            .scene3d
            .frame_controller
            .as_ref()
            .is_some_and(|c| c.exclusive());
        #[cfg(not(xrg_live))]
        let reserved = false;
        let _specializations = self.begin_specializations(reserved);
        #[cfg(xrg_live)]
        let frame_trial = self.scene3d.begin_forward_measurement(&self.device);
        #[cfg(xrg_live)]
        if let Some(tx) = frame_trial {
            self.viewport_gpu_timing.measure(tx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.compilation
                .begin_frame(&self.device, &mut self.viewport_gpu_timing);
            if let Some(divisor) = self.compilation.upload_divisor() {
                self.scene3d.world_textures.limit_frame_uploads(divisor);
            }
        }
        self.scene3d.reconstruction.begin(
            &self.device,
            &mut self.viewport_gpu_timing,
            &self.scene3d.viewport_collector,
            &mut self.scene3d.stats,
        );
        let _ui_timing = self.viewport_gpu_timing.ui_scope(&self.device);
        self.custom_encoder = Default::default();
        self.viewport_submitted_early = false;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.text.begin_color_glyph_frame(canvas_changed);
        self.retained_layers.begin_frame(&mut self.canvas);
        self.retained_layers
            .sync_font_defaults(&mut self.canvas, self.text.default_style());
        self.painted_combo_completion = None;
        let size = target.size();
        let scrim_bounds = Rect::new(
            0.0,
            0.0,
            size.width as f32 / scale,
            size.height as f32 / scale,
        );
        let window_background = window_clear_background(scene, layout, scrim_bounds, scale);
        self.images.begin_frame();
        self.scroll_images.begin_frame();
        let other_textures_changed = self.prepare_scene_item_textures(scene, layout, frame)?;
        if !self.canvas_tiles.synchronous
            && let Err(error) = self.prepare_canvas_viewport_scaling(scene, layout, frame)
        {
            tracing::debug!(%error, "Canvas viewport history could not be scaled");
        }
        let changed_captures = self.scene_item_textures.capture_changes();
        let textures_changed = other_textures_changed || !changed_captures.is_empty();
        if textures_changed {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, |node| {
                    self.scene_item_textures.affects_images(node)
                });
        }
        let regions = capture_damage
            .as_mut()
            .and_then(|plan| plan.resolve(other_textures_changed, changed_captures));
        let replay = capture_damage
            .as_ref()
            .zip(regions.as_ref())
            .and_then(|(plan, regions)| plan.replay(regions));
        let frame = PaintFrame {
            damage: if capture_damage.is_some() {
                regions.as_ref().map(|regions| PaintDamage {
                    regions,
                    replay: replay.as_ref(),
                    solid_fills: &[],
                })
            } else if textures_changed {
                None
            } else {
                frame.damage
            },
            ..frame
        };
        let _ui = encoding::span(encoding::Phase::Ui);
        let mut live_paints = Vec::new();
        let fullscreen_viewport = SCENE_3D_ENABLED
            && self.cached_layer_compositing
            && self.display_batching
            && self.inline_target.is_some()
            && frame.damage.is_none()
            && self.compose_fullscreen_viewport(scene, layout, target, frame, scrim_bounds)?;
        if !fullscreen_viewport {
            self.viewport_blit.release_source();
        }
        let composed = if fullscreen_viewport {
            true
        } else if self.cached_layer_compositing
            && self.display_batching
            && self.inline_target.is_some()
            && layer_compositor::supports_target(target)
            && let Some(background) = window_background
        {
            if let Some(composition) =
                DisplayList::cached_layers(self, scene, layout, frame, background)
            {
                self.retain_composited_layers(&composition.layers);
                let encoded = self.encode_cached_layers(
                    target,
                    background,
                    scale,
                    composition.layers,
                    composition.scrolls,
                )?;
                self.needs_redraw |= encoded && composition.animating;
                if encoded {
                    live_paints = composition.live_paints;
                }
                encoded
            } else if !self.rectangle_batches.disabled
                && let Some(layers) = DisplayList::window_opaque_rectangles(
                    scene,
                    layout,
                    scale,
                    layer_compositor::rectangle_instance_limit(&self.device),
                )
            {
                self.encode_cached_layers(target, background, scale, layers, Vec::new())?
            } else if let Some(images) =
                DisplayList::window_image_quads(self, scene, layout, scale)?
            {
                self.encode_window_image_quads(target, background, &images)?
            } else {
                false
            }
        } else {
            false
        };
        let mut canvas_started = false;
        if !composed
            && !frame
                .damage
                .is_some_and(|damage| damage.regions.rectangles().is_empty())
        {
            let cleared_background = self
                .display_batching
                .then(|| view_frame_background(scene, layout, scrim_bounds, frame))
                .flatten()
                .or_else(|| {
                    window_background.map(|color| ClearBackground {
                        color,
                        root: scene,
                        surface: frame
                            .damage
                            .is_none()
                            .then(|| first_clear_colored_panel(scene, layout, color, None))
                            .flatten(),
                    })
                });
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let clear = color(
                cleared_background
                    .as_ref()
                    .map_or(theme.window, |background| background.color),
            );
            if let Some(damage) = frame.damage {
                for &DamageRect {
                    x,
                    y,
                    width,
                    height,
                } in damage.regions.rectangles()
                {
                    self.canvas.clear_rect(x, y, width, height, clear);
                }
            } else {
                self.canvas.clear_rect(0, 0, size.width, size.height, clear);
            }
            if !is_window_overlay(scene.kind) {
                let root_frame = PaintFrame {
                    cleared_background: cleared_background.as_ref(),
                    ..frame
                };
                if !self.draw_window_opacity_groups(scene, layout, root_frame)? {
                    self.paint(scene, layout, &mut Vec::new(), root_frame, false)?;
                }
            }
        }
        for paint in live_paints {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            paint.paint(self, frame)?;
        }
        for path in input.overlay_layers(layout) {
            let (Some(node), Some(item)) = (scene.at_path(path), layout.at_path(path)) else {
                continue;
            };
            if !node.is_modal() && !input.allows_popup(layout, path) {
                continue;
            }
            self.start_frame_canvas(target, scale, &mut canvas_started);
            if node.boolean("dim", node.is_modal()) {
                let reveal = input.closing_drawer_scrim(scene, layout, path);
                self.paint_overlay_scrim(scrim_bounds, theme, reveal);
            }
            self.paint(node, item, &mut path.to_vec(), frame, false)?;
        }
        if let Some((node, viewport, reveal)) = input.opening_drawer_preview(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            if node.boolean("dim", node.is_modal()) {
                self.paint_overlay_scrim(scrim_bounds, theme, reveal);
            }
            let (shell, item, displacement) =
                xrack_layout::layout_drawer_opening(node, viewport, reveal, &mut self.text);
            self.canvas.save();
            self.canvas
                .intersect_scissor(viewport.x, viewport.y, viewport.width, viewport.height);
            self.canvas.translate(displacement.x, displacement.y);
            let result = self.paint(
                &shell,
                &item,
                &mut Vec::new(),
                PaintFrame {
                    input: &Interaction::default(),
                    transitions: None,
                    ..frame
                },
                false,
            );
            self.canvas.restore();
            result?;
        }
        if let Some(menu) = input.choice_menu(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            self.paint_choice_menu(&menu, frame)?;
        }
        for panel in input.menu_panels(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            controls::menu_panel(
                &mut self.canvas,
                &self.text,
                theme,
                panel,
                &mut self.images,
                scale,
            )?;
        }
        if input.touch_selection_target().is_some() {
            let handles = self.text.touch_selection_handles(scene, layout, input);
            if !handles.is_empty() {
                self.start_frame_canvas(target, scale, &mut canvas_started);
                for handle in &handles {
                    handle.paint(&mut self.canvas, color(theme.focus));
                }
                self.paint_editor_lens(scene, layout, &handles, scrim_bounds, frame)?;
            }
        }
        if let Some(popup) = input
            .table_validation_popup(scene, layout)
            .or_else(|| input.tooltip_popup(scene, layout))
        {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let viewport = Rect::new(
                0.0,
                0.0,
                size.width as f32 / scale,
                size.height as f32 / scale,
            );
            let (surface, overlay) = xrack_layout::layout_tooltip(popup, viewport, &mut self.text);
            self.paint(
                &surface,
                &overlay,
                &mut Vec::new(),
                PaintFrame {
                    input: &Interaction::default(),
                    scale,
                    theme,
                    transitions: None,
                    indicator_phase: frame.indicator_phase,
                    cleared_background: None,
                    damage: None,
                    prepared_layout: None,
                },
                false,
            )?;
        }
        if let Some(bounds) =
            inspection_outline.filter(|rect| rect.width >= 3.0 && rect.height >= 3.0)
        {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let rect = bounds.inset(1.5);
            let mut outline = Path::new();
            outline.rect(rect.x, rect.y, rect.width, rect.height);
            self.canvas.fill_path(
                &outline,
                &Paint::color(xrack_painter::Color::rgba(55, 186, 255, 32)),
            );
            let mut stroke = Paint::color(xrack_painter::Color::rgb(83, 205, 255));
            stroke.set_line_width(3.0);
            self.canvas.stroke_path(&outline, &stroke);
        }
        if SCENE_3D_ENABLED {
            self.needs_redraw |=
                self.scene3d
                    .preload_resources(scene, layout, &self.device, &self.queue);
        }
        if let Some(damage) = frame.damage
            && !damage.solid_fills.is_empty()
        {
            // These disjoint opaque writes replace the raw GPU fills that
            // would follow the replay. Keep them in the same canvas pass.
            self.canvas.reset();
            self.canvas.scale(scale, scale);
            self.rectangle_batches.draw_squares(
                &mut self.canvas,
                scale,
                scrim_bounds,
                damage.solid_fills,
            );
        }
        self.rectangle_batches.warm_capsules();
        self.rectangle_batches.upload(&mut self.canvas)?;
        if !canvas_changed
            && warmup_start
                .is_some_and(|started| started.elapsed() <= std::time::Duration::from_millis(1))
        {
            // Spend the one-time setup cost in a later short frame, with no
            // extra submission or change to the presented image.
            self.glyph_masks.warm_atlas_pipelines(&mut self.canvas);
        }
        self.viewport_gpu_timing
            .finish_scene(&self.device, &mut self.custom_encoder);
        self.scene3d.stats.viewport_frame_aliases += u64::from(self.offscreen_alias.is_some());
        let (transfer, readback) = match transfer {
            Some(FrameOutput::Transfer(buffer)) => (Some(buffer), None),
            Some(FrameOutput::Snapshot(slot, buffer)) => {
                let source = self
                    .offscreen_alias
                    .as_ref()
                    .map_or(target, OffscreenFrame::texture);
                let mut encoder = self.device.create_command_encoder(&Default::default());
                *slot = Some(PixelReadback::encode(
                    &self.device,
                    &mut encoder,
                    source,
                    buffer,
                ));
                (None, Some(encoder))
            }
            None => (None, None),
        };
        #[cfg(not(target_family = "wasm"))]
        if std::mem::take(&mut self.window_handoff)
            && !self.allow_offscreen_alias
            && !self.using_capture_canvas()
        {
            self.capture_window_job(target, transfer);
        } else {
            self.submit_canvas_with_transfer(target, transfer, readback);
        }
        #[cfg(target_family = "wasm")]
        self.submit_canvas_with_transfer(target, transfer, readback);
        #[cfg(not(target_arch = "wasm32"))]
        if self.viewport_submitted_early {
            static PREPARE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *PREPARE
                .get_or_init(|| std::env::var_os("XRACK_OVERLAY_PREWARM").is_none_or(|v| v != "0"))
            {
                xrack_assets::prepare_svg_draws(|| {
                    self.canvas
                        .renderer_mut()
                        .prepare_overlay_pipelines(target.format())
                });
            }
        }
        self.viewport_gpu_timing.submitted_canvas(
            self.viewport_submitted_early,
            self.opacity_atlas_stats().groups,
        );
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.text.end_color_glyph_frame(&mut self.canvas);
        self.images.end_frame(&mut self.canvas);
        self.retained_layers
            .finish_frame(&mut self.canvas, &self.render_scene);
        Ok(())
    }

    pub(super) fn create_auxiliary_canvas(
        &self,
    ) -> Result<Canvas<WGPURenderer>, xrack_painter::ErrorKind> {
        let renderer = canvas_renderer(&self.instance, &self.device, &self.queue, self.backend);
        #[cfg(not(target_family = "wasm"))]
        let renderer = {
            let mut aux = renderer;
            aux.share_render_thread(self.canvas.renderer());
            aux
        };
        Canvas::new_with_text_context(renderer, self.text.context().clone())
    }
}
