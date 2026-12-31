//! Pipeline compilation for engine-owned compute kernels. Public shader
//! inputs continue to go through the normal wgpu shader module API.
use xrack_painter::renderer::programs::DevicePrograms;

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod layout;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) use layout::legalize;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod vulkan;

pub(crate) struct ComputeModule(Backend);

enum Backend {
    Portable(wgpu::ShaderModule),
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    Vulkan(Box<vulkan::Kernel>),
}

impl ComputeModule {
    #[cfg(test)]
    pub(crate) fn test_device(
        adapter: &wgpu::Adapter,
        features: wgpu::Features,
    ) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: Self::features(adapter) | features,
            ..Default::default()
        }))
    }

    pub(crate) fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if adapter.get_info().backend == wgpu::Backend::Vulkan && vulkan::supported(adapter) {
            return wgpu::Features::PASSTHROUGH_SHADERS;
        }
        let _ = adapter;
        wgpu::Features::empty()
    }

    pub(crate) fn new(device: &wgpu::Device, desc: wgpu::ShaderModuleDescriptor<'_>) -> Self {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some(kernel) = vulkan::Kernel::new(device, &desc.source) {
            return Self(Backend::Vulkan(Box::new(kernel)));
        }
        Self(Backend::Portable(device.cached_shader_module(desc)))
    }

    pub(crate) fn graphics(&self, device: &wgpu::Device) -> &wgpu::ShaderModule {
        let _ = device;
        match &self.0 {
            Backend::Portable(module) => module,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Backend::Vulkan(kernel) => kernel.graphics(device),
        }
    }

    pub(crate) fn pipeline(&self, device: &wgpu::Device, entry: &str) -> wgpu::ComputePipeline {
        self.specialize(device, entry, Default::default())
    }

    pub(crate) fn specialize(
        &self,
        device: &wgpu::Device,
        entry: &str,
        options: wgpu::PipelineCompilationOptions<'_>,
    ) -> wgpu::ComputePipeline {
        let module = match &self.0 {
            Backend::Portable(module) => module,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Backend::Vulkan(kernel) => match kernel.pipeline(device, entry, &options) {
                Ok(pipeline) => return pipeline,
                Err(error) => {
                    #[cfg(test)]
                    eprintln!("XRack compute entry {entry} uses wgpu: {error}");
                    tracing::warn!(%entry, %error, "Using wgpu for this compute entry");
                    kernel.portable(device)
                }
            },
        };
        device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module,
            entry_point: Some(entry),
            compilation_options: options,
            cache: None,
        })
    }
}
