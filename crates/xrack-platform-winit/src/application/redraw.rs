use super::*;
use crate::frame_profiler::Phase;

#[cfg(target_os = "macos")]
fn prefetch(
    state: &WindowState,
    game: Option<GameWindowOptions>,
    presentation: PresentationProfile,
    events: Option<&WindowEvents>,
) -> Option<metal_presentation::Pending> {
    if game?.max_frames_in_flight != 2
        || presentation == PresentationProfile::Disabled
        || !metal_presentation::Pending::enabled(
            state
                .game_pacer
                .as_ref()
                .is_some_and(|p| p.overlap.active()),
        )
    {
        return None;
    }
    let size = drawable_size(&state.window);
    if (size.width, size.height) != (state.config.width, state.config.height)
        || size.width == 0
        || size.height == 0
        || state.renderer.adapter.get_info().backend != wgpu::Backend::Metal
    {
        return None;
    }
    metal_presentation::Pending::start(
        &state.surface,
        &state.renderer.device,
        presentation == PresentationProfile::PresentedAndGpu,
        events?.clone(),
        &state.game_pacer.as_ref()?.gate,
    )
}

impl<C: Component> Application<C> {
    pub(super) fn prepare_canvases(&mut self) {
        let canvas_available = {
            let _scope = self.tasks.enter();
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            self.state
                .as_mut()
                .is_some_and(|state| state.renderer.prepare_canvas_frame(self.frame.scene()))
        };
        if canvas_available {
            self.refresh_after_update(false);
        }
    }

