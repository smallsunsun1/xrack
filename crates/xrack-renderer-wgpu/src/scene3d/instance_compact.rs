//! Keep large fragmented color batches resident. The host sends a visibility
//! bit and a block prefix instead of uploading a second full vertex stream.
use super::{INSTANCE_STRIDE, buffer};
use crate::scene3d::render_world::draws::{DrawTable, PartCommands, Table, bounds, table};
use xrack_painter::renderer::programs::DevicePrograms as _;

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
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack instance compaction"),
                source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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

// The same 80-byte query is used by the native and mixed visibility paths.
// An ordered copy, rather than an immediate queue write, keeps previous
// scene submissions and independently encoded views isolated.
#[derive(Default)]
pub(super) struct ResidentCamera(Option<([u8; 80], wgpu::Buffer)>);
impl ResidentCamera {
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut super::SceneUploads,
        clip: [[f32; 4]; 4],
        (casters, lod): (bool, bool),
        stats: &mut super::SceneDrawStats,
    ) -> wgpu::Buffer {
        let mut bytes = [0; 80];
        for (dst, word) in bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(clip.into_iter().flatten())
        {
            *dst = word.to_ne_bytes();
        }
        bytes[64..68].copy_from_slice(&u32::from(casters).to_ne_bytes());
        bytes[68..72].copy_from_slice(&u32::from(lod).to_ne_bytes());
        if let Some((prior, buf)) = &mut self.0 {
            if *prior != bytes
                && let Some(size) = wgpu::BufferSize::new(80)
            {
                uploads.copy(device, encoder, buf, 0, &bytes, size);
                *prior = bytes;
                stats.visibility_camera_updates += 1;
            }
            return buf.clone();
        }
        let buf = buffer(
            device,
            "Resident visibility camera",
            &bytes,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        self.0 = Some((bytes, buf.clone()));
        stats.visibility_camera_allocations += 1;
        buf
    }
}
#[derive(Default)]
pub(super) struct Frustum {
    kernels: [Option<wgpu::ComputePipeline>; 4],
    pub used: bool,
    resident: Slot,
}
#[derive(Default)]
struct Slot {
    scratch: Option<(wgpu::Buffer, wgpu::Buffer)>,
    tables: [Option<Table>; 2],
    camera: ResidentCamera,
    bindings: [Option<Bindings>; 4],
}
struct Bindings {
    buffers: Vec<wgpu::Buffer>,
    group: wgpu::BindGroup,
}

pub(super) struct Indirect {
    pub args: wgpu::Buffer,
    // Byte offset of the first part of each draw, in scene order.
    pub starts: Vec<u64>,
    // Only populated for GPU screen-space bins, in indirect draw order.
    pub lod_meshes: Vec<xrack_runtime::scene3d::Mesh3D>,
}

#[derive(Default)]
pub(super) struct Batches {
    descriptors: Vec<u8>,
    commands: PartCommands,
    starts: Vec<u64>,
    groups: u32,
    output_rows: u32,
    pub lod_bins: bool,
}
impl Batches {
    pub fn finish(&mut self, rows: u32) {
        self.descriptors.extend([0; 32]);
        if self.lod_bins {
            self.descriptors.extend([0; 32]);
        }
        self.range(rows, rows);
    }
    pub fn push(
        &mut self,
        rows: &std::ops::Range<u32>,
        object: &xrack_runtime::scene3d::SceneObject,
        mesh: &super::MeshBuffer,
        destination: u32,
    ) -> Option<()> {
        let (low, high) = object.render_bounds();
        if rows.is_empty()
            || mesh.parts.is_empty()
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
        bounds(&mut self.descriptors, (low, high), &mesh.parts);
        self.starts.push(self.commands.len() as u64);
        if self.lod_bins {
            self.descriptors.extend([0; 16]);
            self.descriptors.extend(destination.to_ne_bytes());
            self.descriptors.extend([0; 12]);
            self.output_rows = self
                .output_rows
                .max(destination.checked_add(rows.len() as u32)?);
        }
        self.range(rows.start, rows.end);
        self.groups += rows.len().div_ceil(32) as u32;
        self.commands.append(&mesh.parts);
        Some(())
    }
    // The same input range can feed several disjoint output ranges. Each
    // gets its own prefix sum and indirect count, with no GPU readback.
    pub fn lod(&mut self, [min, max]: [f32; 2], [scale, near, perspective]: [f32; 3]) {
        let start = self.descriptors.len() - 48;
        for (i, x) in [min, max, scale, near].into_iter().enumerate() {
            self.descriptors[start + 4 * i..start + 4 * i + 4].copy_from_slice(&x.to_ne_bytes());
        }
        self.descriptors[start + 20..start + 24].copy_from_slice(&perspective.to_ne_bytes());
    }
    fn range(&mut self, first: u32, end: u32) {
        for value in [
            first,
            end,
            self.groups,
            DrawTable::part_index(self.commands.len()),
        ] {
            self.descriptors.extend(value.to_ne_bytes());
        }
    }
}

