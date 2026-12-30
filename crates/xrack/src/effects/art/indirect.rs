//! Real-time diffuse interreflection. The receiver pass runs the original
//! material and stencil programs in world XY, independent of view projection.
//! A compute pass builds neighbor visibility and integrates finite bounces.
use super::*;
use crate::effects::storage;
#[derive(Clone, Copy, Debug)]
pub struct Indirect {
    pub size: [u32; 2],
    pub bounces: u32,
    pub reflectance: f32,
    pub occlusion: f32,
    pub radius: f32,
}
impl Default for Indirect {
    fn default() -> Self {
        Self {
            size: [128, 64],
            bounces: 6,
            reflectance: 0.67,
            occlusion: 0.8,
            radius: 12.,
        }
    }
}
/// Bounds, obstacles and transport settings for the same posed frame.
pub(super) struct ProbeGrid<'a> {
    pub bounds: [Point; 2],
    pub edges: &'a [Occluder],
    pub config: Indirect,
}
impl Indirect {
    pub(super) fn validate(self, edges: usize) -> Result<()> {
        let [w, h] = self.size;
        if w == 0
            || h == 0
            || w.max(h) > 1024
            || self.bounces > 48
            || !(0.0..=0.98).contains(&self.reflectance)
            || !(0.0..=1.).contains(&self.occlusion)
            || !self.radius.is_finite()
            || self.radius <= 0.
            || u64::from(w * h) * edges as u64 > 64_000_000
        {
            return Err(
                "Invalid indirect lighting settings or excessive probe and edge count".into(),
            );
        }
        Ok(())
    }
}

