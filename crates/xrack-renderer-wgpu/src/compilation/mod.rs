//! Device-local lookahead. Workers never own a scene, a renderer, or a pass.
//! Sizes in this file bound queued CPU work, not the driver's private memory.
mod archive;
pub use archive::{VulkanArchive, VulkanCheckpoint};
use std::{collections::VecDeque, sync::mpsc};
use xrack_assets::AssetPool;
pub use xrack_painter::renderer::programs::{
    CacheStats, DevicePrograms, PipelineRequest, ProgramCache,
};
use xrack_runtime::SceneScope;

// wgpu-core IDs are instance-local. Two independent Instances may both
// hand out DeviceId(0,1), even on the same adapter. Compare the actual HAL
// allocation, retained by the cache's strong Device handle, not the adapter.
pub(crate) fn device_identity(d: &wgpu::Device) -> Option<usize> {
    fn address<A: wgpu::hal::Api>(d: &wgpu::Device) -> Option<usize> {
        // SAFETY: only borrow the driver's device object while the guard
        // is alive. No HAL operation, pointer dereference or ownership transfer.
        let guard = unsafe { d.as_hal::<A>() }?;
        Some(std::ptr::from_ref(&*guard).addr())
    }
    #[cfg(target_vendor = "apple")]
    if let Some(key) = address::<wgpu::hal::api::Metal>(d) {
        return Some(key);
    }
    #[cfg(target_os = "windows")]
    if let Some(key) = address::<wgpu::hal::api::Dx12>(d) {
        return Some(key);
    }
    #[cfg(any(
        windows,
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd"
    ))]
    if let Some(key) = address::<wgpu::hal::api::Vulkan>(d) {
        return Some(key);
    }
    // No identity proof for browser, custom or software-only test handles.
    None
}
pub(crate) fn cache(d: &wgpu::Device) -> ProgramCache {
    ProgramCache::attach(d, device_identity)
}

const MAX_JOBS: usize = 128;
const MAX_SOURCE: usize = 16 << 20;
const MAX_WORKERS: usize = 2;

/// Independent families. Applications can request additional passes while
/// loading a level without changing the renderer used to draw it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GameProgram {
    Mesh,
    /// A single directional shadow projector with global lights and 16-tap PCF.
    SunShadowPcf16,
    AmbientOcclusion,
    Display,
    Bloom,
    DepthOfField,
    Grid,
    InstanceCompaction,
    Crowd,
    Particles,
}

/// Urgent work is for an imminent scene switch. Background jobs are deferred
/// when the GPU is over budget. Both use the same bounded Tokio pool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Priority {
    Soon,
    Background,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Work {
    Request(PipelineRequest),
    Game(GameProgram),
    Effect(std::sync::Arc<str>, usize),
}
impl Work {
    fn bytes(&self) -> usize {
        match self {
            Self::Request(v) => v.source_bytes().max(1),
            Self::Game(_) => 1,
            Self::Effect(source, _) => source.len().max(1),
        }
    }
    fn build(&self, d: &wgpu::Device) -> Result<(), String> {
        match self {
            Self::Request(r) => r.prepare(d),
            Self::Game(group) => super::scene3d::precompile(d, *group),
            Self::Effect(src, textures) => {
                return super::shader_effect::precompile(d, src, *textures);
            }
        }
        Ok(())
    }
}

/// Snapshot of compilation and the filtered viewport timestamp feedback.
/// All counters are cumulative except the queue sizes and latest time.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompilationStats {
    pub queued: usize,
    pub running: usize,
    /// Built-in requests scheduled from a previous process.
    pub restored: u64,
    pub ready: u64,
    pub failed: u64,
    pub merged: u64,
    pub rejected: u64,
    pub deferred_frames: u64,
    pub gpu_samples: u64,
    pub gpu_ns: u64,
    pub budget_ns: u64,
    pub slots: usize,
}