impl Frustum {
    pub fn discard_camera(&mut self) {
        self.resident.camera = Default::default();
    }
    pub fn encode(
        &mut self,
        (device, encoder, uploads): (
            &wgpu::Device,
            &mut wgpu::CommandEncoder,
            &mut super::SceneUploads,
        ),
        source: &wgpu::Buffer,
        rows: u32,
        (clip, keep_casters): ([[f32; 4]; 4], bool),
        batches: &Batches,
        stats: &mut super::SceneDrawStats,
    ) -> Option<(wgpu::Buffer, Indirect)> {
        use wgpu::BufferUsages as Use;
        let size = u64::from(batches.output_rows.max(rows)) * INSTANCE_STRIDE;
        let groups = batches.groups;
        let count = batches.starts.len() as u32;
        let limits = device.limits();
        if !eligible(device, size)
            || count == 0
            || u64::from(rows) * INSTANCE_STRIDE > source.size()
            || size > limits.max_buffer_size
            || !clip.as_flattened().iter().all(|x| x.is_finite())
            || groups.max(count) > limits.max_compute_workgroups_per_dimension
            || (batches.descriptors.len().max(batches.commands.len()) as u64)
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
        {
            return None;
        }
        // Nonempty runs imply groups == count iff every run fits in one block.
        let fused = groups == count && limits.max_storage_buffers_per_shader_stage >= 4;
        // Encoders within a frame may submit in a different order. Never
        // alias the output of another viewport in this frame.
        let additional_view = std::mem::replace(&mut self.used, true);
        let mut extra = Slot::default();
        let slot = if additional_view {
            &mut extra
        } else {
            &mut self.resident
        };
        let allocate = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | Use::STORAGE,
                mapped_at_creation: false,
            })
        };
        if slot.scratch.as_ref().is_none_or(|(blocks, vertices)| {
            vertices.size() < size || blocks.size() < u64::from(groups) * 16
        }) {
            slot.scratch = Some((
                allocate(
                    "Native visibility blocks",
                    u64::from(groups) * 16,
                    Use::empty(),
                ),
                allocate("Native compacted instances", size, Use::VERTEX),
            ));
        }
        let (blocks, vertices) = slot.scratch.as_ref()?;
        let params = slot.camera.upload(
            device,
            encoder,
            uploads,
            clip,
            (keep_casters, batches.lod_bins),
            stats,
        );
        let [descriptors, commands] = &mut slot.tables;
        let runs = table(descriptors, device, &batches.descriptors, None, stats);
        let args = batches.commands.allocate(commands, device, stats);
        let classify = [(0, source), (3, &params), (5, &runs), (6, blocks)];
        let scan = [(3, &params), (4, &args), (5, &runs), (6, blocks)];
        let gather = [(0, source), (2, vertices), (6, blocks)];
        let single = [
            (0, source),
            (2, vertices),
            (3, &params),
            (4, &args),
            (5, &runs),
        ];
        if fused {
            stats.gpu_fused_frustum_dispatches += 1;
        }
        let passes = [
            (
                "classify_rows",
                "Native instance frustum",
                classify.as_slice(),
                groups,
            ),
            (
                "prefix_rows",
                "Native instance prefix",
                scan.as_slice(),
                count,
            ),
            (
                "gather_rows",
                "Native instance gather",
                gather.as_slice(),
                groups,
            ),
            (
                "compact_run",
                "Native short instance runs",
                single.as_slice(),
                count,
            ),
        ];
        for index in if fused { 3..4 } else { 0..3 } {
            let (entry, label, bindings, n) = passes[index];
            let cached = &mut slot.bindings[index];
            let kernel = self.kernels[index].get_or_insert_with(|| {
                let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("XRack native instance visibility"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
                });
                device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            });
            let matches = cached
                .as_ref()
                .is_some_and(|old| old.buffers.iter().eq(bindings.iter().map(|(_, b)| *b)));
            if matches {
                stats.gpu_visibility_binding_hits += 1;
            } else {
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
                *cached = Some(Bindings {
                    buffers: bindings.iter().map(|(_, b)| (*b).clone()).collect(),
                    group,
                });
            }
            let group = &cached.as_ref()?.group;
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some(label),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(kernel);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(n, 1, 1);
        }
        Some((
            vertices.clone(),
            Indirect {
                args,
                starts: batches.starts.clone(),
                lod_meshes: Vec::new(),
            },
        ))
    }
}
