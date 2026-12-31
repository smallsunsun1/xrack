//! One stable GPU color index stream for resident models and streamed leaves.
//! The two adapters only define how a vertex is addressed and projected.
use super::super::*;
use std::{collections::HashMap, sync::Arc};
use wgpu::{Buffer, BufferUsages as Use, Device};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrianglePath {
    /// Skip setup on small assets. Ineligible draws always keep their original pipeline.
    #[default]
    Auto,
    Hardware,
    Hybrid,
}
impl TrianglePath {
    pub(in crate::scene3d) fn wants(self, blocks: u32) -> bool {
        self == Self::Hybrid || self == Self::Auto && blocks >= 1024
    }
}
const MAX_BYTES: u64 = 64 << 20;
pub(in crate::scene3d) fn supported(d: &Device, n: u32) -> bool {
    let l = d.limits();
    (1..=l.max_compute_workgroups_per_dimension.min(32768)).contains(&n)
        && l.max_compute_workgroup_size_x >= 64
        && l.max_compute_invocations_per_workgroup >= 64
        && l.max_storage_buffers_per_shader_stage >= 7
        && l.max_bindings_per_bind_group >= 15
        && u64::from(n) * 96 * 16 <= l.max_storage_buffer_binding_size.min(l.max_buffer_size)
}
pub(in crate::scene3d) struct Pipelines {
    classify: wgpu::ComputePipeline,
    scan: wgpu::ComputePipeline,
    emit: wgpu::ComputePipeline,
    stream: bool,
}
struct Dispatch {
    groups: [wgpu::BindGroup; 3],
    masks: Buffer,
    blocks: u32,
    #[cfg(not(target_family = "wasm"))]
    queued: Option<Box<[Vec<(u32, Buffer)>; 3]>>,
}

