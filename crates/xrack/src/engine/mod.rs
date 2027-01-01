//! Native, fixed-step game orchestration. ECS storage remains independent
//! of the GPU device, the UI event loop and background loading tasks.
use crate::{
    assets::AssetUsage,
    ecs::World,
    game::{Advance, FixedTime, GameApp, GameError, GameHost, transport::Traffic},
    renderer::{
        Renderer,
        gpu_world::{TextureLimits, WorldReservation},
    },
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
#[cfg(feature = "studio")]
pub mod frames;
mod launch;
pub use launch::{GameScreen, run_game};
mod content;
mod diagnostics;
mod grid;
pub use grid::*;
mod native;
mod regions;
mod render;
mod viewport;
mod views;
pub use content::*;
pub use diagnostics::*;
pub use native::*;
pub use regions::*;
pub use render::*;
pub use views::{SceneBudget, SceneReport, WorldViews};

/// Admission budgets in bytes. Render sources and the stream share a CPU
/// ceiling. Page arrays count towards both their own limit and GPU storage.
#[derive(Clone, Copy, Debug)]
pub struct MemoryLimits {
    pub cpu_bytes: u64,
    pub gpu_bytes: u64,
    pub textures: TextureLimits,
}
impl Default for MemoryLimits {
    fn default() -> Self {
        Self {
            cpu_bytes: 512 << 20,
            gpu_bytes: 1024 << 20,
            textures: Default::default(),
        }
    }
}
impl MemoryLimits {
    fn check(self, usage: WorldReservation) -> Result<(), String> {
        if usage.source_bytes > self.cpu_bytes {
            return Err("render source budget exceeded".into());
        }
        if usage.atlas_bytes > self.textures.atlas_bytes
            || usage.buffer_bytes.saturating_add(usage.atlas_bytes) > self.gpu_bytes
        {
            return Err("render device budget exceeded".into());
        }
        Ok(())
    }
}

/// Optional host-side fixed-step work. Runs even when a frame catches up
/// multiple ticks. The headless adapter has no asset or device dependency.
pub trait WorldStage {
    fn prepare(
        &mut self,
        world: &mut World,
        time: FixedTime,
        available: u64,
    ) -> Result<(), GameError>;
    fn usage(&self) -> AssetUsage;
    fn trim(&mut self);
    fn streaming(&self) -> StreamMetrics;
    fn complete(&mut self, _: &mut World) -> Result<usize, GameError> {
        Ok(0)
    }
    fn drain(&mut self, world: &mut World) -> Result<(), GameError>;
}
impl WorldStage for () {
    fn prepare(&mut self, _: &mut World, _: FixedTime, _: u64) -> Result<(), GameError> {
        Ok(())
    }
    fn usage(&self) -> AssetUsage {
        AssetUsage {
            resident_bytes: 0,
            pinned_bytes: 0,
            loading_bytes: 0,
            evictions: 0,
        }
    }
    fn trim(&mut self) {}
    fn streaming(&self) -> StreamMetrics {
        StreamMetrics::default()
    }
    fn drain(&mut self, _: &mut World) -> Result<(), GameError> {
        Ok(())
    }
}

/// Owner-thread frame bookkeeping, kept outside scoped ECS worker jobs.
#[doc(hidden)]
pub struct RuntimeTick {
    start: Instant,
    available: u64,
    streaming: StreamMetrics,
    load_time: Duration,
}
impl RuntimeTick {
    fn prepare(
        &mut self,
        stage: &mut impl WorldStage,
        world: &mut World,
        time: FixedTime,
    ) -> Result<(), GameError> {
        let at = Instant::now();
        stage.prepare(world, time, self.available)?;
        self.streaming.merge(stage.streaming());
        self.load_time += at.elapsed();
        Ok(())
    }
}
impl<H: GameHost, S: WorldStage> crate::game::worlds::ParallelSession for GameRuntime<H, S> {
    type Boundary = RuntimeTick;
    fn begin_tick(&mut self, next: FixedTime) -> Result<Self::Boundary, GameError> {
        self.begin_world_tick(next)
    }
    fn end_tick(&mut self, _: FixedTime, frame: Self::Boundary) -> Result<(), GameError> {
        self.end_world_tick(frame).map(drop)
    }
}

pub struct GameRuntime<H = (), S = ()> {
    pub app: GameApp<H>,
    pub render: RenderWorld,
    pub stage: S,
    pub history: FrameHistory,
    limits: MemoryLimits,
    detail: Option<LodBudget>,
    traffic: Traffic,
    profiling: bool,
    frames: u64,
    closed: bool,
}
impl<H: GameHost, S: WorldStage> crate::game::WorldSession for GameRuntime<H, S> {
    type Host = H;
    fn app(&self) -> &GameApp<H> {
        &self.app
    }
    fn app_mut(&mut self) -> &mut GameApp<H> {
        &mut self.app
    }
    fn shutdown_world(&mut self) -> Result<(), GameError> {
        self.shutdown()
    }
}

impl<H: GameHost, S: WorldStage> crate::game::GameSession for GameRuntime<H, S> {
    fn clock(&self) -> FixedTime {
        self.app.time()
    }
    fn simulation_state(&self) -> crate::game::SimulationState {
        self.app.simulation_state()
    }
    fn set_paused(&mut self, paused: bool) {
        self.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), GameError> {
        self.step().map(|_| ())
    }
}

impl<H: GameHost> GameRuntime<H> {
    pub fn new(app: GameApp<H>) -> Self {
        Self::with_stage(app, ())
    }
}
impl<H: GameHost, S: WorldStage> GameRuntime<H, S> {
    pub fn with_stage(app: GameApp<H>, stage: S) -> Self {
        Self {
            app,
            stage,
            history: FrameHistory::default(),
            render: RenderWorld::default(),
            limits: MemoryLimits::default(),
            detail: None,
            traffic: Traffic::snapshot(),
            profiling: false,
            frames: 0,
            closed: false,
        }
    }
    /// Display resolution and simulation frequency stay fixed. Only authored
    /// geometry levels participate. No GPU timestamp means no adjustment.
    pub fn set_lod_budget(&mut self, budget: Option<LodBudget>) -> Result<(), String> {
        self.render
            .set_lod_scale(budget.as_ref().map_or(1., LodBudget::scale))?;
        self.detail = budget;
        Ok(())
    }
    pub fn set_profiling(&mut self, enabled: bool) {
        self.profiling = enabled;
        self.app.schedule.set_profiling(enabled);
        self.traffic = Traffic::snapshot();
    }
    /// Bind the device-wide physical atlas budget and enable the renderer's
    /// timestamp collector according to the current profiling setting.
    pub fn configure_renderer(&self, renderer: &mut Renderer) -> Result<(), String> {
        renderer.set_world_memory_limit(self.limits.gpu_bytes)?;
        renderer.set_world_texture_limits(self.limits.textures)?;
        renderer.set_viewport_statistics_enabled(self.profiling);
        renderer.set_lod_timing_enabled(self.detail.is_some());
        Ok(())
    }
    pub fn limits(&self) -> MemoryLimits {
        self.limits
    }
    pub fn set_limits(&mut self, limits: MemoryLimits) -> Result<(), String> {
        if limits.textures.upload_bytes_per_frame < 4 || limits.textures.atlas_bytes < 8 {
            return Err("texture budget below minimum".into());
        }
        let mut usage = self.render.reservation();
        let assets = self.stage.usage();
        usage.source_bytes = usage
            .source_bytes
            .saturating_add((assets.pinned_bytes + assets.loading_bytes) as u64);
        limits.check(usage)?;
        if usage
            .source_bytes
            .saturating_add((assets.resident_bytes - assets.pinned_bytes) as u64)
            > limits.cpu_bytes
        {
            self.stage.trim();
        }
        self.limits = limits;
        Ok(())
    }
    pub fn pause(&mut self, paused: bool) {
        self.app.pause(paused);
    }
    pub fn advance(&mut self, elapsed: Duration) -> Result<FrameSample, GameError> {
        let sample = self.run(Some(elapsed))?;
        if self.profiling {
            self.history.push(&sample);
        }
        Ok(sample)
    }
    pub fn step(&mut self) -> Result<FrameSample, GameError> {
        let sample = self.run(None)?;
        if self.profiling {
            self.history.push(&sample);
        }
        Ok(sample)
    }
    fn frame_start(&mut self) -> Result<RuntimeTick, GameError> {
        if self.closed {
            return Err(GameError::Host("runtime has been shut down".into()));
        }
        self.app.ensure_committed()?;
        let start = Instant::now();
        if self.profiling {
            self.app.schedule.begin_timing_window();
        }
        let available = self
            .limits
            .cpu_bytes
            .saturating_sub(self.render.reservation().source_bytes);
        Ok(RuntimeTick {
            start,
            available,
            streaming: StreamMetrics::default(),
            load_time: Duration::ZERO,
        })
    }
    #[doc(hidden)]
    pub fn begin_world_tick(&mut self, next: FixedTime) -> Result<RuntimeTick, GameError> {
        let mut frame = self.frame_start()?;
        frame.prepare(&mut self.stage, &mut self.app.world, next)?;
        Ok(frame)
    }
    #[doc(hidden)]
    pub fn end_world_tick(&mut self, frame: RuntimeTick) -> Result<FrameSample, GameError> {
        let sample = self.finish_frame(
            frame,
            Advance {
                steps: 1,
                dropped: Duration::ZERO,
                alpha: 1.,
            },
        )?;
        if self.profiling {
            self.history.push(&sample);
        }
        Ok(sample)
    }
    fn run(&mut self, elapsed: Option<Duration>) -> Result<FrameSample, GameError> {
        let mut frame = self.frame_start()?;
        let before =
            |world: &mut World, time: FixedTime| frame.prepare(&mut self.stage, world, time);
        let step = if let Some(delta) = elapsed {
            self.app.advance_with(delta, before)?
        } else {
            self.app.step_with(before)?;
            Advance {
                steps: 1,
                dropped: Duration::ZERO,
                alpha: 1.,
            }
        };
        self.finish_frame(frame, step)
    }
    fn finish_frame(
        &mut self,
        frame: RuntimeTick,
        step: Advance,
    ) -> Result<FrameSample, GameError> {
        let RuntimeTick {
            start,
            mut streaming,
            mut load_time,
            ..
        } = frame;
        if step.steps > 0 {
            let finish = Instant::now();
            // Streaming completion still owns a mutable world. After this
            // boundary extraction only reads committed state, and its failure
            // must keep the last good projection available for a retry.
            match self.stage.complete(&mut self.app.world) {
                Ok(blocked) => streaming.blocked += blocked,
                Err(error) => {
                    let mut committed = self.app.time();
                    committed.tick = committed.tick.saturating_sub(1);
                    self.app.fail_tick(committed);
                    return Err(error);
                }
            }
            load_time += finish.elapsed();
        } else {
            let retained = self.stage.streaming();
            streaming.catalog = retained.catalog;
            streaming.active = retained.active;
            streaming.cells = retained.cells;
            streaming.waiting = retained.waiting;
        }
        self.app.propagate();
        let simulation = start.elapsed();
        let time = self.app.time();
        let mut budget = self.limits;
        let cache = self.stage.usage();
        budget.cpu_bytes = budget
            .cpu_bytes
            .saturating_sub((cache.loading_bytes + cache.pinned_bytes) as u64);
        let extract = Instant::now();
        let render = self
            .render
            .extract(&self.app.world, time, step.alpha, budget)
            .map_err(GameError::Presentation)?;
        let memory = self.render.reservation();
        if memory
            .source_bytes
            .saturating_add((cache.resident_bytes + cache.loading_bytes) as u64)
            > self.limits.cpu_bytes
        {
            self.stage.trim();
        }
        let extraction = extract.elapsed();
        self.frames += 1;
        let traffic = Traffic::snapshot();
        let network = traffic.since(self.traffic);
        self.traffic = traffic;
        let systems = self.app.schedule.take_timing_window();
        Ok(FrameSample {
            started: start,
            ecs: self.profiling.then(|| self.app.world.storage_usage()),
            frame: self.frames,
            time,
            step,
            simulation,
            stream_time: load_time,
            extraction,
            entities: self.app.world.len(),
            render,
            memory,
            cache: self.stage.usage(),
            streaming,
            systems,
            network,
            submit: None,
            graphics: None,
        })
    }
    /// Advance simulation once for a display frame, submit exactly one
    /// extracted scene through the application's viewport and sample diagnostics.
    pub fn frame<R>(
        &mut self,
        elapsed: Duration,
        renderer: &mut Renderer,
        submit: impl FnOnce(&mut Renderer, Vec<String>) -> Result<R, String>,
    ) -> Result<(R, FrameSample), GameError> {
        self.configure_renderer(renderer).map_err(GameError::Host)?;
        self.render.configure_device(renderer);
        let mut sample = self.run(Some(elapsed))?;
        let spare = self
            .limits
            .gpu_bytes
            .saturating_sub(sample.memory.buffer_bytes)
            .saturating_sub(sample.memory.atlas_bytes);
        renderer.set_transient_cache_limit(spare);
        let at = Instant::now();
        let submitted = submit(renderer, self.render.extensions());
        // Even a failing host can already have submitted part of the frame.
        self.render.track_submission(renderer);
        let result = submitted.map_err(GameError::Presentation)?;
        sample.submit = Some(at.elapsed());
        sample.capture_graphics(renderer, &self.render);
        if let Some(detail) = &mut self.detail
            && let Some((frame, nanos)) = renderer.lod_gpu_span()
            && let Some(scale) = detail.observe(frame, Duration::from_nanos(nanos))
        {
            self.render
                .set_lod_scale(scale)
                .map_err(GameError::Presentation)?;
        }
        if self.profiling {
            self.history.push(&sample);
        }
        Ok((result, sample))
    }
    /// Shut down a world whose desktop renderer will be reused for the
    /// next level. Call between frames. A failed drain leaves the renderer
    /// intact so the host can retry. A repeated shutdown is a no-op.
    pub fn shutdown_with_renderer(&mut self, renderer: &mut Renderer) -> Result<(), GameError> {
        if !self.closed {
            self.shutdown()?;
            renderer.trim_scene_instances();
        }
        Ok(())
    }

    /// Explicitly release scene subscriptions and owned device and cell
    /// handles. The host can still inspect persistent ECS data afterwards.
    pub fn shutdown(&mut self) -> Result<(), GameError> {
        if !self.closed {
            self.stage.drain(&mut self.app.world)?;
            self.closed = true;
            self.app.host.shutdown();
            self.render.clear();
            self.app.pause(true);
        }
        Ok(())
    }
}
