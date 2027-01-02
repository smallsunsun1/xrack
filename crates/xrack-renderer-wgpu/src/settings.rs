//! Manage renderer options, cache budgets, redraw signals, and thread handoff.

use super::*;

impl Renderer {
    /// Apply the platform's preferred text scale to measurement and drawing.
    /// Returns whether cached layouts need to be prepared again.
    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        xrack_layout::FontScale::linear(scale).is_some_and(|scale| self.set_font_scale(scale))
    }

    /// Apply platform font scaling to measurement and drawing, including sampled curves.
    pub fn set_font_scale(&mut self, scale: xrack_layout::FontScale) -> bool {
        if !self.text.set_font_scale(scale) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    /// Select heavier faces for the platform's Bold Text setting.
    /// Returns whether cached layouts need to be prepared again.
    pub fn set_system_bold_text(&mut self, enabled: bool) -> bool {
        if !self.text.set_system_bold_text(enabled) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    /// Release images held by the current UI thread after their views are gone.
    ///
    /// This also works when a mobile host has already destroyed its surface.
    #[doc(hidden)]
    pub fn trim_shared_image_cache() {
        items::canvas_images::trim_retained_images();
    }

    /// Start a new presentation timeline between frames, for example after
    /// restoring a simulation checkpoint. Discard adaptive opacity decisions
    /// and previously composited pixels, including per-view ray history.
    /// Keep meshes, acceleration structures, images and fonts warm.
    pub fn reset_frame_history(&mut self) {
        self.submit_opacity_atlas();
        self.retained_layers.clear_images(&mut self.canvas);
        self.scene3d.reset_ray_history();
        self.window_damage.trim();
    }

    /// Release render resources that can be regenerated on the next draw.
    /// Call between frames, on the thread that owns this renderer. In-flight
    /// submissions keep GPU resources alive until the device completes them.
    pub fn trim_render_caches(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        self.scene_queue.trim();
        self.submit_opacity_atlas();
        self.retained_layers.trim(&mut self.canvas);
        self.images.trim(&mut self.canvas);
        self.sprites = Default::default();
        self.scroll_images = Default::default();
        self.canvas_tiles.trim(&mut self.canvas);
        Self::trim_shared_image_cache();
        self.glyph_masks.discard_texture(&mut self.canvas);
        self.canvas.renderer_mut().trim_text_vertices();
        self.flat_batches = Default::default();
        self.render_graph = Default::default();
        self.paint_trees = Default::default();
        self.mixed_trees = Default::default();
        self.fill_commands = Default::default();
        self.builtin_nodes = Default::default();
        self.row_layouts = Default::default();
        self.row_paint = Default::default();
        self.trim_scene_instances();
        self.scene3d.trim_ray_views();
        self.scene3d.transient_textures = Default::default();
        self.window_damage.trim();
        self.offscreen_alias = None;
        // WGPU releases completed work without waiting on submissions.
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    fn invalidate_text_layout(&mut self) {
        self.submit_opacity_atlas();
        self.row_layouts = Default::default();
        self.retained_layers.clear_images(&mut self.canvas);
    }

    pub fn layout(&mut self, scene: &Node, viewport: Size) -> LayoutNode {
        xrack_layout::layout(scene, viewport, &mut self.text)
    }

    pub fn layout_with_input(
        &mut self,
        scene: &Node,
        viewport: Size,
        input: &Interaction,
    ) -> LayoutNode {
        if self.paint_trees.has_geometry() {
            return xrack_layout::layout_with_input_cached(
                scene,
                viewport,
                &mut self.text,
                input,
                &mut self.row_layouts,
            );
        }
        xrack_layout::layout_with_input(scene, viewport, &mut self.text, input)
    }

    pub fn prepare_scene(
        &mut self,
        component: &impl Component,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
    ) -> (Rc<Node>, LayoutNode) {
        xrack_layout::prepare_scene_with_row_cache(
            component,
            scene,
            viewport,
            &mut self.text,
            input,
            &mut self.row_layouts,
        )
    }

    #[doc(hidden)]
    pub fn prepare_window_text_pipelines(&self, scene: &Node, format: wgpu::TextureFormat) {
        let _ = (scene, format);
    }

    #[doc(hidden)]
    pub fn prepare_scene_recycling(
        &mut self,
        component: &impl Component,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
        previous: Option<LayoutNode>,
    ) -> (Rc<Node>, LayoutNode) {
        self.row_layouts.use_recycled_layout(previous);
        self.row_layouts.set_defer_clipped_text(true);
        let output = self.prepare_scene(component, scene, viewport, input);
        self.row_layouts.set_defer_clipped_text(false);
        self.row_layouts.use_recycled_layout(None);
        output
    }

    /// An animated element was visible in the last frame.
    pub fn needs_redraw(&self) -> bool {
        self.needs_redraw
            || self
                .viewport_redraw_deadline()
                .is_some_and(|due| Instant::now() >= due)
    }

    /// Earliest deferred viewport motion. No timer is needed for idle views.
    pub fn viewport_redraw_deadline(&self) -> Option<Instant> {
        self.viewport_textures.deadline
    }

    /// Select the direct vector path for benchmarks and pixel comparisons.
    #[doc(hidden)]
    pub fn set_vector_path_cache_enabled(&mut self, enabled: bool) {
        self.vector_paths.set_enabled(enabled);
    }

    /// Select full rich-text painting for pixel comparisons and benchmarks.
    #[doc(hidden)]
    pub fn set_styled_text_culling_enabled(&mut self, enabled: bool) {
        self.text.styled_ink.get_mut().set_enabled(enabled);
    }

    #[doc(hidden)]
    pub fn styled_text_culled_fragments(&self) -> u64 {
        self.text.styled_ink.borrow().culled
    }

    /// Select a fresh rich-text layout for each revision in tests and benchmarks.
    #[doc(hidden)]
    pub fn set_styled_text_incremental_enabled(&mut self, enabled: bool) {
        self.text.set_styled_text_incremental_enabled(enabled);
    }

    /// Enable experimental paragraph shaping for desktop system-font rich text.
    pub fn set_retained_styled_text_enabled(&mut self, enabled: bool) -> bool {
        if !self.text.set_retained_styled_text_enabled(enabled) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    #[doc(hidden)]
    pub fn styled_text_reused_fragments(&self) -> u64 {
        self.text.styled_text_reused_fragments()
    }

    /// Native pass encoding runs on a bounded worker. The caller retains
    /// ownership of scene state, queue submission and surface presentation.
    #[cfg(not(target_family = "wasm"))]
    pub fn set_render_thread(&mut self, enabled: bool) -> std::io::Result<()> {
        self.canvas.renderer_mut().set_render_thread(enabled)?;
        self.sync_capture_worker();
        self.rectangle_batches.sync_worker(self.canvas.renderer());
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_passes(&self) -> u64 {
        self.canvas.renderer().threaded_passes()
    }

    /// Number of glyph, mask and image quads expanded on the render thread.
    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_quads(&self) -> u64 {
        self.canvas.renderer().threaded_quads()
    }

    /// Geometry uploaded by the main canvas, including compact glyph runs.
    pub fn stream_uploads(&self) -> xrack_painter::renderer::StreamUploads {
        self.canvas.renderer().stream_uploads()
    }

    /// Immutable GPU vertex buffer hits and bytes of uploads avoided.
    pub fn retained_text_vertices(&self) -> (u64, u64) {
        self.canvas.renderer().retained_text_vertices()
    }

    /// Desktop window hosts hold the drawable until the queued presentation
    /// finishes. A snapshot or a renderer used directly keeps synchronous submit.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn supports_window_handoff(&self) -> bool {
        #[cfg(xrg_live)]
        if self
            .scene3d
            .frame_controller
            .as_ref()
            .is_some_and(|c| c.exclusive() || c.budget.is_some())
        {
            return false;
        }
        self.canvas.renderer().has_render_thread()
            && self.canvas.renderer().submission_slicing().is_none()
    }

    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn arm_window_handoff(&mut self) {
        self.window_handoff = self.supports_window_handoff();
    }

    /// The UI thread must fence this submission before acquiring the next
    /// drawable or modifying device resources. Queue writes from this frame
    /// precede the single ordered batch, including transfers and readbacks.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_window(
        &mut self,
        present: impl FnOnce(std::time::Instant, std::time::Instant) + Send + 'static,
    ) {
        self.dispatch_profiled_window(move |start, end, _, _| present(start, end));
    }

    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_profiled_window(
        &mut self,
        present: impl FnOnce(std::time::Instant, std::time::Instant, CanvasWork, PipelineActivity)
        + Send
        + 'static,
    ) {
        self.dispatch_window_with_tail(
            || ([None, None], ()),
            move |start, end, work, activity, ()| present(start, end, work, activity),
        );
    }

    /// Build the final native commands on the render thread. The token
    /// can own thread-local resources until submission has returned.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_window_with_tail<T: 'static>(
        &mut self,
        tail: impl FnOnce() -> ([Option<wgpu::CommandBuffer>; 2], T) + Send + 'static,
        complete: impl FnOnce(std::time::Instant, std::time::Instant, CanvasWork, PipelineActivity, T)
        + Send
        + 'static,
    ) {
        self.window_handoff = false;
        let commands = self.window_commands.take();
        let builds = self
            .scene3d
            .bundle_builds
            .take()
            .map(|jobs| jobs.into_inner())
            .unwrap_or_default();
        let transfer = self.window_transfer.take();
        let queue = self.queue.clone();
        let device = self.device.clone();
        self.canvas.renderer().enqueue_window(move |backend| {
            #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
            frame_threads::on_render_worker();
            let started = std::time::Instant::now();
            let before = PipelineActivity::current();
            let submit = |batch: render_graph::Submission, prepared: rdg::PreparedSubmission| {
                let (ending, token) = tail();
                if batch.mask() != 0 || ending.iter().any(Option::is_some) {
                    prepared.submit(batch, &queue, ending);
                }
                token
            };
            let token = if let Some(job) = commands {
                job.submit(backend, &device, &queue, transfer, submit)
            } else {
                let buffer = transfer.map(|t| t.encode(&device, &queue));
                submit(
                    render_graph::Submission::default().set(render_graph::Stage::Transfer, buffer),
                    rdg::PreparedSubmission::default(),
                )
            };
            complete(
                started,
                std::time::Instant::now(),
                backend.take_work(),
                PipelineActivity::current().since(before),
                token,
            );
            // The displayed frame already contains direct draws. Prepare
            // command replay for future frames after scheduling presentation.
            for build in builds {
                build.run(&device);
            }
        });
    }

    pub(super) fn detach_composition(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.window_handoff && !self.allow_offscreen_alias && !self.using_capture_canvas()
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    /// Use retained vertex and index buffers for independently transformed groups.
    /// Switching this off provides a fresh geometry reference for comparisons.
    pub fn set_subtree_geometry_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.render_graph = Default::default();
            self.paint_trees = Default::default();
            self.mixed_trees = Default::default();
            self.fill_commands = Default::default();
            self.flat_batches = Default::default();
        }
        self.subtree_geometry = enabled;
    }

    /// Changes to scene inputs in the last recorded frame. Slot zero is
    /// the mounted root, independent of the module's declaration offset.
    pub fn render_dirty_ranges(&self) -> &[std::ops::Range<usize>] {
        self.render_graph.dirty()
    }

    /// Conservative declaration ranges signalled by the previous snapshot's
    /// live inputs. Offsets are relative to the root, just like render_dirty_ranges.
    pub fn pending_render_ranges(&self) -> Vec<std::ops::Range<usize>> {
        self.render_graph.pending_ranges()
    }

    pub fn render_graph_stats(&self) -> RenderGraphStats {
        self.render_graph.stats()
    }

    /// Cumulative geometry traffic for subtrees of the main canvas.
    pub fn subtree_geometry_stats(&self) -> xrack_painter::renderer::SubtreeStats {
        self.canvas.renderer().subtree_geometry_stats()
    }

    /// Allow eligible opaque groups to cache their composited pixels, with
    /// the same scene identity tracking used for opacity layers.
    pub fn set_opaque_layer_caching_enabled(&mut self, enabled: bool) {
        self.cache_opaque_layers = enabled;
    }

    #[doc(hidden)]
    pub fn transient_target_reuses(&self) -> u64 {
        self.scene3d.transient_textures.reuses
    }

    /// Limit reuse to the remaining GPU budget and the device-class ceiling.
    /// In-flight attachments retire only after their queue fence completes.
    pub fn set_transient_cache_limit(&mut self, bytes: u64) {
        self.scene3d.transient_textures.set_limit(bytes);
    }
    pub fn transient_usage(&self) -> TransientUsage {
        self.scene3d.transient_textures.usage()
    }

    /// Cumulative GPU uploads of resolved joint palettes.
    pub fn scene_skin_uploads(&self) -> u64 {
        self.scene3d.skin_uploads()
    }

    /// Number of distinct morph weight sets uploaded by the 3D renderer.
    pub fn scene_morph_uploads(&self) -> u64 {
        self.scene3d.morph_uploads()
    }

    /// Cumulative uploads of imported 3D mesh vertex buffers.
    pub fn scene_mesh_uploads(&self) -> u64 {
        self.scene3d.mesh_uploads()
    }

    /// Cumulative uploads of transformed mesh instances for SceneView3D.
    pub fn scene_instance_uploads(&self) -> u64 {
        self.scene3d.instance_uploads()
    }

    /// Enable collection of viewport work for subsequent frames.
    pub fn set_viewport_statistics_enabled(&mut self, enabled: bool) {
        self.scene3d.viewport_collector.enable(
            enabled,
            self.device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY),
        );
    }

    pub fn viewport_statistics(&self) -> Option<&xrack_runtime::ViewportStatistics> {
        self.scene3d.viewport_collector.statistics()
    }

    #[doc(hidden)]
    pub fn presentation_cadence_feedback(&mut self) -> xrack_runtime::PresentationCadenceFeedback {
        self.scene3d
            .viewport_collector
            .presentation_cadence_feedback()
    }

    /// Consume the latest completed query readback without waiting for GPU work.
    pub fn poll_viewport_gpu_timing(&mut self) -> bool {
        let (frame, sampled) = self.viewport_gpu_timing.poll(&self.device, &self.queue);
        self.needs_redraw |= sampled;
        let reported = frame.is_some_and(|frame| self.scene3d.viewport_collector.report_gpu(frame));
        sampled || reported
    }

    pub fn viewport_gpu_timing_pending(&self) -> bool {
        self.viewport_gpu_timing.pending()
            && (self.viewport_statistics().is_some() || self.render_stats_pending())
    }

    #[doc(hidden)]
    pub fn render_stats_pending(&self) -> bool {
        self.viewport_gpu_timing.sample_pending()
    }

    /// Limit the physical page caches across GPU worlds on this thread and device.
    pub fn set_world_texture_limits(
        &mut self,
        limits: gpu_world::TextureLimits,
    ) -> Result<(), String> {
        self.scene3d.world_textures.configure(limits)
    }

    /// Select the opaque resident mesh policy before drawing the scene.
    /// Unsupported materials and device configurations retain native draws.
    pub fn set_triangle_path(&mut self, path: gpu_world::TrianglePath) {
        if path != gpu_world::TrianglePath::Auto {
            self.scene3d.triangle_calibration = None;
        }
        self.scene3d.triangle_path = path;
    }

    /// Calibrate the automatic resident geometry path with GPU timestamps.
    /// The shared GPU selector rotates geometry and graph experiments.
    pub fn set_triangle_calibration(&mut self, enabled: bool) -> bool {
        let supported = self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY);
        #[cfg(xrg_live)]
        let supported = supported
            && !self
                .scene3d
                .frame_controller
                .as_ref()
                .is_some_and(|c| c.exclusive());
        let enabled =
            enabled && supported && self.scene3d.triangle_path == gpu_world::TrianglePath::Auto;
        if enabled != self.scene3d.triangle_calibration.is_some() {
            self.scene3d.triangle_calibration = enabled.then(Default::default);
        }
        enabled
    }

    /// Shared by all GPU worlds using this render device on the owner thread.
    pub fn set_world_memory_limit(&mut self, bytes: u64) -> Result<(), String> {
        self.scene3d.world_textures.set_memory_limit(bytes)
    }
    /// Limit persistent GPU world lighting independently of the total
    /// device budget. Existing worlds are never evicted by this call.
    pub fn set_world_lighting_limit(&mut self, bytes: u64) -> Result<(), String> {
        self.scene3d.world_textures.set_lighting_limit(bytes)
    }
    pub fn world_memory_usage(&self) -> gpu_world::DeviceUsage {
        self.scene3d.world_textures.memory()
    }
    pub fn world_texture_usage(&self) -> gpu_world::TextureUsage {
        self.scene3d.world_textures.usage()
    }

    /// Color submissions and camera-frustum rejections since renderer creation.
    pub fn scene_draw_stats(&self) -> SceneDrawStats {
        self.scene3d.stats
    }

    /// Cumulative cubemap uploads for SceneView3D environment probes.
    pub fn scene_environment_uploads(&self) -> u64 {
        self.scene3d.environment_uploads()
    }

    /// Cumulative depth passes used to update SceneView3D shadow maps.
    pub fn scene_shadow_passes(&self) -> u64 {
        self.scene3d.shadow_passes()
    }

    #[doc(hidden)]
    pub fn set_scene_observation(&mut self, generation: u64, enabled: bool) {
        if self.scene_generation != generation {
            self.render_graph = Default::default();
            self.paint_trees = Default::default();
            self.mixed_trees = Default::default();
            self.fill_commands = Default::default();
            self.viewport_gpu_timing.invalidate();
            self.scene3d.viewport_collector.set_gpu(None);
            self.scene3d.viewport_collector.reset_frame_timing();
        }
        self.scene_generation = generation;
        self.inspect_scene = enabled;
    }

    /// Make this frame's snapshot proof available to both the scene index
    /// and the fixed render graph. Each checks its own last consumed scene.
    pub fn use_prepared_frame(&mut self, frame: &xrack_layout::PreparedFrame) {
        self.scene_delta = frame.scene_delta().clone();
    }

    #[doc(hidden)]
    pub fn scene_changes(&self) -> xrack_runtime::SceneChanges {
        self.scene_changes
    }

    /// Enable or disable merging compatible display list entries.
    pub fn set_display_batching_enabled(&mut self, enabled: bool) {
        self.display_batching = enabled;
    }

    #[doc(hidden)]
    pub fn set_cached_layer_compositing_enabled(&mut self, enabled: bool) {
        self.cached_layer_compositing = enabled;
    }

    pub fn display_batch_stats(&self) -> DisplayBatchStats {
        self.display_batch_stats
    }

    /// Compare rectangle fills and batches with the general painter in tests.
    #[doc(hidden)]
    pub fn set_rectangle_optimization_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.disabled = !enabled;
    }

    /// Compare atlas submission strategies in GPU tests.
    #[doc(hidden)]
    pub fn set_atlas_batching_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.eager_atlas_submission = !enabled;
    }

    #[doc(hidden)]
    pub fn set_fractional_rounded_tile_retention_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.reset_fractional_tiles_each_frame = !enabled;
    }

    /// Compare demand-only and batched capsule atlas updates in benchmarks.
    #[doc(hidden)]
    pub fn set_capsule_warmup_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.capsule_warmup_disabled = !enabled;
    }

    #[doc(hidden)]
    pub fn rounded_tile_rasterizations(&self) -> usize {
        self.rectangle_batches.rounded_tile_rasterizations()
    }

    #[doc(hidden)]
    pub fn gpu_marker_instances(&self) -> u64 {
        self.rectangle_batches.gpu_markers
    }

    #[doc(hidden)]
    pub fn rectangle_batch_draws(&self) -> u64 {
        self.rectangle_batches.draws
    }

    #[doc(hidden)]
    pub fn rectangle_palette_uploads(&self) -> u64 {
        self.rectangle_batches.palette_uploads
    }

    #[doc(hidden)]
    pub fn rounded_rectangle_batch_draws(&self) -> u64 {
        self.rectangle_batches.rounded_draws
    }

    pub fn take_painted_combo_completion(&mut self) -> Option<ComboCompletion> {
        self.painted_combo_completion.take()
    }

    /// Set the host color scheme used by windows that request `system`.
    pub fn set_system_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        std::mem::replace(&mut self.system_color_scheme, scheme) != scheme
    }

    /// Increase contrast in the default palette according to the host accessibility setting.
    pub fn set_system_increased_contrast(&mut self, increased: bool) -> bool {
        std::mem::replace(&mut self.system_increased_contrast, increased) != increased
    }

    /// Show on/off symbols in the built-in switch track according to the host preference.
    pub fn set_system_switch_labels(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_switch_labels, enabled) != enabled
    }

    /// Outline buttons when the host requests visible button shapes.
    pub fn set_system_button_shapes(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_button_shapes, enabled) != enabled
    }

    /// Mark selected tabs and choices with shapes when requested by the host.
    pub fn set_system_differentiate_without_color(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_differentiate_without_color, enabled) != enabled
    }

    pub(super) fn palette(&self, scene: &Node) -> Palette {
        Palette::resolve(
            self.theme,
            scene,
            self.system_color_scheme,
            self.system_increased_contrast,
            self.system_switch_labels,
            self.system_button_shapes,
            self.system_differentiate_without_color,
        )
    }

    /// Draw into a caller-owned render attachment, in logical pixels at the given scale.
    pub fn draw(
        &mut self,
        scene: &Node,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<LayoutNode, String> {
        let (layout, frame) = self.prepare_draw(scene, target, scale, input)?;
        self.paint_frame(scene, &layout, target, frame)?;
        Ok(layout)
    }

    /// Render a complete offscreen frame. The returned texture can be the
    /// retained viewport when it covers the frame, or the supplied attachment.
    ///
    /// Keep the result alive through GPU access to the texture. If the
    /// fallback is used, the caller is responsible for reusing it safely.
    pub fn draw_offscreen(
        &mut self,
        scene: &Node,
        fallback: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<(LayoutNode, OffscreenFrame), String> {
        let (layout, frame) = self.prepare_draw(scene, fallback, scale, input)?;
        let output = self.paint_offscreen_frame(scene, &layout, fallback, frame)?;
        Ok((layout, output))
    }
}
