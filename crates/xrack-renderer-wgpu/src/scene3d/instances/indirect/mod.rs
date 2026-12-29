//! Optional mixed-scene culling. The ordered color list can contain both
//! compacted GPU draws and ordinary draws with their original instance data.
use super::super::{MeshCache, instance_compact::Indirect};
use super::*;
use crate::scene3d::render_world::draws::{
    DrawTable, PartCommands, Table, bounds as append_bounds,
};
use wgpu::BufferUsages as Use;
use xrack_painter::renderer::programs::DevicePrograms as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Policy {
    Off,
    Auto,
    Force,
}
pub(in super::super) fn policy() -> Policy {
    static MODE: OnceLock<Policy> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("XRACK_XRG_CULL").as_deref() {
        Ok("hybrid") => Policy::Force,
        Ok("off") => Policy::Off,
        _ => Policy::Auto,
    })
}
pub(super) fn supported(device: &wgpu::Device, bytes: u64) -> bool {
    let limits = device.limits();
    (match policy() {
        Policy::Off => false,
        Policy::Force => bytes > 0,
        Policy::Auto => bytes >= 3072 * INSTANCE_STRIDE,
    }) && bytes <= limits.max_storage_buffer_binding_size
        && limits.max_storage_buffers_per_shader_stage >= 4
        && limits.max_compute_invocations_per_workgroup >= 32
        && limits.max_compute_workgroup_size_x >= 32
}
const MAX_RUN: usize = 512;

#[derive(Default)]
struct Packet {
    // Identical run layout to instance_compact.wgsl, but the single-group
    // kernels consume a part count instead of a prefix-block index.
    descriptors: [Vec<u8>; 2],
    commands: PartCommands,
    offsets: Vec<u64>,
    draws: Vec<ColorDraw>,
    candidates: usize,
    ranges: [Vec<Range<u32>>; 2],
}
impl Packet {
    fn direct(&mut self, instances: Range<u32>) {
        self.offsets.push(0);
        self.draws.push(ColorDraw {
            shared_skin: false,
            source: instances.start,
            instances,
            compacted: false,
        });
    }

    // The CPU-only lanes follow current visibility, even on a packet hit.
    fn visible(&self, visibility: &SceneVisibility) -> (Vec<ColorDraw>, Vec<u64>) {
        let mut draws = Vec::with_capacity(self.draws.len());
        let mut offsets = Vec::with_capacity(self.draws.len());
        for (draw, &offset) in self.draws.iter().zip(&self.offsets) {
            if draw.compacted {
                draws.push(draw.clone());
                offsets.push(offset);
            } else {
                for instances in visibility.runs(draw.instances.clone()) {
                    draws.push(ColorDraw {
                        shared_skin: false,
                        source: instances.start,
                        instances,
                        compacted: false,
                    });
                    offsets.push(0);
                }
            }
        }
        (draws, offsets)
    }
    fn compact(
        &mut self,
        range: Range<u32>,
        bounds: ([f32; 3], [f32; 3]),
        parts: &[super::super::GpuPart],
    ) {
        let first = self.commands.len() as u64;
        let kernel = usize::from(range.len() > 32);
        self.ranges[kernel].push(range.clone());
        let desc = &mut self.descriptors[kernel];
        append_bounds(desc, bounds, parts);
        for v in [
            range.start,
            range.end,
            parts.len() as u32,
            DrawTable::part_index(first as usize),
        ] {
            desc.extend(v.to_ne_bytes());
        }
        self.commands.append(parts);
        self.candidates += range.len();
        self.offsets.push(first);
        self.draws.push(ColorDraw {
            shared_skin: false,
            source: range.start,
            instances: range,
            compacted: true,
        });
    }
}

// Each GPU run writes only its own compacted vertex slice and argument
// counts. Unchanged runs can survive even when other (animated) rows move.
struct Previous {
    source: Weak<InstanceSet>,
    vertices: Vec<InstanceVertex>,
    clip: [[u32; 4]; 4],
    keep_casters: bool,
    packet: Arc<Packet>,
}

