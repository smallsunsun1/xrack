//! Shared GPU object cache. This sits below subsystem caches, so a draw with
//! an already selected pipeline does not look up descriptors or lock a mutex.
//! Labels are diagnostics, never cache keys. Use exact equality, including
//! specialization constant bits, binding order, holes and automatic layouts.
use ::wgpu as gpu;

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