struct Budget {
    target: u64,
    filtered: Option<u64>,
    slots: usize,
    high: u8,
    low: u8,
    age: u8,
}
impl Budget {
    fn new(target: u64) -> Self {
        Self {
            target,
            filtered: None,
            slots: 1,
            high: 0,
            low: 0,
            age: 0,
        }
    }
    fn sample(&mut self, ns: u64) {
        if ns == 0 || ns > 1_000_000_000 {
            return;
        }
        self.age = 0;
        let value = self.filtered.map_or(ns, |old| (old * 3 + ns) / 4);
        self.filtered = Some(value);
        if value >= self.target {
            self.high = self.high.saturating_add(1);
            self.low = 0;
            if self.high >= 2 {
                self.slots = 0
            }
        } else if value < self.target * 4 / 5 {
            self.low = self.low.saturating_add(1);
            self.high = 0;
            if self.low >= 3 {
                self.slots = MAX_WORKERS;
            }
        } else {
            self.low = 0;
            self.high = 0;
            self.slots = 1;
        }
    }
    fn advance(&mut self) {
        self.age = self.age.saturating_add(1);
        // Lost/unsupported timestamps cannot leave a queue permanently paused.
        if self.age >= 16 {
            *self = Self::new(self.target);
        }
    }
}

pub(crate) struct Scheduler {
    owner: SceneScope,
    pool: AssetPool<Work, ()>,
    waiting: VecDeque<(Priority, Work)>,
    running: Vec<Work>,
    stats: CompilationStats,
    budget: Budget,
    last_error: Option<String>,
    profile: Option<archive::Profile>,
    automatic: u16,
    sample_tx: mpsc::SyncSender<Option<u64>>,
    sample_rx: mpsc::Receiver<Option<u64>>,
    serial: u64,
    enabled: bool,
    observing: bool,
}

impl Scheduler {
    pub(crate) fn new(cache_active: bool) -> Self {
        let (tx, rx) = mpsc::sync_channel(4);
        let target = std::env::var("XRACK_GPU_BUDGET_US")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| (1000..=1_000_000).contains(n))
            .unwrap_or(11_111);
        Self {
            owner: SceneScope::new(),
            pool: AssetPool::new(MAX_SOURCE, MAX_WORKERS),
            waiting: VecDeque::new(),
            running: Vec::new(),
            stats: CompilationStats::default(),
            budget: Budget::new(target * 1000),
            last_error: None,
            profile: None,
            automatic: 0,
            sample_tx: tx,
            sample_rx: rx,
            serial: 0,
            enabled: std::env::var_os("XRACK_ASYNC_PROGRAMS").is_none_or(|v| v != "0")
                && cache_active,
            observing: std::env::var_os("XRACK_GPU_BUDGET_US").is_some(),
        }
    }

    fn enqueue(&mut self, item: Work, priority: Priority) -> Result<bool, String> {
        if !self.enabled {
            return Err("background GPU compilation disabled".into());
        }
        if self.running.contains(&item) {
            self.stats.merged += 1;
            return Ok(false);
        }
        if let Some((old, _)) = self.waiting.iter_mut().find(|(_, w)| w == &item) {
            if priority == Priority::Soon {
                *old = priority;
            }
            self.stats.merged += 1;
            return Ok(false);
        }
        let bytes = self
            .waiting
            .iter()
            .map(|(_, j)| j.bytes())
            .chain(self.running.iter().map(Work::bytes))
            .sum::<usize>();
        if self.running.len() + self.waiting.len() >= MAX_JOBS
            || item.bytes() > MAX_SOURCE.saturating_sub(bytes)
        {
            self.stats.rejected += 1;
            return Err("GPU preparation queue is full".into());
        }
        self.waiting.push_back((priority, item));
        Ok(true)
    }

    fn pump(&mut self, device: &wgpu::Device) {
        for (_, error) in self.pool.poll() {
            self.stats.failed += 1;
            self.last_error = Some(error);
        }
        self.running.retain(|job| {
            if self.pool.pending(job) {
                return true;
            }
            if self.pool.get(job).is_some() {
                self.stats.ready += 1;
                if self.profile.is_some()
                    && let Work::Game(group) = job
                {
                    self.automatic |= 1 << *group as u16;
                }
            }
            false
        });
        self.pool.trim();
        while self.running.len() < MAX_WORKERS && !self.waiting.is_empty() {
            let urgent = self.waiting.iter().position(|(p, _)| *p == Priority::Soon);
            let slots = if urgent.is_some() {
                self.budget.slots.max(1)
            } else {
                self.budget.slots
            };
            if self.running.len() >= slots {
                break;
            }
            let Some((_, job)) = self.waiting.remove(urgent.unwrap_or_default()) else {
                break;
            };
            let item = job.clone();
            let d = device.clone();
            let lease = cache(device);
            let result =
                self.pool
                    .preload(job.clone(), job.bytes(), self.owner.token(), move |token| {
                        let _cache = lease;
                        if !token.is_alive() {
                            return Ok(());
                        }
                        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
                        let result = item.build(&d);
                        match pollster::block_on(scope.pop()) {
                            None => result,
                            Some(error) => Err(error.to_string()),
                        }
                    });
            if let Err(e) = result {
                self.stats.failed += 1;
                self.last_error = Some(e);
            } else {
                self.running.push(job);
            }
        }
    }
    pub(super) fn begin_frame(
        &mut self,
        d: &wgpu::Device,
        timer: &mut crate::viewport_gpu_timing::ViewportGpuTimer,
    ) {
        if !self.enabled && !self.observing {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        self.budget.advance();
        while let Ok(measured) = self.sample_rx.try_recv() {
            if let Some(ns) = measured.filter(|v| *v > 0 && *v <= 1_000_000_000) {
                self.budget.sample(ns);
                self.stats.gpu_samples += 1;
            }
        }
        if !self.waiting.is_empty() || !self.running.is_empty() {
            if !self.waiting.is_empty() && self.budget.slots == 0 {
                self.stats.deferred_frames += 1;
            }
            self.pump(d);
        }
        let backlog = !self.waiting.is_empty() || !self.running.is_empty();
        if (backlog || self.observing && self.serial.is_multiple_of(8))
            && d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            // Existing geometry and XRG profilers have priority over this sample.
            timer.measure_budget(self.sample_tx.clone());
        }
    }

    pub(super) fn prime(&mut self, device: &wgpu::Device, group: GameProgram, priority: Priority) {
        if let Some(profile) = &mut self.profile {
            profile.observe(group);
        }
        let bit = 1 << group as u16;
        if !self.enabled || self.automatic & bit != 0 {
            return;
        }
        if self.enqueue(Work::Game(group), priority).is_ok() {
            self.automatic |= bit;
            self.pump(device);
        }
    }
    pub(crate) fn upload_divisor(&self) -> Option<u64> {
        // Streaming throttling is explicitly selected with a GPU budget.
        (self.observing && self.budget.filtered.is_some()).then_some(match self.budget.slots {
            0 => 4,
            1 => 2,
            _ => 1,
        })
    }
    fn stats(&self) -> CompilationStats {
        CompilationStats {
            queued: self.waiting.len(),
            running: self.running.len(),
            budget_ns: self.budget.target,
            gpu_ns: self.budget.filtered.unwrap_or_default(),
            slots: self.budget.slots,
            ..self.stats
        }
    }
}