impl Pipelines {
    fn source(stream: bool) -> &'static str {
        if stream {
            concat!(
                include_str!("../world/shared.wgsl"),
                "\n",
                include_str!("../world/geometry.wgsl"),
                "\n",
                include_str!("stream.wgsl"),
                "\n",
                include_str!("triangles.wgsl")
            )
        } else {
            concat!(
                include_str!("resident.wgsl"),
                "\n",
                include_str!("depth.wgsl"),
                "\n",
                include_str!("triangles.wgsl")
            )
        }
    }
    pub(in crate::scene3d) fn new(d: &Device, stream: bool) -> Self {
        let code = Self::source(stream);
        let module = crate::rdg::ComputeModule::new(
            d,
            wgpu::ShaderModuleDescriptor {
                label: Some("Scene triangle visibility"),
                source: wgpu::ShaderSource::Wgsl(code.into()),
            },
        );
        let make = |name| module.pipeline(d, name);
        Self {
            classify: make("classify_triangles"),
            scan: make("prefix_triangles"),
            emit: make("emit_triangles"),
            stream,
        }
    }
    pub(in crate::scene3d) fn record(
        &self,
        d: &Device,
        enc: &mut wgpu::CommandEncoder,
        out: &Packet,
        blocks: u32,
        inputs: &[(u32, &Buffer)],
    ) {
        if blocks == 0 {
            enc.clear_buffer(&out.masks, 0, None);
            enc.clear_buffer(&out.args, 0, None);
            return;
        }
        self.record_group(enc, &[self.prepare_dispatch(d, out, blocks, inputs)]);
    }

    fn prepare_dispatch(
        &self,
        d: &Device,
        out: &Packet,
        blocks: u32,
        inputs: &[(u32, &Buffer)],
    ) -> Dispatch {
        let run = |pipe: &wgpu::ComputePipeline, inputs: &[(u32, &Buffer)]| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Scene triangle resources"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &inputs
                    .iter()
                    .map(|&(binding, b)| wgpu::BindGroupEntry {
                        binding,
                        resource: b.as_entire_binding(),
                    })
                    .collect::<Vec<_>>(),
            })
        };
        let mut buffers = inputs.to_vec();
        buffers.push((5, &out.masks));
        if let Some(samples) = &out.samples {
            buffers.push((8, samples));
        }
        let classify = run(&self.classify, &buffers);
        let prefix = [inputs[0], (5, &out.masks), (7, &out.args)];
        let scan = run(&self.scan, &prefix);
        let mut index = vec![(5, &out.masks), (6, &out.elements)];
        if !self.stream {
            index.extend([inputs[0], inputs[2]]);
        }
        let emit = run(&self.emit, &index);
        Dispatch {
            groups: [classify, scan, emit],
            masks: out.masks.clone(),
            blocks,
            #[cfg(not(target_family = "wasm"))]
            queued: (!self.stream && crate::viewport_gpu_timing::deferred::wants_bindings()).then(
                || {
                    Box::new([buffers.as_slice(), &prefix, index.as_slice()].map(|set| {
                        set.iter()
                            .map(|&(binding, b)| (binding, b.clone()))
                            .collect()
                    }))
                },
            ),
        }
    }

    // Each resident packet owns its mask, output and indirect arguments.
    // All clears precede the compute scope. Dispatch boundaries preserve
    // the per-packet storage dependencies inside that scope.
    fn record_group(&self, enc: &mut wgpu::CommandEncoder, dispatches: &[Dispatch]) {
        if dispatches.is_empty() {
            return;
        }
        use crate::viewport_gpu_timing::deferred::{self, Producer};
        let _block = deferred::consecutive(enc);
        {
            let _stage = Producer::TriangleClear.enter();
            deferred::clear_batch(enc, dispatches.iter().map(|job| &job.masks));
        }
        let _stage = Producer::Triangles.enter();
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            enc,
            &wgpu::ComputePassDescriptor {
                label: Some("Ordered color triangles"),
                timestamp_writes: None,
            },
        );
        for (stage, pipe) in [&self.classify, &self.scan, &self.emit]
            .into_iter()
            .enumerate()
        {
            pass.set_pipeline(pipe);
            for job in dispatches {
                pass.set_bind_group(0, &job.groups[stage], &[]);
                pass.dispatch_workgroups(if stage == 1 { 1 } else { job.blocks }, 1, 1);
            }
        }
        drop(pass);
        #[cfg(not(target_family = "wasm"))]
        if dispatches.iter().all(|d| d.queued.is_some()) {
            deferred::offer(enc, Producer::Triangles, || Self::branch(dispatches));
        }
    }
    #[cfg(not(target_family = "wasm"))]
    fn branch(dispatches: &[Dispatch]) -> crate::rdg::scene_queue::Request {
        use crate::rdg::scene_queue::{Call, Input, Purpose, Request};
        let mut request = Request {
            purpose: Purpose::Geometry,
            inputs: Vec::new(),
            calls: Vec::new(),
        };
        let mut ids = HashMap::new();
        for (step, entry) in ["classify_triangles", "prefix_triangles", "emit_triangles"]
            .into_iter()
            .enumerate()
        {
            for d in dispatches {
                let Some(groups) = &d.queued else { continue };
                let bindings = groups[step]
                    .iter()
                    .map(|(binding, buffer)| {
                        // Non-indexed meshes and views without a depth pyramid
                        // use the same read-only handle for multiple bindings.
                        let id = ids.entry(buffer).or_insert_with(|| {
                            let id = request.inputs.len();
                            request.inputs.push(Input::Buffer(buffer.clone()));
                            id
                        });
                        (*binding, *id)
                    })
                    .collect();
                request.calls.push(Call {
                    entry,
                    source: Self::source(false),
                    bindings,
                    groups: [if step == 1 { 1 } else { d.blocks }, 1, 1],
                });
            }
        }
        request
    }
}
pub(in crate::scene3d) struct Packet {
    pub(super) masks: Buffer,
    pub elements: Buffer,
    pub args: Buffer,
    pub samples: Option<Buffer>,
}
pub(in crate::scene3d) fn bytes(n: u64, stream: bool) -> u64 {
    32 + n * (12 + 96 * 4 + if stream { 32 * 16 } else { 0 })
}
impl Packet {
    pub(in crate::scene3d) fn new(d: &Device, blocks: u32, stream: bool) -> Self {
        let n = u64::from(blocks);
        let allocate = |label, size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: Use::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        Self {
            masks: allocate("Color block masks", 12 * n, Use::COPY_DST | Use::COPY_SRC),
            elements: allocate(
                "Ordered GPU elements",
                96 * 4 * n,
                Use::INDEX | Use::COPY_SRC | Use::COPY_DST,
            ),
            args: allocate(
                "Color index count",
                32,
                Use::INDIRECT | Use::COPY_SRC | Use::COPY_DST,
            ),
            samples: stream
                .then(|| allocate("Rasterized micro samples", 32 * 16 * n, Use::empty())),
        }
    }
}

