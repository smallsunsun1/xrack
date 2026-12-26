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
        (casters, lod, extent): (bool, bool, [u32; 2]),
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
        bytes[72..76].copy_from_slice(&extent[0].to_ne_bytes());
        bytes[76..80].copy_from_slice(&extent[1].to_ne_bytes());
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
    kernels: [Option<wgpu::ComputePipeline>; 6],
    pub used: usize,
    pub deferred: Option<Vec<VisibilityPass>>,
    resident: Slot,
    second: Option<Box<Slot>>,
}
#[derive(Default)]
struct Slot {
    scratch: Option<(wgpu::Buffer, wgpu::Buffer)>,
    tables: [Option<Table>; 2],
    camera: ResidentCamera,
    screens: Option<(Vec<u8>, wgpu::Buffer)>,
    bindings: [Option<Bindings>; 6],
}
// Retain just the immutable handles needed to dispatch camera work after
// recording independent shadow depth. No implicit queue submit or CPU wait.
pub(super) struct VisibilityPass {
    kernel: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
    groups: u32,
    label: &'static str,
}
impl VisibilityPass {
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        dispatch(
            encoder,
            self.label,
            &self.kernel,
            &self.bindings,
            self.groups,
        );
    }
}
fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    label: &'static str,
    kernel: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    n: u32,
) {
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
    // Per-command base in the compacted vertex buffer, in source material order.
    pub part_rows: Vec<u32>,
    pub palette: bool,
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
        self.push_bounds(rows, object.render_bounds(), &mesh.parts, destination)
    }

    pub fn push_bounds(
        &mut self,
        rows: &std::ops::Range<u32>,
        (low, high): ([f32; 3], [f32; 3]),
        parts: &[super::GpuPart],
        destination: u32,
    ) -> Option<()> {
        if rows.is_empty()
            || parts.is_empty()
            || parts.len() > 256
            || !low.iter().chain(&high).all(|x| x.is_finite())
            || parts.iter().any(|p| {
                p.surface.blend
                    || p.surface.transmission
                    || p.surface.topology != xrack_runtime::scene3d::MeshTopology::Triangles
            })
        {
            return None;
        }
        bounds(&mut self.descriptors, (low, high), parts);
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
        self.commands.append(parts);
        Some(())
    }
    /// Extended descriptors reserve the third word after the destination
    /// for the indexed indirect base instance relative to its mesh slice.
    pub fn first_instance(&mut self, first: u32) {
        debug_assert!(self.lod_bins);
        let at = self.descriptors.len() - 24;
        self.descriptors[at..at + 4].copy_from_slice(&first.to_ne_bytes());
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

pub(super) enum Occlusion<'a> {
    Screens(&'a [u8]),
    Depth(&'a super::world::ViewDepth),
}

impl Frustum {
    pub fn discard_camera(&mut self) {
        self.resident.camera = Default::default();
        self.resident.screens = None;
        if let Some(second) = &mut self.second {
            second.camera = Default::default();
            second.screens = None;
        }
    }
    pub fn trim(&mut self) {
        self.resident = Default::default();
        self.second = None;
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
        (clip, keep_casters, occlusion): ([[f32; 4]; 4], bool, Option<Occlusion>),
        batches: &Batches,
        stats: &mut super::SceneDrawStats,
    ) -> Option<(wgpu::Buffer, Indirect)> {
        use wgpu::BufferUsages as Use;
        let (screens, depth) = match occlusion {
            Some(Occlusion::Screens(s)) => (Some(s), None),
            Some(Occlusion::Depth(d)) => (None, Some(d)),
            None => (None, None),
        };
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
        if depth.is_some() && (keep_casters || limits.max_storage_buffers_per_shader_stage < 4) {
            return None;
        }
        let fused = screens.is_none()
            && depth.is_none()
            && groups == count
            && limits.max_storage_buffers_per_shader_stage >= 4;
        // Encoders within a frame may submit in a different order. Never
        // alias the output of another viewport in this frame.
        let mut extra = Slot::default();
        let slot = match self.used {
            0 => &mut self.resident,
            1 if size <= 8 * 1024 * 1024 => {
                self.second.get_or_insert_with(Default::default).as_mut()
            }
            _ => &mut extra,
        };
        self.used += 1;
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
            (
                keep_casters,
                batches.lod_bins,
                depth.map_or([0, 0], |d| {
                    [d.size[0], d.size[1] | (u32::from(d.reverse) << 31)]
                }),
            ),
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
        let occluders = screens.map(|bytes| {
            if let Some((prior, binding)) = &mut slot.screens {
                if prior.as_slice() == bytes {
                    return binding.clone();
                }
                if super::SceneUploads::supported(device)
                    && let Some(size) = wgpu::BufferSize::new(bytes.len() as u64)
                {
                    uploads.copy(device, encoder, binding, 0, bytes, size);
                    prior.copy_from_slice(bytes);
                    return binding.clone();
                }
            }
            let binding = buffer(
                device,
                "Conservative screen occluders",
                bytes,
                Use::UNIFORM | Use::COPY_DST,
            );
            slot.screens = Some((bytes.to_vec(), binding.clone()));
            binding
        });
        let covered = [
            (0, source),
            (3, &params),
            (5, &runs),
            (6, blocks),
            (8, occluders.as_ref().unwrap_or(&params)),
        ];
        let hierarchy = [
            (0, source),
            (3, &params),
            (5, &runs),
            (6, blocks),
            (9, depth.map_or(source, |d| &d.intervals)),
        ];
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
            (
                "classify_covered",
                "Material frustum and occlusion",
                covered.as_slice(),
                groups,
            ),
            (
                "classify_hiz",
                "Material Hi-Z visibility",
                hierarchy.as_slice(),
                groups,
            ),
        ];
        for stage in if fused { 3..4 } else { 0..3 } {
            let index = if stage == 0 && depth.is_some() {
                5
            } else if stage == 0 && occluders.is_some() {
                4
            } else {
                stage
            };
            let (entry, label, bindings, n) = passes[index];
            let cached = &mut slot.bindings[index];
            let kernel = self.kernels[index].get_or_insert_with(|| {
                let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("XRack native instance visibility"),
                    source: wgpu::ShaderSource::Wgsl(if index == 5 {
                        concat!(
                            include_str!("instance_compact.wgsl"),
                            "\n",
                            include_str!("render_world/depth.wgsl"),
                            "\n",
                            include_str!("instance_hiz.wgsl")
                        )
                        .into()
                    } else {
                        include_str!("instance_compact.wgsl").into()
                    }),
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
            if let Some(jobs) = &mut self.deferred {
                jobs.push(VisibilityPass {
                    kernel: kernel.clone(),
                    bindings: group.clone(),
                    groups: n,
                    label,
                });
            } else {
                dispatch(encoder, label, kernel, group, n);
            }
        }
        Some((
            vertices.clone(),
            Indirect {
                args,
                starts: batches.starts.clone(),
                lod_meshes: Vec::new(),
                part_rows: Vec::new(),
                palette: false,
            },
        ))
    }
}