impl Previous {
    fn compatible(&self, packet: &Arc<Packet>, clip: [[u32; 4]; 4], len: usize) -> bool {
        self.clip == clip
            && self.vertices.len() == len
            && (Arc::ptr_eq(&self.packet, packet)
                || (self.packet.descriptors == packet.descriptors
                    && self.packet.commands == packet.commands))
    }

    fn changes(&self, packet: &Packet, set: &Arc<InstanceSet>) -> ([Vec<u8>; 2], usize) {
        let mut dirty = [Vec::new(), Vec::new()];
        let mut candidates = 0;
        if self.source.as_ptr() != Arc::as_ptr(set) {
            for (i, out) in dirty.iter_mut().enumerate() {
                for (range, desc) in packet.ranges[i]
                    .iter()
                    .zip(packet.descriptors[i].as_chunks::<48>().0)
                {
                    let indices = range.start as usize..range.end as usize;
                    if self.vertices[indices.clone()] != set.vertices[indices] {
                        out.extend_from_slice(desc);
                        candidates += range.len();
                    }
                }
            }
        }
        (dirty, candidates)
    }
}

struct Bindings {
    buffers: [wgpu::Buffer; 5],
    group: wgpu::BindGroup,
}
/// One descriptor per dispatched workgroup. The kernels index by group_id,
/// never by arrayLength, so a dirty subset can reuse the full allocation.
/// All writes happen before the visibility pass in the owning view's encoder.
struct RunBuffer {
    contents: Vec<u8>,
    gpu: wgpu::Buffer,
}
impl RunBuffer {
    fn update(
        resident: &mut Option<Self>,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut super::super::SceneUploads,
        data: &[u8],
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<wgpu::Buffer> {
        let len = wgpu::BufferSize::new(data.len() as u64)?;
        debug_assert!(data.len().is_multiple_of(48));
        if let Some(run) = resident
            && let Some(prefix) = run.contents.get_mut(..data.len())
        {
            if prefix != data {
                let (offset, end) = changed_span(prefix, data);
                let size = wgpu::BufferSize::new((end - offset) as u64)?;
                uploads.copy(
                    device,
                    encoder,
                    &run.gpu,
                    offset as u64,
                    &data[offset..end],
                    size,
                );
                prefix[offset..end].copy_from_slice(&data[offset..end]);
                stats.xrg_table_bytes += size.get();
                stats.visibility_run_updates += 1;
            }
            stats.xrg_reused_tables += 1;
            return Some(run.gpu.clone());
        }
        let gpu = super::super::buffer(
            device,
            "Resident indirect visibility runs",
            data,
            Use::STORAGE | Use::COPY_DST,
        );
        stats.xrg_table_bytes += len.get();
        stats.visibility_run_allocations += 1;
        *resident = Some(Self {
            contents: data.to_vec(),
            gpu: gpu.clone(),
        });
        Some(gpu)
    }
}

fn changed_span(old: &[u8], next: &[u8]) -> (usize, usize) {
    let mut rows = old.chunks_exact(48).zip(next.chunks_exact(48));
    let first = rows.clone().position(|(a, b)| a != b).unwrap_or(0);
    let last = rows.rposition(|(a, b)| a != b).unwrap_or(0);
    (first * 48, (last + 1) * 48)
}

#[derive(Default)]
struct Slot {
    runs: [Option<RunBuffer>; 2],
    camera: super::super::instance_compact::ResidentCamera,
    groups: [Option<Bindings>; 2],
    args: Option<Table>,
    vertices: Option<wgpu::Buffer>,
}
// A main camera and an auxiliary camera can both keep their GPU outputs.
// A lane is owned by exactly one encode per frame. Contents are reusable
// only after checking the camera, draw order, mesh parts and instance rows.
#[derive(Default)]
struct Lane {
    slot: Slot,
    previous: Option<Previous>,
}

#[derive(Default)]
pub(super) struct Compiler {
    kernels: Option<[wgpu::ComputePipeline; 2]>,
    resident: Lane,
    auxiliary: Option<Box<Lane>>,
    orders: [Option<Option<[Option<usize>; 2]>>; 8],
    // A weak plan identity includes each mesh, order, winding, and material
    // class. Dynamic poses / data never participate in a cached GPU run.
    layout: Option<(Weak<InstanceDrawPlan>, Arc<Packet>)>,
    used: usize,
}
impl Compiler {
    pub(super) fn begin_frame(&mut self) {
        if self.used < 2 {
            self.auxiliary = None;
        }
        self.used = 0;
    }
    pub(super) fn discard_camera(&mut self) {
        // A cancelled encoder can contain writes to any resident table.
        // Drop its CPU mirrors with the GPU handles, not just the uniform.
        self.resident = Lane::default();
        self.auxiliary = None;
    }
    pub(super) fn invalidate(&mut self) {
        self.resident.previous = None;
        if let Some(lane) = &mut self.auxiliary {
            lane.previous = None;
        }
    }

