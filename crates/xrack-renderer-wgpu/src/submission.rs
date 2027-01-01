//! Prepare drawing targets and submit canvas and scene commands.

use super::*;

impl Renderer {
    pub(super) fn prepare_draw<'a>(
        &mut self,
        scene: &Node,
        target: &wgpu::Texture,
        scale: f32,
        input: &'a Interaction,
    ) -> Result<(LayoutNode, PaintFrame<'a>), String> {
        let size = target.size();
        validate_extent(
            size.width,
            size.height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let layout = xrack_layout::layout_with_input_cached(
            scene,
            Size::new(size.width as f32 / scale, size.height as f32 / scale),
            &mut self.text,
            input,
            &mut self.row_layouts,
        );
        let frame = PaintFrame {
            input,
            scale,
            theme: self.palette(scene),
            transitions: None,
            indicator_phase: Some(indicator_phase(self.clock.elapsed())),
            cleared_background: None,
            damage: None,
            prepared_layout: None,
        };
        Ok((layout, frame))
    }

    pub(super) fn paint_offscreen_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        fallback: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<OffscreenFrame, String> {
        self.paint_offscreen_output(scene, layout, fallback, frame, None)
    }

    pub(super) fn paint_offscreen_output(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        fallback: &wgpu::Texture,
        frame: PaintFrame<'_>,
        output: Option<FrameOutput<'_>>,
    ) -> Result<OffscreenFrame, String> {
        self.offscreen_submission = None;
        self.allow_offscreen_alias = true;
        let result = self.paint_frame_with_transfer(scene, layout, fallback, frame, output, None);
        self.allow_offscreen_alias = false;
        let alias = self.offscreen_alias.take();
        result?;
        Ok(alias.unwrap_or_else(|| OffscreenFrame {
            texture: fallback.clone(),
            _reader: None,
        }))
    }

    /// Draw a scene with the viewport layout used for input and virtual rows.
    pub fn draw_with_layout(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<(), String> {
        self.draw_with_transitions(
            scene,
            layout,
            target,
            scale,
            input,
            &StackTransitions::default(),
        )
    }

    /// Render into a caller-owned texture and return the fence for this output.
    /// Polling this index need not wait for unrelated later queue submissions.
    /// An elided frame has no new fence. Use a queue-wide wait if its previous
    /// producer is unknown. This is for synchronous recording, not a window job.
    #[cfg(not(target_family = "wasm"))]
    pub fn submit_with_layout(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<Option<wgpu::SubmissionIndex>, String> {
        if self.window_handoff {
            return Err("cannot request an offscreen fence during a window handoff".into());
        }
        self.offscreen_submission = None;
        self.draw_with_layout(scene, layout, target, scale, input)?;
        Ok(self.offscreen_submission.take())
    }

    pub fn draw_with_transitions(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<(), String> {
        let size = target.size();
        validate_extent(
            size.width,
            size.height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        self.paint_frame(
            scene,
            layout,
            target,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: Some(transitions),
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Draw a window frame, reusing the previous image for bounded repaint work.
    /// The supplied texture may be a different swapchain image on every call.
    pub fn draw_window(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        self.draw_window_with_layout(scene, (layout, None), target, scale, input, transitions)
    }

    /// Reuse the geometry of a prepared layout while the window keeps it alive.
    pub fn draw_window_prepared(
        &mut self,
        scene: &Node,
        layout: &Rc<LayoutNode>,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        let result = self.draw_window_with_layout(
            scene,
            (layout, Some(layout)),
            target,
            scale,
            input,
            transitions,
        );
        self.queue_underlay = None;
        result
    }

    /// Host certification for this drawable only. Its surface must have
    /// declared the matching sRGB view format at configuration.
    #[doc(hidden)]
    pub fn arm_window_underlay(&mut self, target: &wgpu::Texture) {
        self.queue_underlay =
            (target.format() == wgpu::TextureFormat::Rgba8Unorm).then(|| target.clone());
    }

    fn draw_window_with_layout(
        &mut self,
        scene: &Node,
        (layout, prepared_layout): (&LayoutNode, Option<&Rc<LayoutNode>>),
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        validate_extent(
            target.width(),
            target.height(),
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        self.sync_scene_producers(scene);
        rdg::requested(scene, || {
            self.paint_window(
                scene,
                layout,
                target,
                PaintFrame {
                    input,
                    scale,
                    theme: self.palette(scene),
                    transitions: Some(transitions),
                    indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                    cleared_background: None,
                    damage: None,
                    prepared_layout,
                },
            )
        })
    }

    /// Set the development overlay for the next frame in window coordinates.
    #[doc(hidden)]
    pub fn set_inspection_outline(&mut self, bounds: Option<Rect>) {
        self.inspection_outline = bounds;
    }

    pub(super) fn paint_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        self.paint_frame_with_transfer(scene, layout, target, frame, None, None)
    }

    pub(super) fn paint_frame_with_transfer(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer: Option<FrameOutput<'_>>,
        capture_damage: Option<&mut window_damage::WindowCaptureDamage<'_>>,
    ) -> Result<(), String> {
        if !self.canvas_tiles.synchronous {
            self.canvas_frame_scale = frame.scale;
        }
        #[cfg(xrg_live)]
        let mut trace_stages = scene3d::xrg_frame::Stages::start();
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.begin(target, frame.scale);
        }
        self.sync_scene_producers(scene);
        if self.scene3d.animated_effects() {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, scene3d::contains_animated_effects);
        }
        let extension_redraws = &self.scene3d.extension_redraws;
        if extension_redraws.active() {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, |node| {
                    extension_redraws.affects_layer(node)
                });
        }
        self.text.begin_label_frame();
        self.inline_target = (frame.damage.is_none()
            && capture_damage.is_none()
            && !frame.input.has_system_back_offset()
            && matches!(item_paint(scene), ItemPaint::Window)
            && scene.opacity() == 1.0
            && !layout.has_ancestor_clip_chain()
            && layout.child_clip_shape().is_none()
            && !frame.transitions.is_some_and(StackTransitions::is_active))
        .then(|| target.clone());
        self.scene3d.bundle_builds = self.detach_composition().then(Default::default);
        let result = self.record_frame(scene, layout, target, frame, transfer, capture_damage);
        #[cfg(xrg_live)]
        trace_stages.mark("whole-record");
        if result.is_ok()
            && !self.canvas_tiles.synchronous
            && let Err(error) = self.record_canvas_viewports(scene, layout, frame)
        {
            tracing::debug!(%error, "Canvas viewport history capture failed");
        }
        let submitted_at = (result.is_ok()
            && (self.scene3d.viewport_collector.tracks_frame_timing()
                || scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)))
        .then(Instant::now);
        self.viewport_textures.finish_frame(result.is_ok());
        self.viewport_textures.finish_canvas_frame(&mut self.canvas);
        self.scene3d.finish_frame(result.is_ok());
        self.needs_redraw |= result.is_ok()
            && (self.scene3d.animated_effects() || self.scene3d.extension_redraws.active());
        let resources = result
            .as_ref()
            .ok()
            .and_then(|()| self.scene3d.viewport_collector.resource_sample_due())
            .map(|time| {
                let backend = self.adapter.get_info().backend.to_str();
                (
                    time,
                    self.scene3d
                        .resource_snapshot(backend, &self.device, &self.viewport_textures),
                )
            });
        self.needs_redraw |=
            self.scene3d
                .viewport_collector
                .finish_samples(result.is_ok(), submitted_at, resources);
        self.needs_redraw |= self.scene_texture_sizes.finish_frame(result.is_ok());
        self.inline_target = None;
        if result.is_err() {
            self.window_passes.clear();
            #[cfg(not(target_family = "wasm"))]
            {
                self.window_handoff = false;
                self.window_transfer = None;
                self.window_commands = None;
            }
            self.viewport_gpu_timing.start_frame(None);
            self.custom_encoder = Default::default();
            self.scene3d.discard_recorded_passes();
            if let Some(compositor) = &mut self.layer_compositor {
                compositor.discard_pending_instances();
            }
            self.retained_layers.reset_canvas();
            if !self.canvas_tiles.synchronous {
                self.canvas_tiles.clear_strategies();
            }
            self.canvas_font_context = Rc::new(());
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(job) = self.window_commands.as_mut() {
            job.retire = self.scene3d.transient_textures.take_retirement();
        } else {
            self.scene3d.transient_textures.finish_frame(&self.queue);
        }
        #[cfg(target_family = "wasm")]
        self.scene3d.transient_textures.finish_frame(&self.queue);
        if let Some(t) = &mut self.scene3d.triangle_calibration {
            t.end(result.is_ok());
        }
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.end(result.is_ok());
            if result.is_ok() {
                self.xrg_trim_frame();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if result.is_ok() {
            self.maintain_residency();
        }
        result
    }

    fn sync_scene_producers(&mut self, scene: &Node) {
        self.sync_scene_render_extensions(scene);
        let native = scene3d::item_textures::native_texture_revision();
        if self.native_texture_revision != native {
            self.native_texture_revision = native;
            self.window_damage = Default::default();
            self.retained_layers.invalidate_feature_layers(
                &mut self.canvas,
                xrack_runtime::SceneFeature::SceneViewport,
            );
        }
    }

    /// Synchronize native render extensions and report whether this scene needs painting.
    #[doc(hidden)]
    pub fn sync_scene_render_extensions(&mut self, scene: &Node) -> bool {
        if self.scene_extensions.is_current() {
            return false;
        }
        let current = scene3d::extensions::RegistrySnapshot::current();
        let changed = self.scene_extensions.changed_names(&current);
        let affected = |node: &Node| scene3d::extensions::uses_changed_extension(node, &changed);
        let redraw = affected(scene);
        self.retained_layers
            .invalidate_layers_where(&mut self.canvas, affected);
        if redraw {
            self.window_damage.invalidate_scene_sources();
        }
        self.scene_extensions = current;
        redraw
    }

    pub(super) fn start_frame_canvas(
        &mut self,
        target: &wgpu::Texture,
        scale: f32,
        started: &mut bool,
    ) {
        if !*started {
            if let Some(source) = self.offscreen_alias.take() {
                self.blit_fullscreen_viewport(source.texture, target);
            }
            let size = target.size();
            self.canvas.set_size(size.width, size.height, scale);
            self.canvas.reset();
            self.canvas.scale(scale, scale);
            // Populate the atlas before the first live paint. A frame drawn
            // entirely by the compositor can leave the work queued.
            if self.display_batching && self.glyph_masks.has_pending() {
                self.glyph_masks.prepare(&mut self.canvas);
            }
            *started = true;
        }
    }

    pub(super) fn submit_canvas(&mut self, target: &wgpu::Texture) {
        self.submit_canvas_with_transfer(target, None, None);
    }

    fn finish_scene_encoder(
        &mut self,
        _plan: &mut rdg::PreparedSubmission,
    ) -> Option<(wgpu::CommandBuffer, Vec<wgpu::CommandBuffer>)> {
        let (packets, encoder) = self.custom_encoder.take()?;
        self.scene3d.finish_uploads(&encoder);
        if packets.is_empty() {
            return Some((encoder.finish(), Vec::new()));
        }
        #[cfg(not(target_family = "wasm"))]
        let mut commands = _plan
            .record_scene(packets)
            .into_iter()
            .chain(std::iter::once_with(|| encoder.finish()));
        #[cfg(target_family = "wasm")]
        let mut commands = packets
            .into_iter()
            .map(|p| p.finish())
            .chain(std::iter::once_with(|| encoder.finish()));
        Some((commands.next()?, commands.collect()))
    }

    pub(super) fn submit_scene_prefix(&mut self, stage: render_graph::Stage) -> bool {
        let mut plan = rdg::PreparedSubmission::default();
        let Some((first, rest)) = self.finish_scene_encoder(&mut plan) else {
            return false;
        };
        let prefix = self.scene3d.reconstruction.take_prefix();
        #[cfg(not(target_family = "wasm"))]
        plan.scene_position(stage, prefix.is_some());
        let batch = render_graph::Submission::default()
            .set(stage, Some(first))
            .with_prefix(stage, prefix)
            .append(stage, rest);
        #[cfg(not(target_family = "wasm"))]
        plan.submit(batch, &self.queue, [None, None]);
        #[cfg(target_family = "wasm")]
        batch.submit(&self.queue);
        true
    }

    pub(super) fn submit_canvas_with_transfer(
        &mut self,
        target: impl Into<xrack_painter::renderer::WGPURenderOutput>,
        transfer: Option<wgpu::CommandBuffer>,
        mut readback: Option<wgpu::CommandEncoder>,
    ) {
        let _timing = encoding::span(encoding::Phase::Encode);
        let encoding = embedded_profile::span(embedded_profile::Phase::Encode);
        if self.rectangle_batches.eager_atlas_submission {
            self.submit_opacity_atlas();
        }
        xrack_runtime::update_profile::submit_gpu();
        let rounded = self.rectangle_batches.take_rounded_commands();
        let opacity = self.take_opacity_atlas_commands();
        #[cfg(not(target_family = "wasm"))]
        let recorded = self.custom_encoder.drain_recorded();
        let coverage = self.images.prepare_coverage();
        let target = target.into();
        // Immediate submissions share the packet's identity map. Only
        // apply a full-view declaration to a complete 2D output.
        #[cfg(not(target_family = "wasm"))]
        let shape = {
            let output = target.view.texture();
            if output.mip_level_count() == 1
                && output.depth_or_array_layers() == 1
                && output.width() == target.width
                && output.height() == target.height
                && output.format() == target.format
                && (!recorded.is_empty() || rdg::capturing())
            {
                let pixels = readback.as_ref().map(|_| {
                    self.offscreen_alias
                        .as_ref()
                        .map_or(output, OffscreenFrame::texture)
                });
                rdg::WindowShape::describe(
                    output,
                    None,
                    &recorded,
                    &[],
                    [None, None, Some(self.canvas.pending_attachments(output))],
                    [None, coverage.as_ref().map(|d| d.target())],
                    pixels,
                )
                .map(|shape| shape.with_packets(self.custom_encoder.packet_count()))
            } else {
                None
            }
        };
        #[cfg(target_family = "wasm")]
        let shape = None;
        let mut prepared = self.submissions.prepare(
            &[
                (Stage::Rounded, rounded.is_some()),
                (Stage::OpacitySource, opacity[0].is_some()),
                (Stage::Opacity, opacity[1].is_some()),
                (Stage::Scene, !self.custom_encoder.is_none()),
                (Stage::Coverage, coverage.is_some()),
                (Stage::Canvas, true),
                (Stage::Transfer, transfer.is_some()),
                (Stage::Readback, readback.is_some()),
            ],
            rdg::Attachments {
                canvas: Some(rdg::Kind::Attachment {
                    size: [target.width, target.height],
                    format: target.format,
                    samples: target.view.texture().sample_count(),
                }),
                coverage: coverage.as_ref().map(|p| p.atlas()),
                ..Default::default()
            },
            false,
            shape,
        );
        #[cfg(not(target_family = "wasm"))]
        let recording =
            coverage.map(|p| rdg::start_coverage(p, &self.device, &self.queue, true, &prepared));
        let native_prefix = self.scene3d.reconstruction.take_prefix();
        #[cfg(not(target_family = "wasm"))]
        prepared.scene_position(Stage::Scene, native_prefix.is_some());
        #[cfg(not(target_family = "wasm"))]
        if native_prefix.is_none() {
            prepared.enable_queue(&self.compute, &self.scene_queue);
        }
        let (commands, chunks) = self
            .finish_scene_encoder(&mut prepared)
            .map_or((None, Vec::new()), |(first, rest)| (Some(first), rest));
        #[cfg(target_family = "wasm")]
        let image_coverage = coverage.map(|p| p.encode(&self.device, &self.queue));
        // Rounded tiles feed the opacity atlas, and both feed the canvas.
        // The window can read the backing image only after the canvas writes it.
        if transfer.is_some() {
            xrack_runtime::update_profile::transfer_window_image();
        }
        let before = self.subtree_geometry_stats();
        let canvas = self.canvas.flush_to_output(target);
        #[cfg(not(target_family = "wasm"))]
        let image_coverage = recording.map(|p| p.finish());
        let after = self.subtree_geometry_stats();
        let bytes = after.geometry_bytes.saturating_sub(before.geometry_bytes)
            + after
                .glyph_patch_bytes
                .saturating_sub(before.glyph_patch_bytes);
        if bytes > 0 {
            xrack_runtime::update_profile::geometry_upload(bytes as usize);
        }
        if after.reused_draws > before.reused_draws {
            xrack_runtime::update_profile::reused_geometry();
        }
        if let Some(queries) = self.viewport_gpu_timing.take_ui_resolve() {
            queries.encode(&self.device, &mut readback);
        }
        let timings = readback.map(wgpu::CommandEncoder::finish);
        drop(encoding);
        drop(_timing);
        let _queue = encoding::span(encoding::Phase::Submit);
        let _submit = embedded_profile::span(embedded_profile::Phase::Submit);
        use render_graph::{Stage, Submission};
        let [source, mask] = opacity;
        let batch = Submission::default()
            .set(Stage::Rounded, rounded)
            .set(Stage::OpacitySource, source)
            .set(Stage::Opacity, mask)
            .set(Stage::Scene, commands)
            .with_prefix(Stage::Scene, native_prefix)
            .append(Stage::Scene, chunks)
            .set(Stage::Coverage, image_coverage)
            .set(Stage::Canvas, canvas)
            .set(Stage::Transfer, transfer)
            .set(Stage::Readback, timings);
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.submission(batch.mask(), false);
        }
        #[cfg(not(target_family = "wasm"))]
        let index = prepared.submit(batch, &self.queue, [None, None]);
        #[cfg(target_family = "wasm")]
        let index = {
            let order = prepared.order(batch.mask());
            batch.submit_planned(&self.queue, order)
        };
        self.offscreen_submission = Some(index);
    }

    pub(super) fn paint(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        if node.scene_texture_only() {
            return Ok(());
        }
        self.paint_subtree(node, layout, path, frame, in_layout)
    }
}
