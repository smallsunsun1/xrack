//! GPU generation of the regular mesh instance stream from particle ages.
use std::num::NonZeroU64;
use xrack_painter::renderer::programs::DevicePrograms as _;

use super::{
    INSTANCE_STRIDE,
    particle_affectors::AffectorBindings,
    particle_follow::FOLLOW_BINDING,
    particle_sort::SORT_BINDING,
    particle_tracks::{TRACK_BINDING, particles_shader},
    particles::POSE_BINDING,
};

pub(super) struct ModelInputs<'a> {
    pub emitters: &'a wgpu::Buffer,
    pub motion: Option<&'a wgpu::Buffer>,
    pub surface: Option<&'a wgpu::Buffer>,
    pub track: Option<&'a wgpu::Buffer>,
    pub follow: Option<&'a wgpu::Buffer>,
    pub affectors: Option<&'a AffectorBindings>,
    pub settings: &'a wgpu::Buffer,
    pub order: Option<&'a wgpu::Buffer>,
    pub tint: Option<(&'a wgpu::TextureView, &'a wgpu::Sampler)>,
    pub count: u32,
}

#[derive(Default)]
pub(super) struct ModelInstanceGenerator {
    shaders: [Option<wgpu::ShaderModule>; 16],
    pipelines: [[Option<wgpu::ComputePipeline>; 12]; 16],
    instances: Vec<wgpu::Buffer>,
}

impl ModelInstanceGenerator {
    pub fn write(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        slot: usize,
        input: ModelInputs<'_>,
    ) -> Option<wgpu::Buffer> {
        let storage = INSTANCE_STRIDE * u64::from(input.count);
        let limits = device.limits();
        if limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_storage_buffers_per_shader_stage
                < 1 + u32::from(input.surface.is_some())
                    + u32::from(input.track.is_some())
                    + u32::from(input.order.is_some())
                    + u32::from(input.follow.is_some())
            || storage > limits.max_storage_buffer_binding_size
            || storage > limits.max_buffer_size
        {
            return None;
        }
        let make_buffer = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack GPU particle instances"),
                size: INSTANCE_STRIDE * u64::from(input.count.next_power_of_two()),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            })
        };
        // Each prepared viewport records its dispatches and draws in order
        // before another viewport reuses the same allocation slots.
        if slot == self.instances.len() {
            self.instances.push(make_buffer());
        }
        let allocation = &mut self.instances[slot];
        if allocation.size() < storage {
            *allocation = make_buffer();
        }
        let mesh_targets = AffectorBindings::has_mesh(input.affectors);
        let shader_variant = usize::from(input.track.is_some())
            + 2 * usize::from(input.order.is_some())
            + 4 * usize::from(input.follow.is_some())
            + 8 * usize::from(mesh_targets);
        let shader = self.shaders[shader_variant].get_or_insert_with(|| {
            let mut source = particles_shader(
                input.track.is_some(),
                false,
                input.order.is_some(),
                input.follow.is_some(),
                mesh_targets,
            )
            .into_owned();
            source.push_str("\n");
            source.push_str(include_str!("particle_instances.wgsl"));
            device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack model particle compute"),
                source: crate::rdg::shader_values::source(
                    device,
                    wgpu::ShaderSource::Wgsl(source.into()),
                ),
            })
        });
        let geometry = if input.surface.is_some() {
            2
        } else {
            usize::from(input.motion.is_some())
        };
        let variant = 4 * geometry
            + 2 * usize::from(input.affectors.is_some())
            + usize::from(input.tint.is_some());
        const ENTRIES: [&str; 12] = [
            "compute_vector",
            "compute_vector_tinted",
            "compute_vector_affected",
            "compute_vector_affected_tinted",
            "compute_spatial",
            "compute_spatial_tinted",
            "compute_spatial_affected",
            "compute_spatial_affected_tinted",
            "compute_mesh",
            "compute_mesh_tinted",
            "compute_mesh_affected",
            "compute_mesh_affected_tinted",
        ];
        let pipeline = self.pipelines[shader_variant][variant].get_or_insert_with(|| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("XRack model particle transforms"),
                layout: None,
                module: shader,
                entry_point: Some(ENTRIES[variant]),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let mut entries = Vec::with_capacity(8);
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.emitters.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: allocation,
                    offset: 0,
                    size: NonZeroU64::new(storage),
                }),
            },
            wgpu::BindGroupEntry {
                binding: POSE_BINDING,
                resource: input.settings.as_entire_binding(),
            },
        ]);
        for (binding, buffer) in [
            (4, input.motion),
            (5, input.surface),
            (TRACK_BINDING, input.track),
            (FOLLOW_BINDING, input.follow),
            (SORT_BINDING, input.order),
        ] {
            if let Some(buffer) = buffer {
                entries.push(wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                });
            }
        }
        if let Some((view, sampler)) = input.tint {
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(view),
                },
            ]);
        }
        if let Some(fields) = input.affectors {
            entries.extend(fields.entries());
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack model particle inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("XRack update model particle instances"),
                ..Default::default()
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(input.count.div_ceil(64), 1, 1);
        Some(allocation.clone())
    }
}