pub(super) struct Transport {
    layout: w::BindGroupLayout,
    passes: [w::ComputePipeline; 2],
    size: [u32; 2],
    images: [w::TextureView; 4],
    links: w::Buffer,
    power: [w::Buffer; 2],
    result: w::Buffer,
}
impl Transport {
    fn new(device: &w::Device, size: [u32; 2]) -> Result<Self> {
        let n = u64::from(size[0] * size[1]);
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 5
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_color_attachments < 3
            || limits.max_color_attachment_bytes_per_sample < 20
            || n * 48
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
            || n.div_ceil(64) > u64::from(limits.max_compute_workgroups_per_dimension)
        {
            return Err(
                "Use a baked light map on devices without the indirect lighting attachments".into(),
            );
        }
        let source = include_str!("indirect.wgsl");
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Planar irradiance"),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        let entries = (0..=8)
            .map(|binding| w::BindGroupLayoutEntry {
                binding,
                visibility: w::ShaderStages::COMPUTE,
                count: None,
                ty: if (1..=3).contains(&binding) {
                    w::BindingType::Texture {
                        sample_type: if binding == 3 {
                            w::TextureSampleType::Uint
                        } else {
                            w::TextureSampleType::Float { filterable: false }
                        },
                        view_dimension: w::TextureViewDimension::D2,
                        multisampled: false,
                    }
                } else {
                    w::BindingType::Buffer {
                        ty: if binding == 0 {
                            w::BufferBindingType::Uniform
                        } else {
                            w::BufferBindingType::Storage {
                                read_only: matches!(binding, 4 | 6),
                            }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    }
                },
            })
            .collect::<Vec<_>>();
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let passes = ["gather", "bounce"].map(|entry| {
            device.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let images = [
            w::TextureFormat::Rgba16Float,
            w::TextureFormat::Rgba16Float,
            w::TextureFormat::R32Uint,
            w::TextureFormat::Stencil8,
        ]
        .map(|format| {
            let usage = if format == w::TextureFormat::Stencil8 {
                w::TextureUsages::RENDER_ATTACHMENT
            } else {
                w::TextureUsages::COPY_SRC
                    | w::TextureUsages::RENDER_ATTACHMENT
                    | w::TextureUsages::TEXTURE_BINDING
            };
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("2D material probes"),
                    format,
                    dimension: w::TextureDimension::D2,
                    size: w::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    usage,
                    view_formats: &[],
                    sample_count: 1,
                    mip_level_count: 1,
                })
                .create_view(&Default::default())
        });
        Ok(Self {
            layout,
            passes,
            size,
            images,
            links: storage(device, "Planar visibility", n * 48),
            power: std::array::from_fn(|_| storage(device, "Diffuse bounce", n * 16)),
            result: storage(device, "Integrated indirect and AO", n * 16),
        })
    }
    fn capture(
        &self,
        encoder: &mut w::CommandEncoder,
        indices: &w::Buffer,
        batches: &[Prepared],
        snapshots: &[w::TextureView],
    ) {
        mix::Layers {
            colors: vec![&self.images[0], &self.images[1], &self.images[2]],
            stencil: &self.images[3],
            snapshots,
            clear: true,
            rect: None,
        }
        .paint(encoder, indices, batches);
    }
    fn solve(
        &self,
        device: &w::Device,
        encoder: &mut w::CommandEncoder,
        grid: ProbeGrid<'_>,
        table: &w::Buffer,
        offset: u64,
    ) {
        let ProbeGrid {
            bounds,
            edges,
            config,
        } = grid;
        let [w, h] = config.size;
        let n = w * h;
        let [[x, y], [right, bottom]] = bounds;
        let mut settings = vec![w, h, n, edges.len() as u32];
        settings.extend([x, y, (right - x) / w as f32, (bottom - y) / h as f32].map(f32::to_bits));
        settings
            .extend([config.reflectance, config.radius, config.occlusion, 0.].map(f32::to_bits));
        let settings = data(device, "Indirect settings", &settings, Usage::UNIFORM);
        let mut edge_words = Vec::new();
        for edge in edges {
            edge_words.extend(edge.a.map(f32::to_bits));
            edge_words.extend(edge.b.map(f32::to_bits));
            edge_words.extend([edge.mask, edge.opacity.to_bits(), 0, 0]);
        }
        if edge_words.is_empty() {
            edge_words.resize(8, 0);
        }
        let barrier = data(device, "Probe barriers", &edge_words, Usage::STORAGE);
        let groups = [0, 1].map(|i| {
            let mut entries = vec![];
            for (binding, source) in [
                (0, &settings),
                (4, &barrier),
                (5, &self.links),
                (6, &self.power[i]),
                (7, &self.power[1 - i]),
                (8, &self.result),
            ] {
                entries.push(w::BindGroupEntry {
                    binding,
                    resource: source.as_entire_binding(),
                });
            }
            for j in 0..3 {
                entries.push(w::BindGroupEntry {
                    binding: j as u32 + 1,
                    resource: w::BindingResource::TextureView(&self.images[j]),
                });
            }
            device.create_bind_group(&w::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &entries,
            })
        });
        let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("2D diffuse transport"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.passes[0]);
        pass.set_bind_group(0, &groups[1], &[]);
        pass.dispatch_workgroups(n.div_ceil(64), 1, 1);
        pass.set_pipeline(&self.passes[1]);
        for k in 0..config.bounces {
            pass.set_bind_group(0, &groups[k as usize % 2], &[]);
            pass.dispatch_workgroups(n.div_ceil(64), 1, 1);
        }
        drop(pass);
        encoder.copy_buffer_to_buffer(&self.result, 0, table, offset, u64::from(n) * 16);
    }
}
impl ArtRenderer {
    pub(super) fn illuminate(
        &mut self,
        encoder: &mut w::CommandEncoder,
        grid: ProbeGrid<'_>,
        header: &[u32],
        geo: &Geometry,
        buffers: &[w::Buffer; 4],
        indices: &w::Buffer,
    ) -> Result<()> {
        let config = grid.config;
        if self
            .transport
            .as_ref()
            .is_none_or(|cache| cache.size != config.size)
        {
            self.transport = Some(Transport::new(&self.device, config.size)?);
        }
        let mut projection = header.to_vec();
        projection[19] = 1f32.to_bits();
        let frame = data(
            &self.device,
            "Probe projection",
            &projection,
            Usage::UNIFORM,
        );
        let snapshots = if geo.batches.iter().any(|v| v.binding.key.blend.backdrop()) {
            vec![
                mix::image(&self.device, config.size),
                mix::image(&self.device, config.size),
            ]
        } else {
            vec![]
        };
        let batches = self.bindings(geo, &frame, buffers, None, &snapshots, true);
        let transport = self.transport.as_ref().ok_or("Missing indirect pipeline")?;
        transport.capture(encoder, indices, &batches, &snapshots);
        transport.solve(
            &self.device,
            encoder,
            grid,
            &buffers[3],
            u64::from(header[37]) * 4,
        );
        Ok(())
    }
}