struct Resident {
    mesh: Weak<xrack_runtime::scene3d::MeshGeometry>,
    packet: Arc<Packet>,
    projection: Vec<u8>,
    size: u64,
}
#[derive(Default)]
pub(in crate::scene3d) struct Native {
    kernels: Option<Pipelines>,
    entries: HashMap<(usize, u32), Resident>,
}
pub(in crate::scene3d) type Draws = HashMap<u32, Arc<Packet>>;
// Cost planning and recording must inspect the same visible, eligible draws.
fn candidate(
    d: &Device,
    draws: &MeshColorDraws<'_>,
    draw: &instances::ColorDraw,
    policy: TrianglePath,
    tuning: bool,
) -> Option<(u32, u32)> {
    use xrack_runtime::scene3d::MeshTopology;
    if draw.compacted || draw.instances.len() != 1 || draw.source != draw.instances.start {
        return None;
    }
    let kind = &draws.objects[draw.source as usize].mesh;
    let Mesh3D::Imported(asset) = kind else {
        return None;
    };
    let count = u32::try_from(kind.vertices().len()).ok()?;
    let blocks = count.div_ceil(96);
    if !(policy.wants(blocks) || tuning && blocks >= 128)
                || !supported(d, blocks)
                || !count.is_multiple_of(3)
                || kind.influences().is_some()
                || kind.morph_geometry().is_some()
                || kind.model_blend().is_some()
                || kind.shader_displacement() != 0.
                || draws
                    .geometry
                    .deformation_for(draw.source, RasterMode::Fill)
                    .is_some()
                || !kind.has_opaque_parts()
                || asset.uses_item_textures()
                || !asset.capture_sources().is_empty()
                || kind.parts().len() != 1
                || kind.parts()[0].vertices != (0..count as usize)
                || kind.parts()[0].topology != MeshTopology::Triangles
                // Fragment shading cannot change the silhouette used by
                // the culler. Reject custom vertices even at zero declared
                // displacement and leave texture-dependent passes alone.
                || kind.materials().iter().any(|mat| mat.shader.as_ref().is_some_and(|shader|
                   shader.vertex_program().is_some() || !shader.textures.is_empty()
                ))
    {
        return None;
    }
    Some((blocks, count))
}