    // Compile one scheduling decision per non-empty kernel set. The
    // order changes dispatches, never draw order or instance ownership.
    fn order(&mut self, packet: &Packet) -> Option<[Option<usize>; 2]> {
        let [small, large] = packet.descriptors.each_ref().map(|d| !d.is_empty());
        let long_first = large && packet.descriptors[1].len() * 2 > packet.descriptors[0].len();
        let key = usize::from(small) | usize::from(large) << 1 | usize::from(long_first) << 2;
        *self.orders[key].get_or_insert_with(|| {
            super::super::render_world::visibility_order(small, large, long_first)
        })
    }

    fn encode(
        &mut self,
        (device, encoder, uploads): (&wgpu::Device, &mut wgpu::CommandEncoder, &mut SceneUploads),
        set: &Arc<InstanceSet>,
        (clip, keep_casters): ([[f32; 4]; 4], bool),
        packet: &Arc<Packet>,
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<(wgpu::Buffer, wgpu::Buffer)> {
        let limits = device.limits();
        let size = set.vertices.len() as u64 * INSTANCE_STRIDE;
        if !supported(device, size)
            || set.buffer.size() < size
            || set.buffer.size() > limits.max_storage_buffer_binding_size
            || !clip.as_flattened().iter().all(|x| x.is_finite())
            || packet.commands.len() == 0
            || packet.commands.len() as u64 > limits.max_storage_buffer_binding_size
            || packet.descriptors.iter().any(|d| {
                d.len() as u64 > limits.max_storage_buffer_binding_size
                    || (d.len() / 48) > limits.max_compute_workgroups_per_dimension as usize
            })
        {
            return None;
        }
        let order = self.order(packet)?;
        if self.kernels.is_none() {
            let source = concat!(
                include_str!("../../instance_compact.wgsl"),
                "\n",
                include_str!("../visibility.wgsl")
            );
            #[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "web-3d")))]
            let source = wgpu::ShaderSource::Wgsl(source.into());
            #[cfg(not(all(
                target_arch = "wasm32",
                target_os = "unknown",
                not(feature = "web-3d")
            )))]
            let source = {
                let module = super::super::render_world::receiver::parse_wgsl(source)
                    .inspect_err(|error| tracing::warn!(%error,"XRG culling shader unavailable"))
                    .ok()?;
                wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module))
            };
            let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRG split instance culling"),
                source,
            });
            let wide = limits.max_compute_workgroup_size_x >= 128
                && limits.max_compute_invocations_per_workgroup >= 128
                && std::env::var_os("XRACK_WIDE_CULL").is_none_or(|v| v != "0");
            let kernels =
                ["short_runs", if wide { "wide_runs" } else { "long_runs" }].map(|name| {
                    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: None,
                        module: &shader,
                        entry_point: Some(name),
                        compilation_options: Default::default(),
                        cache: None,
                    })
                });
            if let Some(err) = pollster::block_on(errors.pop()) {
                tracing::warn!(%err,"XRG instance pipeline fallback");
                return None;
            }
            self.kernels = Some(kernels);
        }
        let kernels = self.kernels.as_ref()?;
        // Never overwrite another view's arguments or output before it draws.
        let mut extra = Lane::default();
        let ordinal = self.used;
        self.used += 1;
        let stamp = clip.map(|row| row.map(f32::to_bits));
        let lane = match ordinal {
            0 => &mut self.resident,
            1 if size <= 4 * 1024 * 1024
                && packet.commands.len() <= 1024 * 1024
                && set.buffer.size() <= 4 * 1024 * 1024 =>
            {
                self.auxiliary.get_or_insert_with(Default::default).as_mut()
            }
            _ => &mut extra,
        };
        let mut prior = lane.previous.take();
        let slot = &mut lane.slot;
        if slot.vertices.as_ref().is_none_or(|v| v.size() < size) {
            slot.vertices = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRG visible instance slices"),
                size,
                usage: Use::STORAGE | Use::VERTEX,
                mapped_at_creation: false,
            }));
        }
        let vertices = slot.vertices.as_ref()?;
        let changes = prior
            .as_ref()
            .filter(|old| {
                old.keep_casters == keep_casters
                    && old.compatible(packet, stamp, set.vertices.len())
            })
            .map(|old| old.changes(packet, set));
        let args = packet.commands.allocate(&mut slot.args, device, stats);
        // Bound CPU history. Views using temporary buffers never replace it.
        if ordinal < 2 && size <= 4 * 1024 * 1024 {
            let mut old = prior.take().unwrap_or_else(|| Previous {
                source: Weak::new(),
                vertices: Vec::new(),
                clip: stamp,
                keep_casters,
                packet: packet.clone(),
            });
            if old.source.as_ptr() != Arc::as_ptr(set) {
                old.vertices.clone_from(&set.vertices);
                old.source = Arc::downgrade(set);
            }
            old.clip = stamp;
            old.keep_casters = keep_casters;
            old.packet = packet.clone();
            lane.previous = Some(old);
        }
        if changes.as_ref().is_some_and(|(_, rows)| *rows == 0) {
            stats.xrg_visibility_hits += 1;
            return Some((vertices.clone(), args));
        }
        let (descriptors, candidates) = changes
            .as_ref()
            .map_or((&packet.descriptors, packet.candidates), |(runs, n)| {
                (runs, *n)
            });
        let camera = slot.camera.upload(
            device,
            encoder,
            uploads,
            clip,
            (keep_casters, false, [0, 0]),
            stats,
        );
        let runs: [Option<wgpu::Buffer>; 2] = std::array::from_fn(|i| {
            RunBuffer::update(
                &mut slot.runs[i],
                device,
                encoder,
                uploads,
                &descriptors[i],
                stats,
            )
        });
        if crate::rdg::capturing() {
            use crate::rdg::Access::{StorageRead, StorageReadWrite, StorageWrite, Uniform};
            crate::rdg::compute_buffers(
                [
                    (&set.buffer, StorageRead),
                    (vertices, StorageWrite),
                    (&camera, Uniform),
                    (&args, StorageReadWrite),
                ]
                .into_iter()
                .chain(runs.iter().flatten().map(|run| (run, StorageRead))),
            );
        }
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("XRG mixed visibility"),
                timestamp_writes: None,
            },
        );
        for i in order.into_iter().flatten() {
            let Some(runs) = &runs[i] else { continue };
            let groups = (descriptors[i].len() / 48) as u32;
            let sources = [&set.buffer, vertices, &camera, &args, runs];
            let key = &mut slot.groups[i];
            if key.as_ref().is_none_or(|b| b.buffers.each_ref() != sources) {
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("XRG instance runs"),
                    layout: &kernels[i].get_bind_group_layout(0),
                    entries: &std::array::from_fn::<_, 5, _>(|n| wgpu::BindGroupEntry {
                        binding: [0, 2, 3, 4, 5][n],
                        resource: sources[n].as_entire_binding(),
                    }),
                });
                *key = Some(Bindings {
                    buffers: sources.map(Clone::clone),
                    group,
                });
            } else {
                stats.gpu_visibility_binding_hits += 1;
            }
            pass.set_pipeline(&kernels[i]);
            pass.set_bind_group(0, &key.as_ref()?.group, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
            stats.gpu_frustum_dispatches += 1;
            stats.gpu_frustum_batches += u64::from(groups);
            stats.xrg_run_lengths[i] += u64::from(groups);
        }
        stats.gpu_frustum_candidates += candidates as u64;
        Some((vertices.clone(), args))
    }
}

