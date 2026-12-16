//! Keep large fragmented color batches resident. The host sends a visibility
//! bit and a block prefix instead of uploading a second full vertex stream.
use super::{INSTANCE_STRIDE, buffer};

const MIN_SOURCE: u64 = 1024;
const MIN_VISIBLE: usize = 256;
const _: () = assert!(INSTANCE_STRIDE == 18 * 4);

pub(super) fn eligible(device: &wgpu::Device, bytes: u64) -> bool {
    let limits = device.limits();
    bytes >= MIN_SOURCE * INSTANCE_STRIDE
        && bytes <= limits.max_storage_buffer_binding_size
        && limits.max_storage_buffers_per_shader_stage >= 3
        && limits.max_compute_invocations_per_workgroup >= 32
        && limits.max_compute_workgroup_size_x >= 32
        && bytes.div_ceil(32 * INSTANCE_STRIDE)
            <= u64::from(limits.max_compute_workgroups_per_dimension)
}

#[derive(Default)]
pub(super) struct Compactor {
    pipeline: Option<wgpu::ComputePipeline>,
    pub dispatches: u64,
    pub rows: u64,
    pub bytes: u64,
}
impl Compactor {
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Buffer,
        indices: &[u32],
    ) -> Option<wgpu::Buffer> {
        if indices.len() < MIN_VISIBLE || !source.usage().contains(wgpu::BufferUsages::STORAGE) {
            return None;
        }
        // The color planner emits ordered, non-overlapping ranges. If a
        // later planner permutes them the normal row upload is still valid.
        if !indices.windows(2).all(|p| p[0] < p[1]) {
            return None;
        }
        let last = *indices.last()?;
        if (u64::from(last) + 1) * INSTANCE_STRIDE > source.size() {
            return None;
        }
        let groups = last / 32 + 1;
        let mut masks = vec![0u32; groups as usize];
        for &index in indices {
            masks[index as usize / 32] |= 1u32 << (index % 32);
        }
        let mut prefix = 0u32;
        let mut bytes = Vec::with_capacity(masks.len() * 8);
        for mask in masks {
            bytes.extend(mask.to_ne_bytes());
            bytes.extend(prefix.to_ne_bytes());
            prefix += mask.count_ones();
        }
        let pipeline = self.pipeline.get_or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack instance compaction"),
                source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("XRack ordered instance compaction"),
                layout: None,
                module: &module,
                entry_point: Some("compact_instances"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let input = buffer(
            device,
            "XRack instance visibility blocks",
            &bytes,
            wgpu::BufferUsages::STORAGE,
        );
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("XRack GPU visible instances"),
            size: indices.len() as u64 * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack ordered instance compaction"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: source.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("XRack ordered instance compaction"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        self.dispatches = self.dispatches.saturating_add(1);
        self.rows = self.rows.saturating_add(indices.len() as u64);
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        Some(output)
    }
}

#[derive(Default)]
pub(super) struct Frustum {
    kernels: Option<[wgpu::ComputePipeline; 3]>,
    scratch: Option<(wgpu::Buffer, wgpu::Buffer)>,
    pub used: bool,
}

pub(super) struct Indirect {
    pub args: wgpu::Buffer,
    // Byte offset of the first part of each draw, in scene order.
    pub starts: Vec<u64>,
}