pub(in crate::scene3d) fn has_candidates(
    d: &Device,
    draws: &MeshColorDraws<'_>,
    policy: TrianglePath,
    tuning: bool,
) -> bool {
    policy != TrianglePath::Hardware
        && draws.set.buffer_offsets().is_empty()
        && !draws.plan.is_some_and(|p| p.indirect.is_some())
        && draws
            .set
            .color_draws(draws.plan, draws.visibility)
            .any(|draw| candidate(d, draws, &draw, policy, tuning).is_some())
}
impl Native {
    pub(in crate::scene3d) fn prepare(
        &mut self,
        (d, enc, queue, meshes): (
            &Device,
            &mut wgpu::CommandEncoder,
            &wgpu::Queue,
            &mut MeshCache,
        ),
        draws: &MeshColorDraws<'_>,
        view: (SceneCamera, [u32; 2], [u32; 4], u32),
        (policy, tuner, lights): (
            TrianglePath,
            Option<&mut super::calibration::Calibration>,
            u32,
        ),
        depth: Option<&world::ViewDepth>,
        stats: &mut SceneDrawStats,
        lighting: &mut super::super::screen_lighting::ScreenLighting,
    ) -> Draws {
        let (camera, size, [x, y, w, h], samples) = view;
        let depth = depth.filter(|p| {
            p.view.texture().sample_count() == samples
                && p.size == size
                && p.reverse == (camera.depth_clear() != 1.)
        });
        let mode = if let Some(p) = depth {
            2 + u32::from(p.reverse) + 16 * u32::from(samples > 1)
        } else {
            u32::from(samples == 1)
        };
        let mut ready = HashMap::new();
        if policy == TrianglePath::Hardware
            || !draws.set.buffer_offsets().is_empty()
            || draws.plan.is_some_and(|p| p.indirect.is_some())
        {
            return ready;
        }
        self.entries.retain(|_, r| r.mesh.strong_count() != 0);
        let mut allocated = self.entries.values().map(|r| r.size).sum::<u64>();
        let mut candidates = Vec::new();
        for draw in draws.set.color_draws(draws.plan, draws.visibility) {
            let Some((blocks, count)) = candidate(d, draws, &draw, policy, tuner.is_some()) else {
                continue;
            };
            let object = &draws.objects[draw.source as usize];
            let Mesh3D::Imported(asset) = &object.mesh else {
                continue;
            };
            candidates.push((draw, object, asset, blocks, count));
        }
        let threshold = if let Some(tuner) = tuner.filter(|_| !candidates.is_empty()) {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut projection = DefaultHasher::new();
            camera
                .clip_rows()
                .map(|r| r.map(f32::to_bits))
                .hash(&mut projection);
            let mut key = super::calibration::Key {
                size,
                scissor: [x, y, w, h],
                mode,
                moving: false,
                large: 0,
                medium: 0,
                complexity: 0,
                lights,
            };
            for (_, object, _, blocks, _) in &candidates {
                object
                    .transform_rows()
                    .map(|r| r.map(f32::to_bits))
                    .hash(&mut projection);
                if *blocks >= 1024 {
                    key.large += 1;
                } else {
                    key.medium += 1;
                }
                key.complexity = key.complexity.saturating_add(*blocks);
            }
            key.complexity = key
                .complexity
                .checked_next_power_of_two()
                .unwrap_or(u32::MAX);
            key.mode |= samples << 8;
            tuner.choose(key, projection.finish(), stats)
        } else {
            0
        };
        let mut dispatches = Vec::new();
        let mut inputs = super::indices::Inputs::default();
        for (draw, object, asset, blocks, count) in candidates {
            if blocks < threshold || ready.contains_key(&draw.source) {
                continue;
            }
            let kind = &object.mesh;
            // Applying a material may create a new MeshData wrapper each
            // frame. Only its immutable geometry controls the index packet.
            let key = (Arc::as_ptr(asset.geometry()) as usize, draw.source);
            let cost = bytes(u64::from(blocks), false);
            let mesh = meshes.get(d, queue, kind);
            let (format, remap) = match mesh.index.as_ref() {
                Some((b, wgpu::IndexFormat::Uint16)) => (1u32, b),
                Some((b, wgpu::IndexFormat::Uint32)) => (2u32, b),
                None => (0, &mesh.vertices),
            };
            let limit = d.limits().max_storage_buffer_binding_size;
            if [&mesh.vertices, remap]
                .iter()
                .any(|b| !b.usage().contains(Use::STORAGE) || b.size() > limit)
            {
                continue;
            }
            let entry = match self.entries.entry(key) {
                std::collections::hash_map::Entry::Occupied(old) => old.into_mut(),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    if allocated + cost > MAX_BYTES {
                        continue;
                    }
                    allocated += cost;
                    stats.gpu_triangle_source_bytes_saved += u64::from(count) * 16;
                    slot.insert(Resident {
                        mesh: Arc::downgrade(asset.geometry()),
                        packet: Arc::new(Packet::new(d, blocks, false)),
                        size: cost,
                        projection: Vec::new(),
                    })
                }
            };
            let mut params = Vec::with_capacity(144);
            append_floats(&mut params, camera.clip_rows().into_iter().flatten());
            append_floats(&mut params, object.transform_rows().into_iter().flatten());
            params.extend(
                [size[0], size[1], count, mode | (format << 2)]
                    .into_iter()
                    .flat_map(u32::to_ne_bytes),
            );
            append_floats(&mut params, [x, y, x + w, y + h].map(|p| p as f32));
            // A shared pyramid is transient. Reusing indices from another
            // depth producer could keep an uncovered surface hidden.
            if depth.is_none() && entry.projection == params {
                inputs.add(&mesh.vertices, &entry.packet, None);
                stats.gpu_triangle_reuses += 1;
                ready.insert(draw.source, entry.packet.clone());
                continue;
            }
            let info = buffer(
                d,
                "Resident triangle projection",
                &params,
                Use::UNIFORM | Use::COPY_SRC,
            );
            entry.projection = params;
            stats.gpu_triangle_tests += 1;
            stats.gpu_triangle_depth_tests += u64::from(depth.is_some());
            inputs.add(
                &mesh.vertices,
                &entry.packet,
                Some((&info, remap, depth.map(|p| &p.intervals))),
            );
            dispatches.push(
                self.kernels
                    .get_or_insert_with(|| Pipelines::new(d, false))
                    .prepare_dispatch(
                        d,
                        &entry.packet,
                        blocks,
                        &[
                            (0, &info),
                            (1, &mesh.vertices),
                            (2, remap),
                            (9, depth.map_or(&mesh.vertices, |p| &p.intervals)),
                        ],
                    ),
            );
            ready.insert(draw.source, entry.packet.clone());
        }
        let group = lighting.bind_geometry(inputs.layout);
        if !dispatches.is_empty()
            && let Some(kernels) = &self.kernels
        {
            let width = if group { dispatches.len() } else { 1 };
            for chunk in dispatches.chunks(width) {
                kernels.record_group(enc, chunk);
            }
            crate::rdg::event(|| {
                serde_json::json!({
                    "type":"geometry_recording","packets":ready.len(),
                    "rebuilt":dispatches.len(),"compute_passes":dispatches.len().div_ceil(width),
                    "dispatches":3*dispatches.len()
                })
            });
        }
        ready
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn resident_indices_observe_world_depth_and_keep_the_source_order()
-> Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: crate::rdg::ComputeModule::features(&adapter),
        ..Default::default()
    }))?;
    let kernels = Pipelines::new(&device, false);
    // One fully occluded triangle, then two frontmost ones. The output
    // must preserve remapped indices rather than renumbering the survivors.
    assert_eq!(MeshVertex::STRIDE, 14 * 4, "resident.wgsl source stride");
    let mut bytes = vec![0; 31 * MeshVertex::STRIDE];
    for (i, z) in [0.6f32, 0.2, 0.1].into_iter().enumerate() {
        for (lane, [x, y]) in [[-0.8, -0.5], [0., 0.5], [0.8, -0.5]]
            .into_iter()
            .enumerate()
        {
            let row = 30 - i * 3 - lane;
            let start = row * MeshVertex::STRIDE;
            let mut v = Vec::new();
            append_floats(&mut v, [x, y, z]);
            bytes[start..start + 12].copy_from_slice(&v);
            let linear = (i * 3 + lane) * MeshVertex::STRIDE;
            bytes[linear..linear + 12].copy_from_slice(&v);
        }
    }
    let verts = buffer(&device, "Native source", &bytes, Use::STORAGE);
    let short = buffer(
        &device,
        "u16 index",
        &(22u16..=30)
            .rev()
            .flat_map(u16::to_ne_bytes)
            .collect::<Vec<_>>(),
        Use::STORAGE,
    );
    let long = buffer(
        &device,
        "u32 index",
        &(22u32..=30)
            .rev()
            .flat_map(u32::to_ne_bytes)
            .collect::<Vec<_>>(),
        Use::STORAGE,
    );
    let pyramid = buffer(
        &device,
        "Depth bounds",
        &[0.4f32.to_ne_bytes(); 42].concat(),
        Use::STORAGE,
    );
    let packet = Packet::new(&device, 1, false);
    let grouped = Packet::new(&device, 1, false);
    let second = Packet::new(&device, 1, false);
    for (format, remap) in [(0, &verts), (1, &short), (2, &long)] {
        for (mode, count, first) in [(2, 6, 27), (1, 9, 30), (3, 3, 30)] {
            let mut data = vec![];
            for r in 0..7 {
                append_floats(&mut data, (0..4).map(|i| f32::from(i == r % 4)));
            }
            data.extend(
                [8u32, 8, 9, mode | (format << 2)]
                    .into_iter()
                    .flat_map(u32::to_ne_bytes),
            );
            append_floats(&mut data, [0., 0., 8., 8.]);
            let info = buffer(&device, "Camera", &data, Use::UNIFORM);
            let mut encoder = device.create_command_encoder(&Default::default());
            kernels.record(
                &device,
                &mut encoder,
                &packet,
                1,
                &[(0, &info), (1, &verts), (2, remap), (9, &pyramid)],
            );
            data[124..128].copy_from_slice(&1u32.to_ne_bytes());
            let other = buffer(&device, "Second camera", &data, Use::UNIFORM);
            kernels.record_group(
                &mut encoder,
                &[
                    kernels.prepare_dispatch(
                        &device,
                        &grouped,
                        1,
                        &[(0, &info), (1, &verts), (2, remap), (9, &pyramid)],
                    ),
                    kernels.prepare_dispatch(
                        &device,
                        &second,
                        1,
                        &[(0, &other), (1, &verts), (2, &verts), (9, &pyramid)],
                    ),
                ],
            );
            let mut source = super::indices::Inputs::default();
            source.add(&verts, &grouped, Some((&info, remap, Some(&pyramid))));
            source.add(&verts, &second, Some((&other, &verts, None)));
            source.add(&verts, &packet, None);
            let mut graph = crate::rdg::FrameGraph::default();
            let uses = source.layout.declare(&mut graph);
            use crate::rdg::Pipe;
            graph.pass("clear", Pipe::Copy, uses.clear, false);
            graph.pass("classify", Pipe::Compute, uses.classify, false);
            graph.pass("prefix", Pipe::Compute, uses.prefix, false);
            graph.pass("emit", Pipe::Compute, uses.emit, false);
            graph.pass("draw", Pipe::Graphics, uses.draw, true);
            let plan = graph.compile(false)?;
            // The shared mesh changes from storage read to vertex input.
            assert_eq!(plan.passes[4].dependencies, [1, 2, 3]);
            assert!(plan.passes[4].barriers.iter().any(|t| {
                t.from == Some(crate::rdg::Access::StorageRead)
                    && t.to == crate::rdg::Access::Vertex
            }));
            assert_eq!(plan.passes[4].uses.len(), 7);
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 120,
                usage: Use::MAP_READ | Use::COPY_DST,
                mapped_at_creation: false,
            });
            encoder.copy_buffer_to_buffer(&packet.args, 0, &read, 0, 4);
            encoder.copy_buffer_to_buffer(&packet.elements, 0, &read, 4, 36);
            for (base, job) in [(40, &grouped), (80, &second)] {
                encoder.copy_buffer_to_buffer(&job.args, 0, &read, base, 4);
                encoder.copy_buffer_to_buffer(&job.elements, 0, &read, base + 4, 36);
            }
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |status| tx.send(status).unwrap());
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let bytes = read.slice(..).get_mapped_range()?;
            let out: Vec<_> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|x| u32::from_ne_bytes(*x))
                .collect();
            assert_eq!(out[0], count);
            assert_eq!(&out[..1 + count as usize], &out[10..11 + count as usize]);
            assert_eq!(&out[20..], &[9, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
            assert!(
                out[1..]
                    .iter()
                    .take(count as usize)
                    .enumerate()
                    .all(|(i, &v)| v
                        == if format == 0 {
                            30 - first + i as u32
                        } else {
                            first - i as u32
                        })
            );
        }
    }
    Ok(())
}