impl crate::Renderer {
    /// Retain a device-local set for restoring a scene after a cache trim.
    pub fn program_requests(&self) -> Vec<PipelineRequest> {
        self.programs.requests()
    }
    /// Drop shared cache ownership without invalidating live pipelines.
    pub fn trim_program_cache(&self) {
        self.programs.trim();
    }
    /// Queue a WGSL module or an exact graphics / compute pipeline descriptor.
    /// Returns false for a duplicate already pending on this renderer.
    pub fn prepare_program(
        &mut self,
        request: PipelineRequest,
        priority: Priority,
    ) -> Result<bool, String> {
        let queued = self.compilation.enqueue(Work::Request(request), priority)?;
        self.compilation.pump(&self.device);
        Ok(queued)
    }

    /// Precompile a 2D ShaderEffect using the same interface, texture count
    /// and validation as its first draw. Textures remain on the render thread.
    pub fn prepare_shader_effect(
        &mut self,
        source: impl Into<std::sync::Arc<str>>,
        textures: usize,
        priority: Priority,
    ) -> Result<bool, String> {
        let queued = self
            .compilation
            .enqueue(Work::Effect(source.into(), textures), priority)?;
        self.compilation.pump(&self.device);
        Ok(queued)
    }

    /// Queue a set of built-in programs before loading a game scene.
    pub fn prepare_game_programs(
        &mut self,
        groups: &[GameProgram],
        priority: Priority,
    ) -> Result<usize, String> {
        let mut added = 0;
        for group in groups {
            if let Some(profile) = &mut self.compilation.profile {
                profile.observe(*group);
            }
            added += usize::from(self.compilation.enqueue(Work::Game(*group), priority)?);
        }
        self.compilation.pump(&self.device);
        Ok(added)
    }