    fn run_frame_animations(&mut self) -> (bool, bool) {
        if !self.session.timers.has_frame_animations() {
            return (false, false);
        }
        let mut ran = false;
        let mut redraw = false;
        let mut deliveries = self
            .session
            .timers
            .frame_deliveries(Instant::now())
            .into_iter()
            .peekable();
        while let Some(delivery) = deliveries.next() {
            let fired = {
                let _callback = self
                    .frame_profiler
                    .as_ref()
                    .and_then(|p| p.phase(Phase::Callback));
                self.session
                    .timers
                    .fire_frame_group(delivery, &mut deliveries, || {
                        self.focus_requests.is_empty()
                            && self.scroll_requests.is_empty()
                            && !self.input.has_pending_swipe_events()
                    })
            };
            if fired {
                ran = true;
                redraw |= self.prepare_after_update(false, true, |_| {});
            }
        }
        (ran, redraw)
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn can_reuse_mobile_presentation(&self) -> bool {
        use xrack_runtime::SceneFeature;

        let (Some(state), Some(frame)) = (&self.state, self.frame.prepared()) else {
            return false;
        };
        #[cfg(target_os = "android")]
        if state.window.redraw_pending() {
            return false;
        }
        let Some((revision, scene)) = &state.mobile_presented_frame else {
            return false;
        };
        let size = drawable_size(&state.window);
        if *revision != frame.generation()
            || scene.as_ptr() != Rc::as_ptr(frame.scene())
            || size.width != state.config.width
            || size.height != state.config.height
            || !state.window.has_focus()
            || self.session.cache().is_dirty()
            || state.renderer.needs_redraw()
            || self.loader_redraw
            || self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty()
            || self.input.has_pending_swipe_events()
            || self.input.has_system_back_offset()
            || self.transition.running(Duration::ZERO)
            || self.stack_transitions.is_active()
            || self.input.scroll_motion_deadline().is_some()
            || self.input.delay_deadline().is_some()
            || self.button_animations.deadline().is_some()
        {
            return false;
        }
        // These renderers and playback queues can update pixels without replacing the layout.
        let now = Instant::now();
        self.media.deadline(now).is_none()
            && self.image_playback.deadline().is_none()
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

    /// Sample the display tick and return the work needed for a paint, if any.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn mobile_display_frame(&mut self) -> Option<FrameCallbacks> {
        if let Some(state) = &self.state {
            state.animation_rate.sampled(Instant::now());
        }
        if !self.session.timers.has_frame_animations() || !self.can_reuse_mobile_presentation() {
            return Some(FrameCallbacks::Pending);
        }
        let (ran, redraw) = self.run_frame_animations();
        if redraw || !self.can_reuse_mobile_presentation() {
            return Some(FrameCallbacks::Sampled(ran));
        }
        if let Some(profiler) = &mut self.frame_profiler {
            profiler.preparation = Default::default();
        }
        if self.session.timers.has_frame_animations()
            && let Some(state) = &self.state
        {
            state.request_animation_frame(&mut self.animation_wake);
        }
        None
    }

    pub(crate) fn redraw(&mut self, display_tick: bool) -> Result<(), String> {
        let mut span = self
            .frame_profiler
            .as_ref()
            .and_then(|p| p.phase(Phase::Redraw));
        if let Some(s) = &mut span {
            s.resume_in(Phase::Events);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        if let Some(state) = &mut self.state {
            if let Some(events) = &self.events
                && state.pipeline.defer(events)
            {
                return Ok(());
            }
            // A successful readiness check guarantees a reply or disconnect.
            // Hosts without a proxy retain the synchronous fence.
            if let Some(timing) = state.pipeline.drain()?
                && let Some(profiler) = &mut self.frame_profiler
            {
                profiler.pipeline_complete(timing);
            }
        }
        // Further redraw requests can arrive while a drawable is pending.
        // Coalesce them without ticking animations or acquiring another one.
        #[cfg(target_os = "macos")]
        if self
            .state
            .as_ref()
            .and_then(|s| s.ui_acquire.as_ref())
            .is_some_and(metal_presentation::UiAcquire::park)
        {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        let mut completed = None;
        #[cfg(target_os = "macos")]
        let (resumed, prepare_ahead) = if let Some(state) = &mut self.state
            && let Some(pacer) = state.game_pacer.as_mut()
        {
            let now = Instant::now();
            let size = drawable_size(&state.window);
            let visible = self.frame_presentation != PresentationProfile::Disabled
                && size.width > 0
                && size.height > 0
                && (size.width, size.height) == (state.config.width, state.config.height);
            if let Some(wait) = pacer.drawable.as_ref() {
                // Capacity was already checked and no other frame may submit
                // on this window until the pending request is consumed.
                if wait.task.park() {
                    if let Some(s) = &mut span {
                        s.resume_in(Phase::Drawable);
                    }
                    return Ok(());
                }
                let ran = wait.sampled;
                completed = pacer.drawable.take();
                (Some(ran), false)
            } else {
                match pacer.gate.begin(now, visible) {
                    Ok(turn) => turn,
                    Err(retry) => {
                        // Let the layer wait overlap the existing input hold.
                        // when_available still delays nextDrawable until the
                        // preceding submission has freed a GPU slot. The UI
                        // and simulation remain unsampled until begin succeeds.
                        if pacer.prefetch_on_wait(visible) {
                            let pending = prefetch(
                                state,
                                self.game_window,
                                self.frame_presentation,
                                self.events.as_ref(),
                            );
                            if let Some(pacer) = state.game_pacer.as_mut() {
                                pacer.scheduled = pending;
                            }
                        }
                        if let Some(profile) = &mut self.frame_profiler {
                            profile.wait_for_gpu(now);
                        }
                        if let Some(s) = &mut span {
                            s.resume_in(Phase::Gate);
                        }
                        self.animation_wake = Some(retry);
                        return Ok(());
                    }
                }
            }
        } else {
            (None, false)
        };
        #[cfg(not(target_os = "macos"))]
        let resumed: Option<bool> = None;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.game_budget.is_some()
            && let Some(profile) = &mut self.frame_profiler
        {
            profile.start_game_frame(Instant::now(), false);
        }
        if let Some(pacer) = self.state.as_mut().and_then(|s| s.game_pacer.as_mut()) {
            let now = Instant::now();
            if let Some(profile) = &mut self.frame_profiler {
                profile.start_game_frame(now, resumed.is_some());
                #[cfg(target_os = "macos")]
                if resumed.is_none() {
                    profile.input_timing(pacer.gate.input_timing());
                }
            }
            if resumed.is_none() {
                pacer.sampled(now);
            }
        }
        #[cfg(target_os = "ios")]
        if !self.ios_application_active {
            return Ok(());
        }
        // Let UIKit commit the storyboard before the first expensive PSO
        // compilation. A missing display link must never block a first paint.
        #[cfg(target_os = "ios")]
        if let Some(state) = &self.state
            && let Some(clock) = &state.ios_frame_clock
            && state
                ._ios_scene_binding
                .as_ref()
                .is_some_and(|b| b.showing_launch())
        {
            clock.request();
            return Ok(());
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(state) = &self.state {
            state.animation_rate.sampled(Instant::now());
        }
        // Overlap a possibly blocked nextDrawable with preparation on the UI
        // thread. The in-flight gate above still bounds actual submissions.
        #[cfg(target_os = "macos")]
        if let Some(wait) = &completed
            && let Some(profile) = &mut self.frame_profiler
        {
            profile.drawable_wait(wait.since.elapsed());
        }
        #[cfg(target_os = "macos")]
        let mut pending_drawable = completed
            .map(|wait| wait.task)
            .or_else(|| self.state.as_mut()?.game_pacer.as_mut()?.scheduled.take())
            .or_else(|| {
                prefetch(
                    self.state.as_ref()?,
                    self.game_window,
                    self.frame_presentation,
                    self.events.as_ref(),
                )
            });
        let _canvas = self.canvas_callback_scope();
        let loader_redraw = std::mem::take(&mut self.loader_redraw);
        if loader_redraw
            || self.component.scene_dirty()
            || (self.state.is_some() && self.session.cache().slider_preview_changed(&self.input))
        {
            self.refresh_dependencies();
        }
        // Mounting can invalidate bindings that read Loader.status in the same scene.
        if loader_redraw && self.component.scene_dirty() {
            self.refresh_dependencies();
        }
        let now = Instant::now();
        self.tick_button_holds(now);
        self.tick_table_hold(now);
        self.tick_pointer_hold(now);
        self.tick_touch_hold(now);
        let animating = self.transition.running(Duration::ZERO);
        let elapsed = self.transition_epoch.elapsed();
        let tumbler = self.frame.layout().map_or_else(Default::default, |layout| {
            self.input
                .advance_tumbler_motion(self.frame.scene(), layout, now)
        });
        if let Some(control) = tumbler.control {
            self.apply_control(control);
        }
        let scrolled = self.frame.layout().is_some_and(|layout| {
            self.input
                .advance_scroll_motion(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_drag_scroll(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_column_move(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_row_move(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_drag_selection(self.frame.scene(), layout, now)
        });
        if scrolled || tumbler.scrolled {
            self.relayout_after_scroll();
        } else if animating
            || self.frame.layout().is_none()
            || (self.state.is_some() && self.session.cache().slider_preview_changed(&self.input))
        {
            self.prepare_frame(elapsed);
        }
        self.prepare_canvases();
        #[cfg(target_os = "android")]
        let early_callbacks = if display_tick {
            match self.mobile_display_frame() {
                Some(FrameCallbacks::Sampled(ran)) => Some(ran),
                Some(FrameCallbacks::Pending) => None,
                None => return Ok(()),
            }
        } else {
            None
        };
        #[cfg(not(target_os = "android"))]
        let _ = display_tick;
        // The window worker consumes an immutable batch. Tick once per
        // redraw, after handoff, so layout for the next frame can overlap it.
        // A double buffered Metal game keeps its own drawable prefetcher
        // and GPU ticket. Only the immutable encoder batch crosses threads.
        #[cfg(target_os = "macos")]
        let game_pipeline = self.frame_presentation != PresentationProfile::Disabled
            && self.state.as_ref().is_some_and(|s| {
                s.renderer.adapter.get_info().backend == wgpu::Backend::Metal
                    && s.game_pacer
                        .as_ref()
                        .is_some_and(|p| p.gate.permits_handoff())
            });
        #[cfg(not(any(
            target_os = "macos",
            target_os = "android",
            target_os = "ios",
            target_family = "wasm"
        )))]
        let game_pipeline = self
            .game_window
            .is_some_and(GameWindowOptions::overlaps_submission)
            && self.state.as_ref().is_some_and(|state| {
                matches!(
                    state.renderer.adapter.get_info().backend,
                    wgpu::Backend::Dx12 | wgpu::Backend::Vulkan
                )
            });
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        let pipeline = (self.game_window.is_none() || game_pipeline)
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.renderer.supports_window_handoff());
        #[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
        let pipeline = false;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let early_callbacks =
            if pipeline && (self.game_window.is_none() || !cfg!(target_os = "macos")) {
                Some(false)
            } else if self.game_window.is_some()
                && self.state.as_ref().is_some_and(|s| {
                    let size = drawable_size(&s.window);
                    size.width > 0 && size.height > 0
                })
            {
                // The previous GPU submission may still own the drawable. Run
                // the frame work in that interval, after draining input events.
                Some(resumed.unwrap_or_else(|| self.run_frame_animations().0))
            } else {
                None
            };
        #[cfg(target_os = "windows")]
        let early_callbacks = if pipeline
            && self.state.as_ref().is_some_and(|s| s.pipeline.missed_step)
            && self.session.timers.fixed_step_due(Instant::now())
        {
            Some(self.run_frame_animations().0)
        } else {
            early_callbacks
        };
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        let size = drawable_size(&state.window);
        // CPU work can hide a full GPU queue. If it did not cover the
        // entire wait, resume on the completion event, without blocking
        // the event loop, acquiring a drawable, or ticking twice.
        #[cfg(target_os = "macos")]
        if prepare_ahead && let Some(pacer) = state.game_pacer.as_mut() {
            let now = Instant::now();
            let retry = pacer
                .gate
                .after_prepare(now, early_callbacks.unwrap_or(false));
            if let Some(profile) = &mut self.frame_profiler {
                profile.prepared_ahead(retry.is_some());
            }
            if let Some(retry) = retry {
                if let Some(profile) = &mut self.frame_profiler {
                    profile.wait_for_gpu(now);
                }
                if let Some(s) = &mut span {
                    s.resume_in(Phase::Gate);
                }
                // The completion starts this task even while the UI is
                // processing input. Resume with the original request.
                pacer.scheduled = pending_drawable;
                self.animation_wake = Some(retry);
                return Ok(());
            }
        }
        // The worker may still own the layer lock. Never block the event
        // loop in recv or resize the same layer before draining the request.
        #[cfg(target_os = "macos")]
        if pending_drawable
            .as_ref()
            .is_some_and(metal_presentation::Pending::park)
            && let Some(pacer) = &mut state.game_pacer
        {
            if let Some(s) = &mut span {
                s.resume_in(Phase::Drawable);
            }
            pacer.drawable = pending_drawable.map(|task| metal_presentation::Waiting {
                task,
                sampled: early_callbacks.unwrap_or(false),
                since: Instant::now(),
            });
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        let mut ready = state
            .ui_acquire
            .take()
            .map(|job| job.finish(&state.surface))
            .transpose()?;
        if size.width == 0 || size.height == 0 {
            self.session.timers.reset_frame_baselines();
            return Ok(());
        }
        // Drain and release a prefetched texture before resizing its layer.
        if (state.config.width, state.config.height) != (size.width, size.height) {
            #[cfg(target_os = "macos")]
            drop(ready.take());
            #[cfg(target_os = "macos")]
            if let Some(pending) = pending_drawable.take() {
                drop(pending.finish(&state.surface));
            }
            state.configure_surface(size)?;
        }
        // Acquire only after the previous submission has released this
        // surface. Under pressure, let the event loop serve input and other
        // windows until Metal has the next drawable. No GPU fence is elided.
        #[cfg(target_os = "macos")]
        if pipeline
            && self.game_window.is_none()
            && ready.is_none()
            && metal_presentation::Pending::enabled(state.ui_overlap.active())
            && state.renderer.adapter.get_info().backend == wgpu::Backend::Metal
            && let Some(events) = self.events.clone()
            && let Some(job) = metal_presentation::UiAcquire::start(
                &state.surface,
                &state.renderer.device,
                self.frame_presentation,
                events,
            )
        {
            if job.park() {
                if let Some(s) = &mut span {
                    s.resume_in(Phase::Drawable);
                }
                state.ui_acquire = Some(job);
                return Ok(());
            }
            ready = Some(job.finish(&state.surface)?);
        }
        #[cfg(target_os = "macos")]
        if let Some(output) = &ready {
            state.ui_overlap.observe(output.waiting);
            if let Some(profiler) = self.frame_profiler.as_mut() {
                profiler.drawable_wait(output.elapsed);
                if output.regular.is_some() {
                    profiler.drawable(output.waiting, true);
                }
            }
        }
        let inspector = self.component.window_inspector(&self.base_scene);
        let profile = inspector.as_ref().filter(|inspector| inspector.profiling());
        state.renderer.set_scene_observation(
            self.component.source_generation(),
            profile.is_some() || self.frame_profiler.is_some(),
        );
        state
            .renderer
            .set_viewport_statistics_enabled(profile.is_some());
        if let Some(s) = &mut span {
            s.next(Phase::Acquire);
        }
        let acquire_start = self.frame_profiler.is_some().then(Instant::now);
        #[cfg(target_os = "macos")]
        let prefetched = pending_drawable.is_some() || ready.is_some();
        #[cfg(target_os = "macos")]
        let metal_frame = if let Some(output) = ready.as_mut() {
            output.native.take()
        } else if let Some(pending) = pending_drawable {
            pending.finish(&state.surface)
        } else if self.frame_presentation != PresentationProfile::Disabled {
            metal_presentation::acquire(
                &state.surface,
                &state.renderer.device,
                self.frame_presentation == PresentationProfile::PresentedAndGpu,
            )
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let native = metal_frame.is_some();
        #[cfg(target_os = "macos")]
        if let Some(frame) = &metal_frame {
            if let Some(pacer) = &mut state.game_pacer {
                pacer.overlap.observe(frame.acquire_us);
            } else if !prefetched {
                state.ui_overlap.observe(frame.acquire_us);
            }
            if let Some(profile) = &mut self.frame_profiler {
                profile.drawable(frame.acquire_us, prefetched);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let native = false;
        let (frame, suboptimal) = if native {
            (None, false)
        } else {
            #[cfg(target_os = "macos")]
            let acquiring = (self.frame_presentation == PresentationProfile::PresentedAndGpu)
                .then(Instant::now);
            #[cfg(target_os = "macos")]
            let texture = if let Some(texture) = ready.and_then(|output| output.regular) {
                texture
            } else {
                let start = Instant::now();
                let texture = state.surface.get_current_texture();
                if pipeline {
                    state.ui_overlap.observe(start.elapsed().as_micros() as u64);
                }
                texture
            };
            #[cfg(not(target_os = "macos"))]
            let texture = state.surface.get_current_texture();
            #[cfg(target_os = "macos")]
            if let Some(acquiring) = acquiring {
                eprintln!(
                    "xrack_metal event=surface_acquire elapsed_us={}",
                    acquiring.elapsed().as_micros()
                );
            }
            match texture {
                wgpu::CurrentSurfaceTexture::Success(frame) => (Some(frame), false),
                wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (Some(frame), true),
                wgpu::CurrentSurfaceTexture::Timeout => {
                    state.window.request_redraw();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Occluded => {
                    self.session.timers.reset_frame_baselines();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Outdated => {
                    state.configure_surface(drawable_size(&state.window))?;
                    self.relayout();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    let size = drawable_size(&state.window);
                    if size.width == 0 || size.height == 0 {
                        return Ok(());
                    }
                    state.surface = state
                        .renderer
                        .instance
                        .create_surface(state.window.clone())
                        .map(Arc::new)
                        .map_err(|e| e.to_string())?;
                    state.configure_surface(size)?;
                    self.relayout();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    return Err("GPU surface validation failed".into());
                }
            }
        };
        if let Some(s) = &mut span {
            s.next(Phase::EncodeSetup);
        }
        let acquire_us = acquire_start.map_or(0, |start| {
            xrack_runtime::frame_profile::micros(start.elapsed())
        });
        // A handoff can precede the next simulation step by less than the
        // swapchain wait. Fill that otherwise duplicate frame with the tick
        // which became due during acquisition. No speculative advancement.
        #[cfg(target_os = "windows")]
        let early_callbacks = if std::mem::take(&mut state.pipeline.missed_step)
            && early_callbacks != Some(true)
            && pipeline
            && self.session.timers.fixed_step_due(Instant::now())
        {
            None
        } else {
            early_callbacks
        };
        // If we sampled the callbacks while checking for visual changes, use
        // those results for this draw. Other frames sample after acquisition.
        #[cfg(not(target_os = "ios"))]
        let ran_frame_callbacks = early_callbacks.unwrap_or_else(|| self.run_frame_animations().0);
        #[cfg(target_os = "ios")]
        let ran_frame_callbacks = match self.ios_frame_callbacks.take() {
            Some(FrameCallbacks::Sampled(ran)) => ran,
            Some(FrameCallbacks::Pending) => self.run_frame_animations().0,
            None if state.ios_frame_clock.is_none() => self.run_frame_animations().0,
            // UIKit can request a paint independently of the animation clock.
            None => false,
        };
        let animating = if ran_frame_callbacks {
            self.transition.running(Duration::ZERO)
        } else {
            animating
        };
        let elapsed = if ran_frame_callbacks {
            self.transition_epoch.elapsed()
        } else {
            elapsed
        };
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        let target = frame.as_ref().map(|frame| &frame.texture);
        #[cfg(target_os = "macos")]
        let target = target.or_else(|| metal_frame.as_ref().map(|frame| &frame.texture));
        let target = target.ok_or("missing window drawable")?;
        self.stack_transitions.advance(Instant::now());
        let prepared = self
            .frame
            .prepared()
            .ok_or("layout was not prepared for the window")?;
        let (scene, layout) = prepared.parts();
        let pointer_changed = self.input.sync_stack_transitions(&self.stack_transitions);
        if pointer_changed {
            self.input.reconcile(scene, layout);
        }
        let outline = inspector.as_ref().and_then(|inspector| {
            if let Some((path, object)) = inspector.spatial_selection_path() {
                let node = scene.at_path(&path)?;
                let item = layout.at_path(&path).filter(|item| item.visible)?;
                let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    node.properties.get("model")
                else {
                    return None;
                };
                let row = u32::try_from(model.named_row(&object)?).ok()?;
                let gizmo = xrack_runtime::scene3d::inspect_scene_transform(
                    node,
                    [item.bounds.width.into(), item.bounds.height.into()],
                    row,
                )?;
                let point = item.map_to_window(Point {
                    x: item.bounds.x + gizmo.origin.x.0 as f32,
                    y: item.bounds.y + gizmo.origin.y.0 as f32,
                });
                return Some(xrack_layout::Rect::new(
                    point.x - 9.0,
                    point.y - 9.0,
                    18.0,
                    18.0,
                ));
            }
            let path = inspector.selected_path()?;
            let item = layout.at_path(&path).filter(|item| item.visible)?;
            Some(item.visible_window_bounds(item.bounds))
        });
        state.renderer.set_inspection_outline(outline);
        if let Some(profiler) = &mut self.frame_profiler {
            profiler.arm_pass_capture(&mut state.renderer);
        }
        if let Some(quality) = self.render_quality {
            state.renderer.set_render_quality(quality);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        if pipeline {
            state.renderer.arm_window_handoff();
        }
        if state.config.format == wgpu::TextureFormat::Rgba8Unorm
            && state
                .config
                .view_formats
                .contains(&wgpu::TextureFormat::Rgba8UnormSrgb)
        {
            state.renderer.arm_window_underlay(target);
        }
        let mut draw = || {
            state
                .renderer
                .draw_window_prepared(
                    scene,
                    layout,
                    target,
                    state.window.scale_factor() as f32,
                    &self.input,
                    &self.stack_transitions,
                )
                .map(|_| ())
        };
        if let Some(s) = &mut span {
            s.next(Phase::Encode);
        }
        let render_sample = if profile.is_some() || self.frame_profiler.is_some() {
            let mut result = Ok(());
            let sample = xrack_runtime::update_profile::measure(|| {
                if let Some(profiler) = &mut self.frame_profiler {
                    (result, profiler.encoding) = xrack_renderer_wgpu::measure_encoding(&mut draw);
                } else {
                    result = draw();
                }
            });
            result?;
            sample
        } else {
            draw()?;
            None
        };
        if let Some(s) = &mut span {
            s.next(Phase::Present);
        }
        if animating {
            self.animation_wake = match self.transition.next_frame(elapsed) {
                Some(next) if next > elapsed => self.transition_epoch.checked_add(next),
                Some(_) => {
                    let mut fallback = None;
                    state.request_animation_frame(&mut fallback);
                    fallback
                }
                None => {
                    self.transition = SceneTransition::default();
                    None
                }
            };
        }
        #[cfg(not(target_os = "android"))]
        state.window.pre_present_notify();
        let feedback = profile.map(|inspector| inspector.presentation_feedback());
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        let frame_number = self.frame_profiler.as_ref().map_or(0, |p| p.next_frame().1);
        if frame.is_some()
            && let Some(budget) = self.game_budget
        {
            self.game_budget_frames = self.game_budget_frames.wrapping_add(1);
            if self.game_budget_frames.is_multiple_of(120) {
                let _ = state.renderer.maintain_game_gpu_budget(budget);
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        let frame = if pipeline && let Some(drawable) = frame {
            let queue = state.renderer.queue.clone();
            state
                .pipeline
                .dispatch(&mut state.renderer, frame_number, move || {
                    queue.present(drawable);
                    Ok(())
                });
            None
        } else {
            frame
        };
        if let Some(frame) = frame {
            state.renderer.queue.present(frame);
            #[cfg(target_os = "ios")]
            if let Some(binding) = &mut state._ios_scene_binding {
                binding.finish_launch();
            }
            #[cfg(any(target_os = "ios", target_os = "android"))]
            if self.game_budget.is_some()
                && self.frame_profiler.is_some()
                && state.mobile_presented_frame.is_none()
            {
                eprintln!(
                    "XRack first submission {:?}",
                    state.renderer.game_gpu_usage()
                );
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            if let Some(monitor) = &mut self.submission_monitor {
                monitor.submitted(Instant::now(), [state.config.width, state.config.height]);
            }
            // A successful launch is not enough for device automation. Acknowledge
            // the first actual surface submission, never an offscreen render or a
            // later reconfiguration of the same surface.
            #[cfg(any(target_os = "android", all(target_os = "ios", target_abi = "sim")))]
            if state.mobile_presented_frame.is_none() {
                static FIRST: std::sync::Once = std::sync::Once::new();
                FIRST.call_once(|| {
                    #[cfg(target_os = "android")]
                    android::application::first_frame_submitted(&state.android_app);
                    #[cfg(target_os = "ios")]
                    {
                        let tmp = std::env::temp_dir();
                        let pending = tmp.join(".xrack-await-frame");
                        if pending.is_file() {
                            let ready = tmp.join(format!(".xrack-frame-{}", std::process::id()));
                            let _ = std::fs::rename(pending, ready);
                        }
                    }
                });
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                state.mobile_presented_frame =
                    Some((prepared.generation(), Rc::downgrade(prepared.scene())));
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(frame) = metal_frame {
            let cadence = state.renderer.presentation_cadence_feedback();
            let timeline = self.frame_profiler.as_ref().map(|p| p.presentation());
            let input_at = self.profile_input_at;
            let timer = self.timer_presentation.stamp(&self.base_scene);
            let pending = state
                .game_pacer
                .as_ref()
                .zip(self.events.as_ref())
                .map(|(p, e)| {
                    (
                        p.gate.submit(),
                        e.clone(),
                        self.game_window.map_or(0, |o| o.frame_rate_limit),
                    )
                });
            if pipeline {
                let acquired = frame.transfer();
                let device = state.renderer.device.clone();
                state.pipeline.dispatch_with_tail(
                    &mut state.renderer,
                    frame_number,
                    move || {
                        objc2::rc::autoreleasepool(|_| {
                            let frame = acquired.take();
                            let result = frame.encode_present(
                                &device,
                                (feedback, cadence),
                                timeline,
                                input_at,
                                timer,
                                pending,
                            );
                            // Keep the native drawable alive until wgpu has
                            // submitted the render and presentation commands.
                            match result {
                                Ok(tail) => (tail, (frame, Ok(()))),
                                Err(error) => ([None, None], (frame, Err(error))),
                            }
                        })
                    },
                    |(_frame, result)| result,
                );
            } else {
                let tail = frame.encode_present(
                    &state.renderer.device,
                    (feedback, cadence),
                    timeline,
                    input_at,
                    timer,
                    pending,
                )?;
                state.renderer.queue.submit(tail.into_iter().flatten());
            }
            if profile.is_none() && self.frame_profiler.is_none() {
                self.profile_input_at = None;
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = feedback;
        let submitted_at = self.frame_profiler.is_some().then(Instant::now);
        if let Some(notify) = self.first_submission.take() {
            notify();
        }
        if let Some(inspector) = profile {
            inspector.set_viewport_statistics(
                state
                    .renderer
                    .viewport_statistics()
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if let Some(sample) = render_sample {
            let micros = self
                .profile_input_at
                .take()
                .map(|start| xrack_runtime::frame_profile::micros(start.elapsed()));
            if let Some((profiler, submitted_at)) = self.frame_profiler.as_mut().zip(submitted_at) {
                profiler.observe("render", &sample);
                profiler.submit(
                    xrack_runtime::frame_profile::Frame {
                        revision: prepared.generation(),
                        acquire_us,
                        draw_us: sample.cpu_micros,
                        submissions: sample.gpu_submissions,
                        input_to_submit_us: micros,
                        ..Default::default()
                    },
                    submitted_at,
                    [state.config.width, state.config.height],
                    state.renderer.scene_draw_stats(),
                );
            }
            if let Some(inspector) = profile {
                inspector.push_render_sample(
                    sample,
                    micros,
                    prepared.generation(),
                    state.renderer.scene_changes(),
                );
                #[cfg(not(any(
                    target_os = "android",
                    target_os = "ios",
                    target_family = "wasm"
                )))]
                state
                    .pipeline
                    .observe(self.events.as_ref(), inspector.worker_observer());
            }
        }
        if self.loader_frame_scene.as_ptr() != Rc::as_ptr(self.frame.scene()) {
            self.loader_frame_scene = Rc::downgrade(self.frame.scene());
            if xrack_runtime::finish_loader_frame(self.frame.scene()) {
                self.loader_redraw = true;
                state.request_animation_frame(&mut self.animation_wake);
            }
        }
        let completion = state.renderer.take_painted_combo_completion();
        self.input
            .set_painted_combo_completion(completion.filter(|_| state.window.has_focus()));
        // A deferred minimap may have received its final edit already.
        // Keep an earlier animation deadline if another subsystem owns it.
        if let Some(due) = state.renderer.viewport_redraw_deadline() {
            self.animation_wake = Some(self.animation_wake.map_or(due, |old| old.min(due)));
        }
        let canvas_updated = state.renderer.finish_canvas_frame(scene, layout);
        if canvas_updated
            || state.renderer.needs_redraw()
            || self.stack_transitions.is_active()
            || (self.session.timers.has_frame_animations()
                && !(cfg!(target_os = "windows") && pipeline && state.game_pacer.is_none()))
            || (ran_frame_callbacks
                && (self.component.scene_dirty()
                    || self.session.cache().is_dirty()
                    || self.input.has_pending_swipe_events()
                    || !self.focus_requests.is_empty()
                    || !self.scroll_requests.is_empty()))
        {
            state.request_animation_frame(&mut self.animation_wake);
        }
        if suboptimal {
            state.configure_surface(drawable_size(&state.window))?;
            self.relayout();
        } else if pointer_changed {
            self.publish_hover();
        }
        if animating && !self.transition.running(Duration::ZERO) {
            self.update_accessibility();
        }
        #[cfg(target_os = "ios")]
        if let Some(state) = &mut self.state
            && state
                .ios_scroll_announcement
                .as_ref()
                .is_some_and(|scroll| scroll.ready(&self.stack_transitions))
            && let Some(scroll) = state.ios_scroll_announcement.take()
            && let Some(layout) = self.frame.layout()
            && self
                .input
                .accessibility_target(self.frame.scene(), layout, &scroll.target.path)
                .as_ref()
                == Some(&scroll.target)
        {
            scroll.announce(self.frame.scene(), layout);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        if pipeline && self.session.timers.has_frame_animations() {
            let start = Instant::now();
            let (ran, changed) = self.run_frame_animations();
            if let Some(state) = &mut self.state {
                #[cfg(target_os = "macos")]
                if let Some(pacer) = &mut state.game_pacer {
                    pacer.gate.prepared_for_handoff(ran);
                }
                #[cfg(target_os = "windows")]
                {
                    state.pipeline.missed_step = !ran && !changed;
                    if state.game_pacer.is_none()
                        && !changed
                        && self.session.timers.has_frame_animations()
                        && !state.pipeline.defer_fixed_redraw(
                            &self.session.timers,
                            &mut self.animation_wake,
                            Instant::now(),
                        )
                    {
                        state.request_animation_frame(&mut self.animation_wake);
                    }
                }
                if ran {
                    state.pipeline.prepared(start, Instant::now());
                }
                if changed {
                    state.window.request_redraw();
                }
            }
        }
        Ok(())
    }
}