impl InstanceBuffers {
    pub(in super::super) fn mixed_plan(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        (set, objects): (&Arc<InstanceSet>, &[SceneObject]),
        (visibility, filter): (Option<&Arc<SceneVisibility>>, Option<&SceneVisibility>),
        meshes: &mut MeshCache,
        camera: &SceneCamera,
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        let mode = policy();
        if mode == Policy::Off
            || set.view.is_some()
            || set.lightmap_parameters.is_some()
            || !set.buffer.usage().contains(Use::STORAGE)
            || set.vertices.len() != objects.len()
            || (mode == Policy::Auto && objects.len() < 3072)
        {
            return None;
        }
        let cacheable = set.data.is_none() && filter.is_none();
        let cached = self
            .mixed
            .layout
            .as_ref()
            .filter(|(source, _)| cacheable && source.as_ptr() == Arc::as_ptr(&set.plan));
        let packet = if let Some((_, p)) = cached {
            stats.xrg_layout_hits += 1;
            p.clone()
        } else {
            let mut packet = Packet::default();
            for rows in set.draw_ranges() {
                let obj = &objects[rows.start as usize];
                let kind = &obj.mesh;
                let bounds = obj.render_bounds();
                let simple = kind.influences().is_none()
                    && kind.morph_geometry().is_none()
                    && kind.model_blend().is_none()
                    && kind.blended_parts().is_empty()
                    && !matches!(kind, Mesh3D::Imported(m) if !m.capture_sources().is_empty() || m.uses_item_textures())
                    && bounds.0.into_iter().chain(bounds.1).all(f32::is_finite)
                    && (mode == Policy::Force || rows.len() >= 8)
                    && rows.clone().all(|j| {
                        filter.is_none_or(|f| f.contains(j))
                            && set
                                .data
                                .as_ref()
                                .is_none_or(|d| d.rows[j as usize] == [0.; 4])
                            && objects[j as usize].render_bounds() == bounds
                    });
                if !simple {
                    packet.direct(rows.clone());
                    continue;
                }
                let mesh = meshes.get(device, queue, kind);
                if mesh.parts.is_empty()
                    || mesh.parts.len() > 256
                    || mesh.parts.iter().any(|p| {
                        p.surface.blend
                            || p.surface.transmission
                            || p.surface.topology != MeshTopology::Triangles
                            || p.material.program(false).is_some()
                    })
                {
                    packet.direct(rows.clone());
                    continue;
                }
                let mut first = rows.start;
                while first < rows.end {
                    let end = rows.end.min(first.saturating_add(MAX_RUN as u32));
                    packet.compact(first..end, bounds, &mesh.parts);
                    first = end;
                }
            }
            let packet = Arc::new(packet);
            if cacheable {
                self.mixed.layout = Some((Arc::downgrade(&set.plan), packet.clone()));
            }
            packet
        };
        if packet.candidates == 0 || (mode == Policy::Auto && packet.candidates < 3072) {
            return None;
        }
        // Without a CPU visibility mask every batch must be certified.
        // Fall back before recording a dispatch if any range needs the CPU.
        if visibility.is_none() && packet.candidates != objects.len() {
            return None;
        }
        let visibility = visibility
            .cloned()
            .unwrap_or_else(|| Arc::new(SceneVisibility::all(objects.len())));
        let (compact, args) = self.mixed.encode(
            (device, encoder, uploads),
            set,
            (camera.clip_rows(), self.keep_casters),
            &packet,
            stats,
        )?;
        let (draws, starts) = packet.visible(&visibility);
        let indirect = Indirect {
            args,
            starts,
            lod_meshes: Vec::new(),
            part_rows: Vec::new(),
            palette: false,
        };
        Some(Arc::new(ColorPlan {
            source: Arc::downgrade(set),
            visibility,
            include_blended: false,
            allow_compaction: true,
            probes: None,
            lightmaps: false,
            indirect: Some(indirect),
            compact_lightmaps: None,
            compact: Some(compact),
            compact_data: None,
            compact_rows: Vec::new(),
            draws,
        }))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