    /// Poll without waiting. Regular draws already do this automatically.
    pub fn poll_programs(&mut self) -> CompilationStats {
        self.compilation.pump(&self.device);
        self.compilation.stats()
    }
    /// Poll a loading screen or benchmark after interactive rendering stops.
    /// With no new frames there are no fresh timestamps, so allow work
    /// to progress even if the last measured frame was over budget.
    pub fn drain_preparation(&mut self) -> CompilationStats {
        self.compilation.budget.advance();
        self.poll_programs()
    }
    pub fn compilation_stats(&self) -> CompilationStats {
        self.compilation.stats()
    }
    pub fn take_compilation_error(&mut self) -> Option<String> {
        self.compilation.last_error.take()
    }
    /// Adjust the preparation budget without changing rendering quality.
    pub fn set_gpu_budget(&mut self, target: std::time::Duration) -> Result<(), String> {
        if !(1_000_000..=1_000_000_000).contains(&target.as_nanos()) {
            return Err("GPU budget must be 1 ms to 1 s".into());
        }
        self.compilation.budget = Budget::new(target.as_nanos() as u64);
        self.compilation.observing = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn renderer() -> Result<crate::Renderer, String> {
        pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    }
    fn drain(r: &mut crate::Renderer) -> Result<CompilationStats, String> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let report = r.drain_preparation();
            if report.queued + report.running == 0 {
                return Ok(report);
            }
            if std::time::Instant::now() >= end {
                return Err("background work timed out".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn shaders_and_pipelines_are_shared_only_for_the_right_device_and_descriptor()
    -> Result<(), String> {
        let mut r = renderer()?;
        let d = r.device.clone();
        let source = "override mode:u32=1u; @compute @workgroup_size(1) fn work() { let m=mode; }
            @compute @workgroup_size(1) fn other() {}";
        let request = PipelineRequest::compute_wgsl("warm", source, "work");
        assert!(r.prepare_program(request.clone(), Priority::Soon)?);
        assert!(!r.prepare_program(request, Priority::Background)?);
        let stats = drain(&mut r)?;
        assert_eq!((stats.ready, stats.failed, stats.merged), (1, 0, 1));
        let start = r.program_cache_stats();
        let shader = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("same source"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let run = |name, constants: &[(&str, f64)]| {
            d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &shader,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let first = run("work", &[]);
        assert_eq!(r.program_cache_stats().compute_hits, start.compute_hits + 1);
        assert_eq!(r.program_cache_stats().shader_hits, start.shader_hits + 1);
        assert_eq!(first, run("work", &[]));
        assert_ne!(first, run("other", &[]));
        assert_ne!(run("work", &[("mode", 1.)]), run("work", &[("mode", 2.)]));
        let copy = d.clone();
        let concurrent = std::thread::spawn(move || {
            copy.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        })
        .join()
        .map_err(|_| "worker failed")?;
        assert_eq!(concurrent, shader);
        let second = renderer()?;
        let limits = second.world_texture_usage().limits;
        let mut changed = limits;
        changed.upload_bytes_per_frame /= 2;
        r.set_world_texture_limits(changed)?;
        assert_eq!(second.world_texture_usage().limits, limits);
        assert_ne!(device_identity(&r.device), device_identity(&second.device));
        let before_second = second.program_cache_stats();
        let before_first = r.program_cache_stats();
        let _ = second
            .device
            .cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        assert_eq!(
            second.program_cache_stats().builds,
            before_second.builds + 1
        );
        assert_eq!(
            r.program_cache_stats().shader_hits,
            before_first.shader_hits
        );
        let restore = PipelineRequest::compute(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("work"),
            compilation_options: Default::default(),
            cache: None,
        });
        assert!(r.program_requests().contains(&restore));
        r.trim_program_cache();
        assert_eq!(r.program_cache_stats().resident, [0; 3]);
        r.prepare_program(restore, Priority::Soon)?;
        drain(&mut r)?;
        let before = r.program_cache_stats();
        assert_ne!(run("work", &[]), first);
        assert_eq!(
            r.program_cache_stats().compute_hits,
            before.compute_hits + 1
        );
        Ok(())
    }

    #[test]
    fn prepared_graphics_keeps_formats_and_layouts_separate() -> Result<(), String> {
        let mut r = renderer()?;
        let d = &r.device.clone();
        let module = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                "@vertex fn vs()->@builtin(position) vec4f{return vec4f(0.,0.,0.,1.);}
             @fragment fn fs()->@location(0) vec4f{return vec4f(1.);}"
                    .into(),
            ),
        });
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let targets = [target(wgpu::TextureFormat::Rgba8Unorm)];
        let mut desc = wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        };
        r.prepare_program(PipelineRequest::render(&desc), Priority::Soon)?;
        assert_eq!(drain(&mut r)?.failed, 0);
        let start = r.program_cache_stats();
        let a = d.cached_render_pipeline(&desc);
        assert_eq!(r.program_cache_stats().render_hits, start.render_hits + 1);
        let bg = || {
            d.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[],
            })
        };
        let layout = || {
            d.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&bg())],
                immediate_size: 0,
            })
        };
        let explicit = layout();
        assert_eq!(explicit, layout());
        desc.layout = Some(&explicit);
        let b = d.cached_render_pipeline(&desc);
        assert_ne!(a, b);
        let srgb = [target(wgpu::TextureFormat::Rgba8UnormSrgb)];
        desc.fragment.as_mut().unwrap().targets = &srgb;
        assert_ne!(b, d.cached_render_pipeline(&desc));
        Ok(())
    }

    #[test]
    fn invalid_modules_do_not_poison_retry_or_consume_outer_scopes() -> Result<(), String> {
        let mut r = renderer()?;
        let before = r.program_cache_stats();
        for i in 1..=2 {
            r.prepare_program(PipelineRequest::shader("bad", "not wgsl"), Priority::Soon)?;
            assert_eq!(drain(&mut r)?.failed, i);
            assert!(r.take_compilation_error().is_some());
            assert_eq!(before.resident, r.program_cache_stats().resident);
        }
        let scope = r.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let _ = r.device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl("not wgsl".into()),
        });
        assert!(pollster::block_on(scope.pop()).is_some());
        r.prepare_program(
            PipelineRequest::shader("bad", "@compute @workgroup_size(1) fn ok() {}"),
            Priority::Soon,
        )?;
        assert_eq!(drain(&mut r)?.ready, 1);
        assert!(r.take_compilation_error().is_none());
        Ok(())
    }

    #[test]
    fn effect_and_shadow_preparation_share_production_variants() -> Result<(), String> {
        let mut r = renderer()?;
        let body = "fn shade(uv: vec2f, frame: vec4f) -> vec4f { return sample_source(uv); }";
        r.prepare_shader_effect(body, 1, Priority::Soon)?;
        r.prepare_shader_effect(body, 0, Priority::Soon)?;
        r.prepare_game_programs(&[GameProgram::SunShadowPcf16], Priority::Background)?;
        let stats = drain(&mut r)?;
        assert_eq!((stats.ready, stats.failed), (2, 1));
        assert!(
            r.take_compilation_error()
                .is_some_and(|e| e.contains("texture slot count"))
        );
        let start = r.program_cache_stats();
        crate::shader_effect::precompile(&r.device, body, 1)?;
        assert_eq!(r.program_cache_stats().render_hits, start.render_hits + 1);
        crate::shader_effect::precompile(&r.device, body, 2)?;
        assert_eq!(r.program_cache_stats().render_hits, start.render_hits + 1);
        Ok(())
    }

    #[test]
    fn bounded_queue_promotes_and_drains_under_pressure() {
        let mut q = Scheduler::new(true);
        for i in 0..MAX_JOBS {
            q.enqueue(
                Work::Request(PipelineRequest::shader("job", format!("// {i}"))),
                Priority::Background,
            )
            .unwrap();
        }
        assert!(
            q.enqueue(Work::Game(GameProgram::Display), Priority::Soon)
                .is_err()
        );
        assert!(
            !q.enqueue(
                Work::Request(PipelineRequest::shader("job", "// 0")),
                Priority::Soon
            )
            .unwrap()
        );
        assert_eq!(q.waiting.front().unwrap().0, Priority::Soon);
        assert_eq!(q.stats().rejected, 1);
    }

    #[test]
    fn budget_hysteresis_and_stale_feedback() {
        let mut budget = Budget::new(10_000_000);
        for _ in 0..3 {
            budget.sample(6_000_000);
        }
        assert_eq!(budget.slots, 2);
        budget.sample(30_000_000);
        assert_ne!(budget.slots, 0);
        budget.sample(30_000_000);
        assert_eq!(budget.slots, 0);
        budget.sample(0);
        assert_eq!(budget.slots, 0);
        for _ in 0..16 {
            budget.advance();
        }
        assert_eq!(budget.slots, 1);
        assert!(budget.filtered.is_none());
    }
}
