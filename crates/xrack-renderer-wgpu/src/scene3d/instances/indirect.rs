//! Optional mixed-scene culling. The ordered color list can contain both
//! compacted GPU draws and ordinary draws with their original instance data.
use super::super::{MeshCache, instance_compact::Indirect};
use super::*;
use crate::scene3d::render_world::draws::DrawTable;
use wgpu::BufferUsages as Use;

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
    commands: Vec<u8>,
    offsets: Vec<u64>,
    draws: Vec<ColorDraw>,
    candidates: usize,
}
impl Packet {
    fn direct(&mut self, instances: Range<u32>) {
        self.offsets.push(0);
        self.draws.push(ColorDraw {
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
        let desc = &mut self.descriptors[usize::from(range.len() > 32)];
        for [x, y, z] in [bounds.0, bounds.1] {
            append_floats(desc, [x, y, z, 0.]);
        }
        for v in [
            range.start,
            range.end,
            parts.len() as u32,
            DrawTable::part_index(first as usize),
        ] {
            desc.extend(v.to_ne_bytes());
        }
        DrawTable::append_parts(&mut self.commands, parts);
        self.candidates += range.len();
        self.offsets.push(first);
        self.draws.push(ColorDraw {
            source: range.start,
            instances: range,
            compacted: true,
        });
    }
}

struct Table {
    data: Vec<u8>,
    gpu: wgpu::Buffer,
}
#[derive(Default)]
struct Slot {
    runs: [Option<Table>; 2],
    args: Option<Table>,
    vertices: Option<wgpu::Buffer>,
}
#[derive(Default)]
pub(super) struct Compiler {
    kernels: Option<[wgpu::ComputePipeline; 2]>,
    resident: Slot,
    orders: [Option<Option<[Option<usize>; 2]>>; 8],
    // A weak plan identity includes each mesh, order, winding, and material
    // class. Dynamic poses / data never participate in a cached GPU run.
    layout: Option<(Weak<InstanceDrawPlan>, Arc<Packet>)>,
    pub(super) used: bool,
}
fn table(
    slot: &mut Option<Table>,
    device: &wgpu::Device,
    bytes: &[u8],
    indirect: bool,
    stats: &mut super::super::SceneDrawStats,
) -> wgpu::Buffer {
    if let Some(old) = slot
        && old.data == bytes
    {
        stats.xrg_reused_tables += 1;
        return old.gpu.clone();
    }
    stats.xrg_table_bytes += bytes.len() as u64;
    let flags = if indirect {
        Use::INDIRECT | Use::STORAGE
    } else {
        Use::STORAGE
    };
    let gpu = buffer(device, "XRG material batch table", bytes, flags);
    *slot = Some(Table {
        data: bytes.to_vec(),
        gpu: gpu.clone(),
    });
    gpu
}
impl Compiler {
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
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        set: &InstanceSet,
        clip: [[f32; 4]; 4],
        packet: &Packet,
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<(wgpu::Buffer, wgpu::Buffer)> {
        let limits = device.limits();
        let size = set.vertices.len() as u64 * INSTANCE_STRIDE;
        if !supported(device, size)
            || set.buffer.size() < size
            || set.buffer.size() > limits.max_storage_buffer_binding_size
            || !clip.as_flattened().iter().all(|x| x.is_finite())
            || packet.commands.is_empty()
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
                include_str!("../instance_compact.wgsl"),
                "\n",
                include_str!("visibility.wgsl")
            );
            let module = super::super::render_world::receiver::parse_wgsl(source)
                .inspect_err(|error| tracing::warn!(%error,"XRG culling shader unavailable"))
                .ok()?;
            let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRG split instance culling"),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
            });
            let kernels = ["short_runs", "long_runs"].map(|name| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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
        let mut extra = Slot::default();
        let slot = if std::mem::replace(&mut self.used, true) {
            &mut extra
        } else {
            &mut self.resident
        };
        if slot.vertices.as_ref().is_none_or(|v| v.size() < size) {
            slot.vertices = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRG visible instance slices"),
                size,
                usage: Use::STORAGE | Use::VERTEX,
                mapped_at_creation: false,
            }));
        }
        let vertices = slot.vertices.as_ref()?;
        let mut bytes = Vec::with_capacity(64);
        append_floats(&mut bytes, clip.into_iter().flatten());
        let camera = buffer(device, "XRG frustum", &bytes, Use::UNIFORM);
        let args = table(&mut slot.args, device, &packet.commands, true, stats);
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("XRG mixed visibility"),
                timestamp_writes: None,
            },
        );
        for i in order.into_iter().flatten() {
            let desc = &packet.descriptors[i];
            let groups = (desc.len() / 48) as u32;
            let runs = table(&mut slot.runs[i], device, desc, false, stats);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRG instance runs"),
                layout: &kernels[i].get_bind_group_layout(0),
                entries: &[
                    (0, &set.buffer),
                    (2, vertices),
                    (3, &camera),
                    (4, &args),
                    (5, &runs),
                ]
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                }),
            });
            pass.set_pipeline(&kernels[i]);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
            stats.gpu_frustum_dispatches += 1;
            stats.gpu_frustum_batches += u64::from(groups);
            stats.xrg_run_lengths[i] += u64::from(groups);
        }
        stats.gpu_frustum_candidates += packet.candidates as u64;
        Some((vertices.clone(), args))
    }
}

impl InstanceBuffers {
    pub(in super::super) fn mixed_plan(
        &mut self,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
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
        let (compact, args) =
            self.mixed
                .encode(device, encoder, set, camera.clip_rows(), &packet, stats)?;
        let (draws, starts) = packet.visible(&visibility);
        let indirect = Indirect { args, starts };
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
