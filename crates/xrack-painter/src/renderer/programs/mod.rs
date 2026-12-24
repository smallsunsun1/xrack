//! Shared GPU object cache. This sits below subsystem caches, so a draw with
//! an already selected pipeline does not look up descriptors or lock a mutex.
//! Labels are diagnostics, never cache keys. Use exact equality, including
//! specialization constant bits, binding order, holes and automatic layouts.
use ::wgpu as gpu;

/// Pipeline requests on this thread. A renderer can sample differences
/// across one frame without charging concurrent Tokio warm-up to the UI.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PipelineActivity {
    /// Device pipeline requests, after subsystem-local caches.
    pub requests: u64,
    /// Driver creation attempts including failed validation.
    pub creations: u64,
    /// Wall time in synchronous driver creation on this thread.
    pub creation_ns: u64,
    /// Total lookup time, including waiting for an in-flight request.
    pub request_ns: u64,
    /// Unique UI texture groups recovered from the preceding flush.
    pub ui_group_hits: u64,
    /// UI texture groups materialized on this thread.
    pub ui_group_builds: u64,
}
thread_local! {
    static ACTIVITY: std::cell::Cell<PipelineActivity> = const { std::cell::Cell::new(PipelineActivity {
        requests:0,creations:0,creation_ns:0,request_ns:0,ui_group_hits:0,ui_group_builds:0,
    }) };
}
impl PipelineActivity {
    pub(super) fn ui_groups(hits: u64, builds: u64) {
        ACTIVITY.with(|cell| {
            let mut s = cell.get();
            s.ui_group_hits = s.ui_group_hits.saturating_add(hits);
            s.ui_group_builds = s.ui_group_builds.saturating_add(builds);
            cell.set(s);
        });
    }
    /// Only a synchronous flush transfers its deltas back to the waiting
    /// caller. An asynchronous window accounts them in the frame receipt.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn account_flush(self) {
        ACTIVITY.with(|cell| {
            let mut total = cell.get();
            total.requests = total.requests.saturating_add(self.requests);
            total.creations = total.creations.saturating_add(self.creations);
            total.creation_ns = total.creation_ns.saturating_add(self.creation_ns);
            total.request_ns = total.request_ns.saturating_add(self.request_ns);
            total.ui_group_hits = total.ui_group_hits.saturating_add(self.ui_group_hits);
            total.ui_group_builds = total.ui_group_builds.saturating_add(self.ui_group_builds);
            cell.set(total);
        });
    }

    /// Cumulative totals for this calling thread and its synchronous flushes.
    pub fn current() -> Self {
        ACTIVITY.with(std::cell::Cell::get)
    }
    /// Delta since an earlier reading on the same thread.
    pub fn since(self, old: Self) -> Self {
        Self {
            requests: self.requests.saturating_sub(old.requests),
            creations: self.creations.saturating_sub(old.creations),
            creation_ns: self.creation_ns.saturating_sub(old.creation_ns),
            request_ns: self.request_ns.saturating_sub(old.request_ns),
            ui_group_hits: self.ui_group_hits.saturating_sub(old.ui_group_hits),
            ui_group_builds: self.ui_group_builds.saturating_sub(old.ui_group_builds),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn measure<T>(driver: bool, work: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let result = work();
        let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        ACTIVITY.with(|cell| {
            let mut stats = cell.get();
            if driver {
                stats.creations = stats.creations.saturating_add(1);
                stats.creation_ns = stats.creation_ns.saturating_add(ns);
            } else {
                stats.requests = stats.requests.saturating_add(1);
                stats.request_ns = stats.request_ns.saturating_add(ns);
            }
            cell.set(stats);
        });
        result
    }
}

/// WGPU creation entry points used by the painter and all scene passes.
pub trait DevicePrograms {
    /// Intern a WGSL module by source. Other source languages keep their native path.
    fn cached_shader_module(&self, d: gpu::ShaderModuleDescriptor<'_>) -> gpu::ShaderModule;
    /// Intern an explicit binding layout.
    fn cached_bind_group_layout(
        &self,
        d: &gpu::BindGroupLayoutDescriptor<'_>,
    ) -> gpu::BindGroupLayout;
    /// Intern a pipeline layout, including its immediate data size.
    fn cached_pipeline_layout(&self, d: &gpu::PipelineLayoutDescriptor<'_>) -> gpu::PipelineLayout;
    /// Reuse a graphics pipeline with the identical device-local state.
    fn cached_render_pipeline(&self, d: &gpu::RenderPipelineDescriptor<'_>) -> gpu::RenderPipeline;
    /// Reuse a compute pipeline with the identical device-local state.
    fn cached_compute_pipeline(
        &self,
        d: &gpu::ComputePipelineDescriptor<'_>,
    ) -> gpu::ComputePipeline;
}

// WebGPU error scopes complete on the browser event loop. Do not wait on
// them or send browser GPU handles through a native worker.
#[cfg(target_arch = "wasm32")]
impl DevicePrograms for gpu::Device {
    fn cached_shader_module(&self, d: gpu::ShaderModuleDescriptor<'_>) -> gpu::ShaderModule {
        self.create_shader_module(d)
    }
    fn cached_bind_group_layout(
        &self,
        d: &gpu::BindGroupLayoutDescriptor<'_>,
    ) -> gpu::BindGroupLayout {
        self.create_bind_group_layout(d)
    }
    fn cached_pipeline_layout(&self, d: &gpu::PipelineLayoutDescriptor<'_>) -> gpu::PipelineLayout {
        self.create_pipeline_layout(d)
    }
    fn cached_render_pipeline(&self, d: &gpu::RenderPipelineDescriptor<'_>) -> gpu::RenderPipeline {
        self.create_render_pipeline(d)
    }
    fn cached_compute_pipeline(
        &self,
        d: &gpu::ComputePipelineDescriptor<'_>,
    ) -> gpu::ComputePipeline {
        self.create_compute_pipeline(d)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{CacheStats, PipelineRequest, ProgramCache};
