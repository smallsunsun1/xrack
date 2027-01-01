//! Draw prepared frames, apply camera changes, and manage presentation pacing.

use super::*;

impl PreviewScene {
    pub(super) fn encode_local_frame(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        use ::image::{
            ExtendedColorType, ImageEncoder,
            codecs::png::{CompressionType, FilterType, PngEncoder},
        };
        let [w, h] = self.logical_size();
        if w == 0
            || h == 0
            || size.contains(&0)
            || u64::from(size[0]) * u64::from(h) != u64::from(size[1]) * u64::from(w)
            || u64::from(size[0]) * u64::from(size[1]) > 3840 * 2160
        {
            return Err("Invalid local preview dimensions or readback budget".into());
        }
        let snapshot = self.snapshot_embedded(renderer, size, size[0] as f32 / w as f32)?;
        let mut frame = Vec::with_capacity(snapshot.rgba.len() + 65536);
        PngEncoder::new_with_quality(
            &mut frame,
            CompressionType::Uncompressed,
            FilterType::NoFilter,
        )
        .write_image(&snapshot.rgba, size[0], size[1], ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
        Ok(frame)
    }

    pub fn render_scaled(&mut self, renderer: &mut Renderer, scale: f32) -> Result<&[u8], String> {
        self.prepare_snapshot(renderer, false);
        self.draw_prepared_scaled(renderer, scale)?;
        self.renderer_needs_redraw = false;
        Ok(&self.png)
    }

    /// Capture an offline frame at an exact integer scale without advancing
    /// animation or changing the logical layout. A live preview can lower
    /// its resolution to meet a transfer budget. File exports must either
    /// preserve the requested dimensions or report a device limit.
    pub fn snapshot_at_scale(
        &mut self,
        renderer: &mut Renderer,
        scale: u8,
    ) -> Result<crate::Snapshot, String> {
        if scale == 0 {
            return Err("Snapshot scale must be positive".into());
        }
        self.prepare_snapshot(renderer, false);
        let [width, height] = self.logical_size();
        let [Some(w), Some(h)] = [width, height].map(|v| v.checked_mul(u32::from(scale))) else {
            return Err("Snapshot dimensions overflow".into());
        };
        let limits = renderer.device.limits();
        crate::validate_extent(w, h, f32::from(scale), limits.max_texture_dimension_2d).map_err(
            |_| format!("Cannot export a {w} x {h} GPU snapshot at the requested scale"),
        )?;
        let align = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let stride = (u64::from(w) * 4).div_ceil(align) * align;
        if stride * u64::from(h) > limits.max_buffer_size {
            return Err(format!(
                "GPU readback buffer is too small for a {w} x {h} snapshot"
            ));
        }
        let image = self.snapshot_embedded(renderer, [w, h], f32::from(scale))?;
        self.renderer_needs_redraw = false;
        Ok(image)
    }

    pub fn render_animated(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.advance(renderer);
        self.draw_prepared(renderer)
    }

    #[doc(hidden)]
    pub fn advance(&mut self, renderer: &mut Renderer) {
        self.advance_at(renderer, Instant::now());
    }

    /// Bind Canvas queries to the component targeted by a preview event.
    #[doc(hidden)]
    pub fn canvas_callback_scope(&self, renderer: &mut Renderer) -> crate::CanvasCallbackScope {
        renderer.canvas_callback_scope(self.component.render_shared())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(crate) fn suspend_embedded_playback(&mut self) {
        self.media.suspend_playback(Instant::now());
    }

    pub fn advance_at(&mut self, renderer: &mut Renderer, now: Instant) {
        let _canvas = self.canvas_callback_scope(renderer);
        self.sampled_at = now.duration_since(self.clock);
        self.input.expire_password_echo(now);
        self.image_playback.advance(now);
        self.media.advance(now);
        {
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            for _ in 0..64 {
                let Some(delivery) = self.image_playback.next_finished() else {
                    break;
                };
                delivery.finish();
            }
        }
        self.prepare_snapshot(renderer, true);
    }

    #[doc(hidden)]
    pub fn draw_prepared(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.draw_prepared_scaled(renderer, 1.0)
    }

    /// The scene and layout used for the current preview frame.
    #[doc(hidden)]
    pub fn inspect_frame(&self) -> Option<(&Node, &LayoutNode, Option<&[usize]>)> {
        let (scene, layout) = self.prepared_frame().map(PreparedFrame::parts)?;
        Some((
            scene,
            layout,
            self.input
                .focused
                .as_ref()
                .map(|target| target.path.as_slice()),
        ))
    }

    #[doc(hidden)]
    pub fn prepared_frame(&self) -> Option<&PreparedFrame> {
        self.frame.as_ref()
    }

    pub fn logical_size(&self) -> [u32; 2] {
        self.frame.as_ref().map_or([0, 0], |frame| {
            let viewport = frame.viewport();
            [viewport.width as u32, viewport.height as u32]
        })
    }

    pub(crate) fn set_embedded_viewport(&mut self, viewport: Size) {
        self.embedded_viewport = Some(viewport);
    }

    pub(crate) fn set_embedded_geometry(&mut self, insets: [f32; 4], keyboard: Option<Rect>) {
        self.embedded_insets = insets;
        self.embedded_keyboard = keyboard;
    }

    pub(crate) fn interaction(&self) -> &Interaction {
        &self.input
    }

    pub(crate) fn embedded_accessibility_frame(
        &self,
        target: &Target,
    ) -> Option<(&Node, &LayoutNode)> {
        let (scene, layout) = self.prepared_frame()?.parts();
        (self
            .input
            .accessibility_target(scene, layout, &target.path)
            .as_ref()
            == Some(target)
            && layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled))
        .then_some((scene, layout))
    }

    /// Draw the last prepared frame into a GPU texture on the same render device.
    /// Call `advance` before drawing. The caller owns submission synchronization
    /// for any subsequent export to another process.
    pub fn draw_embedded(
        &mut self,
        renderer: &mut Renderer,
        target: &wgpu::Texture,
        scale: f32,
    ) -> Result<(), String> {
        let (scene, layout) = self
            .prepared_frame()
            .ok_or("embedded view has no frame")?
            .parts();
        // Use the same adaptive damage policy as a native window. It retains
        // its own backing image, never relying on a previous swapchain image.
        renderer.draw_window_prepared(
            scene,
            layout,
            target,
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.finish_embedded_frame(renderer);
        Ok(())
    }

    pub(crate) fn snapshot_embedded(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
        scale: f32,
    ) -> Result<crate::Snapshot, String> {
        let (scene, layout) = self
            .prepared_frame()
            .ok_or("embedded view has no frame")?
            .parts();
        let snapshot = renderer.snapshot_prepared_with_transitions(
            scene,
            layout.as_ref().clone(),
            size,
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.finish_embedded_frame(renderer);
        Ok(snapshot)
    }

    fn finish_embedded_frame(&mut self, renderer: &mut Renderer) {
        self.renderer_needs_redraw = renderer.needs_redraw();
        self.input
            .set_painted_combo_completion(renderer.take_painted_combo_completion());
        if let Some(frame) = &self.frame {
            let (scene, layout) = frame.parts();
            let _canvas = renderer.canvas_callback_scope(scene.clone());
            self.renderer_needs_redraw |= renderer.finish_canvas_frame(scene, layout);
            self.loader_redraw |= xrack_runtime::finish_loader_frame(scene);
        }
    }

    #[doc(hidden)]
    pub fn set_viewport_camera(
        &mut self,
        target: xrack_layout::Target,
        name: String,
        reference: String,
    ) {
        self.viewport_camera = Some(ViewportCameraOverride {
            target,
            lens: Some(PreviewCameraLens { name, reference }),
            framing: None,
        });
    }

    #[doc(hidden)]
    pub fn set_viewport_camera_fit(
        &mut self,
        target: xrack_layout::Target,
        bounds: xrack_runtime::Bounds3D,
    ) {
        let lens = self
            .viewport_camera
            .take()
            .filter(|view| {
                view.target == target
                    || self
                        .frame
                        .as_ref()
                        .and_then(|frame| frame.resolve_target(&view.target))
                        .is_some_and(|item| item.path.as_ref() == target.path.as_slice())
            })
            .and_then(|view| view.lens);
        self.viewport_camera = Some(ViewportCameraOverride {
            target,
            lens,
            framing: Some(FramedViewport {
                bounds,
                navigation: Default::default(),
            }),
        });
    }

    #[doc(hidden)]
    pub fn navigate_viewport_camera(&mut self, orbit: [f64; 2], pan: [f64; 2], zoom: f64) -> bool {
        self.viewport_camera
            .as_mut()
            .and_then(|view| view.framing.as_mut())
            .is_some_and(|frame| frame.navigation.nudge(orbit, pan, zoom))
    }

    #[doc(hidden)]
    pub fn reset_viewport_camera(&mut self) -> bool {
        self.viewport_camera.take().is_some()
    }

    #[doc(hidden)]
    pub fn is_viewport_framed(&self) -> bool {
        self.viewport_camera
            .as_ref()
            .is_some_and(|view| view.framing.is_some())
    }

    #[doc(hidden)]
    pub fn has_viewport_camera_override(&self) -> bool {
        self.viewport_camera.is_some()
    }

    #[doc(hidden)]
    pub fn draw_prepared_scaled(
        &mut self,
        renderer: &mut Renderer,
        scale: f32,
    ) -> Result<&[u8], String> {
        let (scene, layout) = self
            .frame
            .as_ref()
            .ok_or("preview window has no prepared scene")?
            .parts();
        let [width, height] = self.logical_size();
        // Bound readback and PNG transfer for large windows at high display zoom.
        let scale = if scale.is_finite() { scale } else { 1.0 };
        // A 1280×720 logical viewport at 3× must retain every UHD pixel.
        const MAX_CAPTURE_PIXELS: f32 = 3840.0 * 2160.0;
        let pixel_budget = (MAX_CAPTURE_PIXELS / (width as f32 * height as f32)).sqrt();
        let texture_limit =
            renderer.device.limits().max_texture_dimension_2d as f32 / width.max(height) as f32;
        let scale = scale.clamp(1.0, 4.0).min(pixel_budget).min(texture_limit);
        let snapshot = renderer.snapshot_prepared_with_transitions(
            scene,
            layout.as_ref().clone(),
            [
                (width as f32 * scale).ceil() as u32,
                (height as f32 * scale).ceil() as u32,
            ],
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.renderer_needs_redraw = renderer.needs_redraw();
        self.png.clear();
        snapshot.write_png(&mut self.png)?;
        self.input
            .set_painted_combo_completion(renderer.take_painted_combo_completion());
        let _canvas = renderer.canvas_callback_scope(scene.clone());
        self.renderer_needs_redraw |= renderer.finish_canvas_frame(scene, layout);
        self.loader_redraw |= xrack_runtime::finish_loader_frame(scene);
        Ok(&self.png)
    }

    #[doc(hidden)]
    pub fn title(&self) -> Option<&str> {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)?
            .0
            .text("title")
            .filter(|title| !title.is_empty())
    }

    #[doc(hidden)]
    pub fn secondary_windows(&self) -> Option<Rc<[xrack_runtime::SecondaryWindowRegistration]>> {
        self.component.secondary_windows()
    }

    /// Freeze DSL callbacks at the displayed frame. Window input, media and
    /// renderer maintenance keep their ordinary wall clock.
    #[doc(hidden)]
    pub fn set_simulation_paused(&mut self, paused: bool) {
        if paused {
            self.manual_time.get_or_insert(self.clock + self.sampled_at);
        } else if let Some(at) = self.manual_time.take() {
            self.session.timers.rebase_time(at, Instant::now());
            self.step_pending = false;
        }
    }

    #[doc(hidden)]
    pub fn next_game_step(&self) -> Option<Duration> {
        if self.window_closed || self.window_status.minimized == Some(true) {
            return None;
        }
        self.session.timers.next_game_step()
    }

    #[doc(hidden)]
    pub fn game_clocks(&self) -> impl Iterator<Item = (i64, u32, f64)> + '_ {
        self.session.timers.game_clocks()
    }

    /// Schedule one manual delivery on the next prepared frame. The preview
    /// host supplies the same duration for every window in this simulation.
    #[doc(hidden)]
    pub fn step_simulation(&mut self, delta: Duration) {
        if let Some(now) = self.manual_time
            && let Some(next) = now.checked_add(delta)
        {
            // Clocks created by input while paused need an initial sample too.
            self.session.timers.set_frame_baselines(now);
            self.manual_time = Some(next);
            self.step_pending = true;
        }
    }

    pub fn next_frame_delay(&self) -> Option<Duration> {
        self.frame_delay(Duration::from_millis(16), 0)
    }

    pub(crate) fn embedded_frame_animations_active(&self) -> bool {
        self.session.timers.has_frame_animations()
    }

    pub(crate) fn embedded_presentation_is_idle(&self) -> bool {
        use xrack_runtime::SceneFeature;

        let Some(frame) = self.prepared_frame() else {
            return false;
        };
        self.window_status.active
            && !self.window_closed
            && !self.component.scene_dirty()
            && !self.loader_redraw
            && !self.renderer_needs_redraw
            && !self.transition.running(Duration::ZERO)
            && !self.stack_transitions.is_active()
            && !self.input.menu_open()
            && !self.input.choice_open()
            && self.input.editor.is_none()
            && self.input.drag_action().is_none()
            && !self.input.has_system_back_offset()
            && !self.input.has_pending_swipe_events()
            && self.input.scroll_motion_deadline().is_none()
            && self.input.delay_deadline().is_none()
            && self.input.button_hold_deadline().is_none()
            && self.input.tooltip_deadline().is_none()
            && self.button_animations.deadline().is_none()
            && self.scroll.is_empty()
            && self.focus.is_empty()
            && self.image_playback.deadline().is_none()
            && self.media.deadline(Instant::now()).is_none()
            && [
                SceneFeature::CanvasFrame,
                SceneFeature::CustomItem,
                SceneFeature::SceneViewport,
                SceneFeature::SceneTextureSource,
                SceneFeature::SceneImageTexture,
            ]
            .into_iter()
            .all(|feature| !frame.scene().contains_scene_feature(feature))
    }

    pub(crate) fn set_display_synchronized_scroll(&mut self, enabled: bool) {
        self.input.set_display_synchronized_scroll(enabled);
    }

    pub(crate) fn pause_frame_animations(&mut self) {
        self.input.suspend_scroll_motion();
        self.session.timers.reset_frame_baselines();
    }

    /// A display-synchronized host already waits for its next refresh.
    pub(crate) fn next_display_frame_delay(&self, animation_rate: u16) -> Option<Duration> {
        self.frame_delay(Duration::ZERO, animation_rate)
    }

    fn frame_delay(&self, frame_interval: Duration, animation_rate: u16) -> Option<Duration> {
        if self.window_closed {
            return None;
        }
        // Pace automatic animation work independently of input, media and ordinary timers.
        let sampled = self.clock + self.sampled_at;
        let earliest_animation = (animation_rate != 0)
            .then(|| sampled + Duration::from_secs_f64(1.0 / f64::from(animation_rate)));
        let pace = |deadline: Instant| {
            earliest_animation.map_or(deadline, |earliest| earliest.max(deadline))
        };
        // Use the sampled time so an expensive render still requests the final frame.
        let deadline = self
            .transition
            .next_frame(self.sampled_at)
            .map(|deadline| pace(self.clock + deadline));
        let now = Instant::now();
        let hold = self
            .input
            .delay_deadline()
            .map(|deadline| deadline.min(now + frame_interval));
        deadline
            .into_iter()
            .chain(self.image_playback.deadline())
            .chain(self.media.deadline(now))
            .chain(xrack_runtime::mesh_loader_deadline(now))
            .chain(
                self.session
                    .timers
                    .deadline()
                    .filter(|_| self.manual_time.is_none()),
            )
            .chain(
                (self.manual_time.is_none()
                    && self.window_status.minimized != Some(true)
                    && self.session.timers.has_frame_animations())
                .then(|| pace(sampled + frame_interval)),
            )
            .chain(self.button_animations.deadline().map(pace))
            .chain(self.input.tooltip_deadline())
            .chain(self.input.button_hold_deadline())
            .chain(self.direct_pointers.deadline())
            .chain(self.input.scroll_motion_deadline().map(pace))
            .chain(self.input.text_selection_scroll_deadline())
            .chain(self.input.password_echo_deadline())
            .chain(self.session.observers.scroll_activity_deadline())
            .chain(self.input.table_touch_hold_deadline())
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input
                            .choice_artwork_dirty(scene, layout)
                            .then_some(now)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input.table_drag_selection_deadline(scene, layout)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input.table_column_move_deadline(scene, layout)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| self.input.table_row_move_deadline(scene, layout)),
            )
            .chain(self.input.has_pending_swipe_events().then_some(now))
            .chain(hold)
            .chain(
                (self.renderer_needs_redraw || self.stack_transitions.is_active())
                    .then(|| pace(now + frame_interval)),
            )
            .chain(self.loader_redraw.then_some(now + frame_interval))
            .min()
            .map(|deadline| deadline.saturating_duration_since(now).max(frame_interval))
    }
}