#[derive(Default)]
pub(super) struct Batches {
    descriptors: Vec<u8>,
    commands: Vec<u8>,
    starts: Vec<u64>,
    groups: u32,
}
impl Batches {
    pub fn push(
        &mut self,
        rows: &std::ops::Range<u32>,
        object: &xrack_runtime::scene3d::SceneObject,
        mesh: &super::MeshBuffer,
    ) -> Option<()> {
        let (low, high) = object.render_bounds();
        if mesh.parts.is_empty()
            || mesh.parts.len() > 256
            || !low.iter().chain(&high).all(|x| x.is_finite())
            || mesh.parts.iter().any(|p| {
                p.surface.blend
                    || p.surface.transmission
                    || p.surface.topology != xrack_runtime::scene3d::MeshTopology::Triangles
            })
        {
            return None;
        }
        for [x, y, z] in [low, high] {
            super::append_floats(&mut self.descriptors, [x, y, z, 0.]);
        }
        self.starts.push(self.commands.len() as u64);
        self.range(rows.start, rows.end);
        self.groups += rows.len().div_ceil(32) as u32;
        for part in &mesh.parts {
            for value in [part.vertices.len() as u32, 0, part.vertices.start, 0, 0] {
                self.commands.extend(value.to_ne_bytes());
            }
        }
        Some(())
    }
    fn range(&mut self, first: u32, end: u32) {
        for value in [first, end, self.groups, (self.commands.len() / 20) as u32] {
            self.descriptors.extend(value.to_ne_bytes());
        }
    }
}

impl Frustum {
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Buffer,
        rows: u32,
        clip: [[f32; 4]; 4],
        mut batches: Batches,
    ) -> Option<(wgpu::Buffer, Indirect)> {
        use wgpu::BufferUsages as Use;
        let size = u64::from(rows) * INSTANCE_STRIDE;
        let groups = batches.groups;
        let count = batches.starts.len() as u32;
        let limits = device.limits();
        batches.descriptors.extend([0; 32]);
        batches.range(rows, rows);
        if !eligible(device, size)
            || count == 0
            || size > source.size()
            || !clip.as_flattened().iter().all(|x| x.is_finite())
            || groups.max(count) > limits.max_compute_workgroups_per_dimension
            || (batches.descriptors.len().max(batches.commands.len()) as u64)
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
        {
            return None;
        }
        let kernels = self.kernels.get_or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack native instance visibility"),
                source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
            });
            ["classify_rows", "prefix_rows", "gather_rows"].map(|entry| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
        });
        // Encoders within a frame may submit in a different order. Never
        // alias the output of another viewport in this frame.
        if std::mem::replace(&mut self.used, true) {
            self.scratch = None;
        }
        let allocate = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | Use::STORAGE,
                mapped_at_creation: false,
            })
        };
        if self.scratch.as_ref().is_none_or(|(blocks, vertices)| {
            vertices.size() < size || blocks.size() < u64::from(groups) * 12
        }) {
            self.scratch = Some((
                allocate(
                    "Native visibility blocks",
                    u64::from(groups) * 12,
                    Use::empty(),
                ),
                allocate("Native compacted instances", size, Use::VERTEX),
            ));
        }
        let (blocks, vertices) = self.scratch.as_ref()?;
        let mut camera = Vec::with_capacity(64);
        super::append_floats(&mut camera, clip.into_iter().flatten());
        let params = buffer(device, "Native frustum query", &camera, Use::UNIFORM);
        let runs = buffer(
            device,
            "Native material ranges",
            &batches.descriptors,
            Use::STORAGE,
        );
        let args = buffer(
            device,
            "Native indirect part commands",
            &batches.commands,
            Use::INDIRECT | Use::STORAGE,
        );
        let classify = [(0, source), (3, &params), (5, &runs), (6, blocks)];
        let scan = [(4, &args), (5, &runs), (6, blocks)];
        let gather = [(0, source), (2, vertices), (6, blocks)];
        for (kernel, (label, bindings, n)) in kernels.iter().zip([
            ("Native instance frustum", classify.as_slice(), groups),
            ("Native instance prefix", scan.as_slice(), count),
            ("Native instance gather", gather.as_slice(), groups),
        ]) {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &kernel.get_bind_group_layout(0),
                entries: &bindings
                    .iter()
                    .map(|&(binding, b)| wgpu::BindGroupEntry {
                        binding,
                        resource: b.as_entire_binding(),
                    })
                    .collect::<Vec<_>>(),
            });
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some(label),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(kernel);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(n, 1, 1);
        }
        Some((
            vertices.clone(),
            Indirect {
                args,
                starts: batches.starts,
            },
        ))
    }
}
