use super::graph::{Plan, Work};
use super::*;
use crate::rdg::ComputeModule;
use crate::scene3d::render_world::draws::DrawTable;
use crate::scene3d::render_world::triangles;
use xrack_painter::renderer::programs::DevicePrograms as _;
pub(super) mod cloth;
mod commands;
mod frame;
mod index;
pub(crate) mod lighting;
pub(crate) mod meshlet;
mod paging;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod parallel_tests;
mod particles;
pub(crate) mod pick;
pub mod resolve;
mod resources;
pub(crate) mod shadow;
mod upload;
mod view;
mod visibility;
#[cfg(xrg_bindings)]
pub(super) mod xrg;
use WorldPass::*;
use std::collections::BTreeMap;

pub(super) struct Inputs<'a> {
    pub batch: &'a Batch,
    pub focus: Option<Float3>,
    pub frame: &'a Frame,
    pub catalog: &'a Catalog,
    pub bindings: &'a [Instance],
    pub changes: &'a Changes,
    pub picks: &'a mut Vec<pick::Query>,
}
struct VoxelPipelines {
    packed: Option<Compute>,
    select: Compute,
    raster: Compute,
    grid: Buffer,
}
struct ParticleBuffers {
    force_table: Buffer,
    program: ParticleProgram,
    seed: Buffer,
    state: Buffer,
    alive: Buffer,
    indirect: Buffer,
    step: Compute,
    pack: particles::Compaction,
    module: ComputeModule,
    draw: Option<Draw>,
    tick: u64,
    last_tick: u64,
}

use crate::scene3d::buffer;
use std::sync::mpsc;
use wgpu::{Buffer, BufferUsages as Use, Device, Queue};

type Result<T> = std::result::Result<T, String>;
// Two 16-byte grid transforms followed by one 128-bit mask per light cell.
pub(super) const LIGHT_GRID_BYTES: u64 = 32 + 32 * 8 * 32 * 16;
pub(super) fn words(out: &mut Vec<u8>, values: impl IntoIterator<Item = u32>) {
    out.extend(values.into_iter().flat_map(u32::to_le_bytes));
}
pub(super) fn floats(out: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    words(out, values.into_iter().map(f32::to_bits));
}
pub(super) fn xyz(out: &mut Vec<u8>, [x, y, z]: Float3, w: f32) {
    floats(out, [x, y, z, w])
}
fn shader_source(body: &str) -> String {
    format!("{}\n{}", include_str!("../shared.wgsl"), body)
}
fn shader(device: &Device, label: &str, body: &str) -> ComputeModule {
    ComputeModule::new(
        device,
        wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(shader_source(body).into()),
        },
    )
}
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::scene3d) fn precompile(device: &Device, particles: bool) {
    let (module, entries): (_, &[&str]) = if particles {
        (
            shader(device, "World particles", include_str!("../particle.wgsl")),
            &[
                "simulate",
                "simulate_linear",
                "pack_particles",
                "particle_masks",
                "particle_offsets",
                "scatter_particles",
            ],
        )
    } else {
        (
            shader(device, "Crowd", include_str!("../pose.wgsl")),
            &["classify", "classify_streamed"],
        )
    };
    for entry in entries {
        let _ = Compute::pipeline(device, &module, entry);
    }
}

struct MotionPass {
    tracks: Buffer,
    rest: Buffer,
    kernel: Compute,
}

struct Compute {
    pipeline: wgpu::ComputePipeline,
    groups: Vec<wgpu::BindGroup>,
    label: &'static str,
}
impl Compute {
    fn pipeline(
        device: &Device,
        module: &ComputeModule,
        label: &'static str,
    ) -> wgpu::ComputePipeline {
        module.pipeline(device, label)
    }
    fn new(
        device: &Device,
        module: &ComputeModule,
        label: &'static str,
        sets: &[&[(u32, &Buffer)]],
    ) -> Self {
        let pipeline = Self::pipeline(device, module, label);
        let layout = pipeline.get_bind_group_layout(0);
        let groups = sets
            .iter()
            .map(|set| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &layout,
                    entries: &set
                        .iter()
                        .map(|&(binding, b)| wgpu::BindGroupEntry {
                            binding,
                            resource: b.as_entire_binding(),
                        })
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        Self {
            pipeline,
            groups,
            label,
        }
    }
    fn indirect(&self, encoder: &mut wgpu::CommandEncoder, jobs: &Buffer) {
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some(self.label),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[0], &[]);
        pass.dispatch_workgroups_indirect(jobs, 0);
    }
    fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, set: usize, [x, y, z]: [u32; 3]) {
        if x == 0 {
            return;
        }
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some(self.label),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[set], &[]);
        pass.dispatch_workgroups(x, y, z);
    }
}
#[derive(Clone, PartialEq)]
struct Key {
    ordered: bool,
    single_sided: bool,
    color: Vec<wgpu::TextureFormat>,
    depth: wgpu::TextureFormat,
    samples: u32,
    reverse: bool,
}
struct Draw {
    key: Key,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}
struct Request {
    page: u32,
    slot: u32,
    old: u32,
    taps: u32,
}
struct Transfer {
    list: Buffer,
    staging: Buffer,
    result: Option<mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>>,
    waiting: Vec<Request>,
    needed: bool,
    stalled: u8,
    measured_depth: bool,
}
pub(super) struct Resources {
    pub device: Device,
    pub lease: budget::Lease,
    pub reset_pages: bool,
    uniforms: Buffer,
    actors: Buffer,
    motion: Option<MotionPass>,
    scatter: Option<Compute>,
    mesh: Buffer,
    cloth: Option<cloth::Solver>,
    paging: Option<paging::Residency>,
    indices: Option<index::Indices>,
    shadow_indices: Option<index::Indices>,
    surfaces: Buffer,
    material_ids: Buffer,
    layers: Option<Buffer>,
    poses: Buffer,
    pose_map: Buffer,
    visible: Buffer,
    indirect: Buffer,
    lights: Buffer,
    light_grid: Option<Compute>,
    virtual_pages: bool,
    solids: Buffer,
    history: Buffer,
    atlas: wgpu::Texture,
    view: wgpu::TextureView,
    data_view: wgpu::TextureView,
    table: Buffer,
    slots: Buffer,
    demand: Buffer,
    transfer: Transfer,
    meshlets: Option<meshlet::Meshlets>,
    shadow: Option<shadow::ShadowBatch>,
    caster_index: shadow::CasterIndex,
    flags: Buffer,
    ranges: Buffer,
    picker: Option<pick::Picker>,
    last_hiz: bool,
    depth_dirty: bool,
    depth_members: usize,
    depth_history: meshlet::History,
    casting: bool,
    classify: Compute,
    pose: Compute,
    pose_jobs: Option<(Compute, Buffer)>,
    voxels: Buffer,
    linked: Option<lighting::Link>,
    damage_mask: Buffer,
    damage_jobs: Buffer,
    clear_bricks: Option<Compute>,
    view_geometry: view::ViewGeometryCache,
    voxelizer: Option<VoxelPipelines>,
    particles: Option<ParticleBuffers>,
    plans: BTreeMap<Work, Plan>,
    probe_sizes: [u64; 3],
    plan: Option<Work>,
    groups: u32,
    viewport: Option<[u32; 2]>,
    compact: Compute,
    parallel_bins: Option<visibility::Chain>,
    assemble: Option<Compute>,
    #[cfg(xrg_bindings)]
    xrg_kernels: xrg::Kernels,
    inject: Compute,
    bounce: Compute,
    accumulate: Compute,
    resolve: Compute,
    ordered: Option<(triangles::Pipelines, triangles::Packet)>,
    use_ordered: bool,
    draw_module: wgpu::ShaderModule,
    draw: Option<Draw>,
    initialized: bool,
    probes_suspended: bool,
    time: Option<f32>,
    camera: Option<[[f32; 4]; 4]>,
}
fn upload(q: &Queue, atlas: &wgpu::Texture, layer: u32, size: u32, data: &[u8]) {
    q.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: atlas,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size * 4),
            rows_per_image: Some(size),
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
    );
}
// Software Vulkan executes the same compute and indirect passes in headless
// tests. Hardware-only benchmarks enforce their adapter policy at selection.
fn supports_world_adapter(kind: wgpu::DeviceType, backend: wgpu::Backend) -> bool {
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, VirtualGpu};
    matches!(kind, IntegratedGpu | DiscreteGpu | VirtualGpu)
        || (kind == Cpu && backend == wgpu::Backend::Vulkan)
}

#[test]
fn software_world_rendering_requires_vulkan() {
    use wgpu::{Backend, DeviceType};
    assert!(supports_world_adapter(DeviceType::Cpu, Backend::Vulkan));
    assert!(!supports_world_adapter(DeviceType::Cpu, Backend::Dx12));
    assert!(!supports_world_adapter(DeviceType::Other, Backend::Vulkan));
    assert!(supports_world_adapter(
        DeviceType::DiscreteGpu,
        Backend::Dx12
    ));
    assert!(supports_world_adapter(
        DeviceType::IntegratedGpu,
        Backend::Metal
    ));
}

impl Resources {
    pub fn new(
        d: &Device,
        q: &Queue,
        b: &Batch,
        catalog: &Catalog,
        mut lease: budget::Lease,
    ) -> Result<Self> {
        let limits = d.limits();
        let adapter = d.adapter_info();
        if !supports_world_adapter(adapter.device_type, adapter.backend)
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_compute_workgroup_size_y < 4
            || limits.max_compute_workgroup_size_z < 4
            || limits.max_compute_workgroups_per_dimension < b.capacity.max(32)
            || limits.max_storage_buffers_per_shader_stage < 7
            || limits.max_texture_array_layers < lease.slots
            || limits.max_texture_dimension_2d < b.texture.edge
        {
            return Err(format!(
                "world rendering requires a supported compute adapter, indirect draws and storage buffers on {}",
                adapter.name
            ));
        }
        let storage = Use::STORAGE;
        let input = storage | Use::COPY_DST;
        let alloc = |label: &str, size: u64, usage: Use| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let n = u64::from(b.capacity);
        let probes = b.volume.size.map(u64::from).iter().product::<u64>() * 16;
        let cache_bytes = probes * u64::from(catalog.scene.light_levels);
        let (keys, nodes) = b.skin.encode();
        let [pose_bytes, local_bytes] = pose_storage(b, catalog);
        let light_bytes = 128 * 32 + LIGHT_GRID_BYTES + catalog.shadow_storage(probes);
        if [
            pose_bytes,
            local_bytes,
            light_bytes,
            cache_bytes,
            (catalog.vertices
                + catalog
                    .stream
                    .as_ref()
                    .map_or(0, GeometryStream::vertex_capacity)) as u64
                * 112,
            keys.len() as u64,
            n * 80,
            (n + 1) * 4 * catalog.ranges.len() as u64,
        ]
        .iter()
        .any(|&v| {
            v > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
        }) {
            return Err("world batch exceeds GPU storage binding size, split the batch".into());
        }
        let occupancy_bytes = if catalog.scene.voxelize {
            cache_bytes / 4
        } else {
            4
        };
        lease.admit_lighting(
            light_bytes
                + cache_bytes
                + occupancy_bytes * (1 + u64::from(catalog.light_group.is_some())),
        )?;
        let fixed = WorldReservation::calculate(b, catalog).buffer_bytes;
        // Linked worlds resolve occupancy at the viewport barrier and
        // run the full vec4 kernels there. A compact per-world XRG layout
        // may omit a ping-pong slot or use three floats per cell. Neither
        // layout can back the linked passes. Charge shared scratch once.
        let shared_probes = !cfg!(xrg_bindings) || catalog.light_group.is_some();
        let fixed = if shared_probes {
            fixed - 3 * probes
        } else {
            fixed
        };
        // The immutable vertex stream is charged once per device after
        // packing. Visibility, poses, materials and history remain private.
        let arena = catalog
            .arena
            .as_ref()
            .map(|m| m.acquire(d, &lease))
            .transpose()?;
        lease.charge(
            budget::Storage::Batch,
            if arena.is_some() {
                fixed
                    - (catalog.vertices
                        + catalog
                            .stream
                            .as_ref()
                            .map_or(0, GeometryStream::vertex_capacity))
                        as u64
                        * 112
            } else if catalog.stream.is_some() || catalog.cloth.is_some() {
                fixed
            } else {
                fixed - catalog.vertices as u64 * 112
            },
        )?;
        let uniforms = alloc(
            "World parameters",
            lighting::PARAMS as u64,
            Use::UNIFORM | Use::COPY_DST,
        );
        let actors = alloc("Crowd roots", n * 80, input);
        let motion = if catalog.motion.is_empty() && catalog.segments.is_empty() {
            None
        } else {
            let rest = alloc("Resident rest transforms", n * 80, input);
            let mut bytes = Vec::with_capacity(n as usize * 64);
            for track in catalog.motion.iter().take(n as usize) {
                for wave in track.waves {
                    xyz(&mut bytes, wave.sine, wave.phase);
                    xyz(&mut bytes, wave.cosine, wave.speed);
                }
            }
            for segment in catalog.segments.iter().take(n as usize) {
                segment.pack(&mut bytes);
            }
            let tracks = buffer(d, "Resident motion tracks", &bytes, input);
            let program = shader(d, "Resident world motion", include_str!("../motion.wgsl"));
            let kernel = Compute::new(
                d,
                &program,
                if catalog.segments.is_empty() {
                    "sample_root_motion"
                } else {
                    "sample_root_segments"
                },
                &[&[(0, &uniforms), (1, &rest), (2, &tracks), (3, &actors)]],
            );
            Some(MotionPass {
                rest,
                tracks,
                kernel,
            })
        };
        let poses = alloc("Visible skeletal poses", pose_bytes, storage);
        let groups = catalog.ranges.len() as u32;
        let visible = alloc("Crowd indices", (n + 1) * 4 * u64::from(groups), storage);
        let mut bytes = Vec::new();
        for (i, &range) in catalog.ranges.iter().enumerate() {
            let mut initial = range;
            if let Some(shared) = &arena {
                initial[0] += shared.root() as u32;
            }
            if catalog.stream.is_some() && i + 1 < range[3] as usize {
                initial[1] = 0;
            }
            words(&mut bytes, initial);
        }
        let ranges = buffer(
            d,
            "Geometry ranges",
            &bytes,
            if catalog.stream.is_some() {
                input
            } else {
                storage
            },
        );
        let mut data = Vec::with_capacity(catalog.vertices * 112);
        for (i, vertices) in catalog.geometry(b).enumerate() {
            let level = if catalog.stream.is_some() {
                catalog.ranges[catalog.roots[i] as usize][3] as usize - 1
            } else {
                i
            };
            paging::pack(&mut data, level, vertices);
        }
        let mesh = if let Some(shared) = &arena {
            let mesh = shared.buffer();
            q.write_buffer(&mesh, shared.root() as u64 * 112, &data);
            mesh
        } else if let Some(source) = &catalog.stream {
            let buffer = alloc(
                "Pinned roots and virtual geometry pages",
                ((catalog.vertices + source.vertex_capacity()) * 112) as u64,
                input,
            );
            q.write_buffer(&buffer, 0, &data);
            buffer
        } else if catalog.cloth.is_some() {
            buffer(d, "Deformable cloth triangles", &data, Use::STORAGE)
        } else {
            lease.geometry(d, data)?
        };
        let clips = buffer(d, "Raw animation curves", &keys, storage);
        let rig = (!nodes.is_empty()).then(|| buffer(d, "Skin hierarchy", &nodes, storage));
        let indirect = alloc(
            "Scene draw table",
            u64::from(groups * 3 + 1) * 16,
            input | Use::INDIRECT | Use::COPY_SRC,
        );
        let animation = shader(d, "Crowd", include_str!("../pose.wgsl"));
        let flags = alloc("Visibility, LOD and voxel flags", n * 4, storage);
        let pose_map = alloc(
            "Pose counters, hash slots and owners",
            8 + 8 * n + if queue_poses(b, catalog) { 4 * n } else { 0 },
            input | Use::COPY_SRC,
        );
        let mut paging = catalog
            .stream
            .clone()
            .map(|source| paging::Residency::new(d, source, catalog, arena));
        let (entry, feedback) = match paging.as_ref().filter(|p| !p.clustered()) {
            Some(stream) => ("classify_streamed", (11, &stream.demand)),
            None => ("classify", (10, &pose_map)),
        };
        let classify = Compute::new(
            d,
            &animation,
            entry,
            &[&[
                (0, &uniforms),
                (1, &actors),
                (8, &flags),
                (9, &ranges),
                feedback,
            ]],
        );
        // Longer actor lists otherwise serialize hundreds of flag reads
        // per lane. Keep support for adapters with smaller compute limits.
        let rows = if limits.max_compute_invocations_per_workgroup >= 256
            && limits.max_compute_workgroup_size_x >= 256
            && limits.max_compute_workgroup_storage_size >= 1024
        {
            visibility::Program::Rows256
        } else {
            visibility::Program::Rows64
        };
        let bins = shader(d, "Stable draw bins", rows.source());
        let scratch_bytes = catalog.visibility_scratch(b.capacity);
        let masks =
            (scratch_bytes > 0).then(|| alloc("World visibility scratch", scratch_bytes, storage));
        let parallel_bins = masks
            .as_ref()
            .filter(|_| b.capacity >= PARALLEL_ROWS)
            .map(|masks| {
                visibility::Chain::build(
                    d,
                    &bins,
                    rows,
                    &[
                        (0, &uniforms),
                        (1, &flags),
                        (2, &ranges),
                        (3, &visible),
                        (4, &indirect),
                        (5, masks),
                    ],
                    groups,
                )
            })
            .transpose()?;
        let compact = Compute::new(
            d,
            &bins,
            "compact",
            &[&[
                (0, &uniforms),
                (1, &flags),
                (2, &ranges),
                (3, &visible),
                (4, &indirect),
            ]],
        );
        let pose_jobs = queue_poses(b, catalog).then(|| {
            let elect = Compute::new(
                d,
                &animation,
                "elect_poses",
                &[&[(0, &uniforms), (1, &actors), (8, &flags), (10, &pose_map)]],
            );
            let indirect = buffer(
                d,
                "Pose dispatch",
                &[0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0],
                Use::INDIRECT | Use::COPY_DST,
            );
            (elect, indirect)
        });
        let queued = pose_jobs.is_some();
        let (pose, assemble) = if let Some(bones) = &rig {
            if (b.capacity * b.skin.joints()).div_ceil(64)
                > limits.max_compute_workgroups_per_dimension
            {
                return Err("raw animation exceeds fixed dispatch limit, split the batch".into());
            }
            let local = alloc("GPU local joint transforms", local_bytes, storage);
            let sample = Compute::new(
                d,
                &animation,
                if queued { "sample_rigs" } else { "animate_rig" },
                &[&[
                    (0, &uniforms),
                    (1, &actors),
                    (2, &clips),
                    (8, &flags),
                    (10, &pose_map),
                    (6, bones),
                    (7, &local),
                ]],
            );
            let mut bindings = vec![
                (0, &uniforms),
                (3, &poses),
                (10, &pose_map),
                (6, bones),
                (7, &local),
            ];
            if !queued {
                bindings.push((8, &flags));
            }
            let propagate = Compute::new(
                d,
                &animation,
                if queued { "assemble_rigs" } else { "assemble" },
                &[&bindings],
            );
            (sample, Some(propagate))
        } else {
            let sample = Compute::new(
                d,
                &animation,
                if queued { "sample_poses" } else { "animate" },
                &[&[
                    (0, &uniforms),
                    (1, &actors),
                    (2, &clips),
                    (3, &poses),
                    (8, &flags),
                    (10, &pose_map),
                ]],
            );
            (sample, None)
        };
        let meshlets = if catalog.scene.meshlets {
            Some(meshlet::Meshlets::new(
                d,
                q.get_timestamp_period(),
                catalog,
                b.capacity,
                meshlet::Inputs {
                    masks: masks.as_ref(),
                    uniforms: &uniforms,
                    actors: &actors,
                    mesh: &mesh,
                    poses: &poses,
                    pose_map: &pose_map,
                    visible: &visible,
                    ranges: &ranges,
                },
            )?)
        } else {
            None
        };
        if let Some(stream) = paging.as_mut().filter(|p| p.clustered()) {
            stream.bind_clusters(
                d,
                &uniforms,
                &actors,
                &flags,
                meshlets
                    .as_ref()
                    .ok_or("cluster meshlet resources missing")?,
            );
        }
        let lights = alloc("Point lights", light_bytes, input);
        let solids = alloc("GI blockers and emitters", 128 * 64, input);
        #[cfg(not(xrg_bindings))]
        let [injection, ping, pong] = lease.scratch(d, probes)?;
        #[cfg(xrg_bindings)]
        let [injection, ping, pong] = if shared_probes {
            lease.scratch(d, probes)?
        } else {
            let injection = alloc("Probe injection", probes, storage);
            let [ping, pong] = xrg::scratch(d, b.volume.bounces, &injection)?;
            [injection, ping, pong]
        };
        #[cfg(not(xrg_bindings))]
        let history_usage = storage;
        #[cfg(xrg_bindings)]
        let history_usage = if xrg::capture_path().is_some() {
            storage | Use::COPY_SRC
        } else {
            storage
        };
        let history_usage = if catalog.light_group.is_some() {
            history_usage | Use::COPY_SRC | Use::COPY_DST
        } else {
            history_usage
        };
        let history = alloc("Probe history", cache_bytes, history_usage);
        let voxels = alloc(
            "Shared world occupancy",
            occupancy_bytes,
            input | Use::COPY_SRC,
        );
        let linked = catalog
            .light_group
            .as_ref()
            .map(|_| lighting::Link::new(d, voxels.size()));
        let occupancy = linked.as_ref().map_or(&voxels, |l| &l.combined);
        let damage_mask = alloc(
            "Voxel brick mask",
            if catalog.scene.voxelize {
                damage::WORDS as u64 * 4
            } else {
                16
            },
            Use::UNIFORM | Use::COPY_DST,
        );
        let damage_jobs = alloc(
            "Voxel brick jobs",
            if catalog.scene.voxelize {
                damage::WORDS as u64 * 32 * 4
            } else {
                4
            },
            input,
        );
        let clear_bricks = catalog.scene.voxelize.then(|| {
            Compute::new(
                d,
                &shader(
                    d,
                    "Partial voxel clear",
                    include_str!("../voxel_common.wgsl"),
                ),
                "clear_bricks",
                &[&[
                    (0, &uniforms),
                    (6, &voxels),
                    (7, &indirect),
                    (9, &damage_jobs),
                ]],
            )
        });
        let voxelizer = catalog.scene.voxelize.then(|| {
            let source = concat!(
                include_str!("../geometry.wgsl"),
                "\n",
                include_str!("../voxel_common.wgsl"),
                "\n",
                include_str!("../voxel.wgsl")
            );
            let module = shader(d, "Skinned voxelization", source);
            let selected = alloc("Affected voxel instances", n * 4, storage);
            let mut bytes = Vec::new();
            words(&mut bytes, [catalog.voxel_triangles.div_ceil(64), 0, 1]);
            let grid = buffer(d, "Voxel dispatch", &bytes, input | Use::INDIRECT);
            let select = Compute::new(
                d,
                &module,
                "select_occupants",
                &[&[
                    (0, &uniforms),
                    (1, &actors),
                    (5, &flags),
                    (8, &damage_mask),
                    (10, &selected),
                    (11, &grid),
                ]],
            );
            let bindings = |(which, rows)| {
                [
                    (0, &uniforms),
                    (1, &actors),
                    (2, &mesh),
                    (3, &poses),
                    (14, &pose_map),
                    (4, &ranges),
                    (which, rows),
                    (6, &voxels),
                    (7, &indirect),
                    (8, &damage_mask),
                ]
            };
            let raster = Compute::new(
                d,
                &module,
                "voxelize",
                &[&bindings((5, &flags)), &bindings((5, &selected))],
            );
            let packed = (catalog.voxel_triangles <= 8 && b.capacity >= 64)
                .then(|| Compute::new(d, &module, "voxelize_rows", &[&bindings((5, &flags))]));
            VoxelPipelines {
                packed,
                select,
                raster,
                grid,
            }
        });
        let particles = if let Some(config) = catalog
            .scene
            .particles
            .as_ref()
            .filter(|p| !p.particles.is_empty())
        {
            let mut data = Vec::with_capacity(config.particles.len() * 48);
            for p in &config.particles {
                xyz(&mut data, p.position, p.radius);
                xyz(&mut data, p.velocity, p.lifetime);
                xyz(&mut data, p.color, 0.);
            }
            let seed = buffer(d, "Particle seeds", &data, Use::COPY_SRC);
            let state = alloc("Persistent particles", seed.size(), input);
            let alive = alloc("Live particle IDs", u64::from(catalog.count()) * 4, storage);
            let args = alloc("Indirect particle count", 16, Use::INDIRECT | storage);
            let module = shader(d, "World particles", include_str!("../particle.wgsl"));
            let force_table = buffer(
                d,
                "Particle program",
                &catalog.program.pack(),
                Use::UNIFORM | Use::COPY_DST,
            );
            let step = Compute::new(
                d,
                &module,
                catalog.program.kernel(),
                &[&[
                    (0, &uniforms),
                    (1, &state),
                    (2, &voxels),
                    (3, &solids),
                    (9, &force_table),
                ]],
            );
            let pack = particles::Compaction::new(
                d,
                &module,
                catalog.count(),
                [&uniforms, &state, &alive, &args, &indirect],
            );
            Some(ParticleBuffers {
                force_table,
                program: catalog.program.clone(),
                seed,
                state,
                alive,
                indirect: args,
                step,
                pack,
                module,
                draw: None,
                tick: 0,
                last_tick: config
                    .particles
                    .iter()
                    .map(|p| (f64::from(p.lifetime) * 120.).ceil() as u64)
                    .max()
                    .unwrap_or(0),
            })
        } else {
            None
        };
        let gi = shader(
            d,
            "World irradiance",
            concat!(
                include_str!("../visibility.wgsl"),
                "\n",
                include_str!("../radiance.wgsl")
            ),
        );
        let inject = Compute::new(
            d,
            &gi,
            "inject",
            &[&[
                (0, &uniforms),
                (1, &lights),
                (2, &solids),
                (3, &injection),
                (5, &ping),
                (7, &actors),
                (11, occupancy),
            ]],
        );
        let bounce = Compute::new(
            d,
            &gi,
            "propagate",
            &[
                &[
                    (0, &uniforms),
                    (2, &solids),
                    (3, &injection),
                    (4, &ping),
                    (5, &pong),
                ],
                &[
                    (0, &uniforms),
                    (2, &solids),
                    (3, &injection),
                    (4, &pong),
                    (5, &ping),
                ],
            ],
        );
        let last = if b.volume.bounces.is_multiple_of(2) {
            &ping
        } else {
            &pong
        };
        let accumulate = Compute::new(
            d,
            &gi,
            "accumulate",
            &[&[(0, &uniforms), (3, &injection), (4, last), (6, &history)]],
        );
        #[cfg(xrg_bindings)]
        let xrg_kernels = if linked.is_some() {
            xrg::Kernels::default()
        } else {
            xrg::Kernels::new(
                d,
                b.volume.bounces,
                xrg::Bindings {
                    uniforms: &uniforms,
                    lights: &lights,
                    solids: &solids,
                    injection: &injection,
                    ping: &ping,
                    pong: &pong,
                    actors: &actors,
                    voxels: occupancy,
                    history: &history,
                },
            )?
        };
        let vt = &b.texture;
        let atlas = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("World virtual page cache"),
            size: wgpu::Extent3d {
                width: vt.edge,
                height: vt.edge,
                depth_or_array_layers: lease.slots,
            },
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            sample_count: 1,
            mip_level_count: 1,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        upload(q, &atlas, 0, vt.edge, &vt.root);
        lease.uploaded();
        let view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let data_view = atlas.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let pages = u64::from((vt.side * vt.side * 4 - 1) / 3);
        let table = alloc("Page table", pages * 4, input);
        let slots = alloc("Physical pages", u64::from(lease.slots) * 4, input);
        let demand = alloc(
            "Striped fragment feedback",
            pages * 4 * u64::from(vt.feedback_lanes()),
            input,
        );
        let size = u64::from(vt.uploads_per_frame + 1) * 16;
        let list = alloc("Requested pages", size, storage | Use::COPY_SRC);
        let staging = alloc(
            "Page commands",
            size + u64::from(groups) * 16 + if catalog.scene.meshlets { 72 } else { 24 },
            Use::COPY_DST | Use::MAP_READ,
        );
        let resolve = Compute::new(
            d,
            &shader(d, "Virtual texture feedback", include_str!("../pages.wgsl")),
            "resolve",
            &[&[
                (0, &uniforms),
                (1, &demand),
                (2, &table),
                (3, &slots),
                (4, &list),
                (5, &indirect),
            ]],
        );
        let transfer = Transfer {
            list,
            staging,
            result: None,
            waiting: vec![],
            needed: false,
            stalled: 0,
            measured_depth: false,
        };
        Ok(Self {
            device: d.clone(),
            lease,
            reset_pages: false,
            uniforms,
            actors,
            motion,
            // A batch needs at least 129 slots to form 65 disjoint spans.
            scatter: (n >= 129).then(|| {
                Compute::new(
                    d,
                    &shader(
                        d,
                        "World sparse instance edits",
                        include_str!("../scatter.wgsl"),
                    ),
                    "scatter_actors",
                    &[],
                )
            }),
            cloth: catalog.cloth.map(|grid| cloth::Solver::new(d, grid, &mesh)),
            mesh,
            paging,
            indices: None,
            shadow_indices: None,
            surfaces: buffer(d, "World surface palette", &catalog.palette.bytes(), input),
            layers: None,
            material_ids: buffer(
                d,
                "World triangle materials",
                &catalog.palette.indices(),
                input,
            ),
            poses,
            pose_map,
            visible,
            indirect,
            lights,
            light_grid: None,
            virtual_pages: vt.side > 1,
            solids,
            history,
            atlas,
            view,
            data_view,
            table,
            slots,
            demand,
            transfer,
            meshlets,
            shadow: None,
            caster_index: Default::default(),
            flags,
            ranges,
            picker: None,
            last_hiz: false,
            depth_dirty: false,
            depth_members: 0,
            depth_history: Default::default(),
            casting: false,
            classify,
            pose,
            pose_jobs,
            voxels,
            linked,
            damage_mask,
            damage_jobs,
            clear_bricks,
            voxelizer,
            view_geometry: Default::default(),
            particles,
            groups,
            plans: Default::default(),
            probe_sizes: [injection.size(), ping.size(), pong.size()],
            plan: None,
            viewport: None,
            compact,
            parallel_bins,
            assemble,
            #[cfg(xrg_bindings)]
            xrg_kernels,
            inject,
            bounce,
            accumulate,
            resolve,
            ordered: catalog
                .stream
                .as_ref()
                .and_then(|s| s.color_blocks(b.capacity))
                .filter(|&blocks| vt.side == 1 && triangles::supported(d, blocks))
                .map(|blocks| {
                    (
                        triangles::Pipelines::new(d, true),
                        triangles::Packet::new(d, blocks, true),
                    )
                }),
            use_ordered: false,
            draw_module: {
                let shadow = if catalog.scene.voxelize {
                    include_str!("../visibility.wgsl")
                } else {
                    "fn voxel_shadow(p:vec3f,ray:vec3f,owner:u32)->bool{return false;} fn blocked_receiver(p:vec3f,id:u32)->bool{return false;} fn fast_disk(p:vec3f,ray:vec3f,id:u32)->f32{return -1.;}"
                };
                let atlas_sampling = if vt.side == 1 {
                    include_str!("../resident.wgsl")
                } else {
                    include_str!("../virtual.wgsl")
                };
                let program = format!(
                    "const MULTI_RANGE:bool={};\nconst SHADOW_BINS:u32={}u;\n{}\n{shadow}\n{}\n{atlas_sampling}",
                    groups > 1,
                    catalog.shadow_bins,
                    include_str!("../geometry.wgsl"),
                    include_str!("../draw.wgsl")
                );
                d.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("World draw"),
                    source: crate::rdg::shader_values::source(
                        d,
                        wgpu::ShaderSource::Wgsl(shader_source(&program).into()),
                    ),
                })
            },
            draw: None,
            initialized: false,
            probes_suspended: false,
            time: None,
            camera: None,
        })
    }

    fn ingest(
        &mut self,
        q: &Queue,
        vt: &VirtualTexture,
        load: &mut ReadTile,
        stats: &mut Statistics,
    ) -> Result<bool> {
        let t = &mut self.transfer;
        if let Some(pending) = &t.result {
            match pending.try_recv() {
                Ok(Ok(())) => {
                    let bytes = t
                        .staging
                        .slice(..)
                        .get_mapped_range()
                        .map_err(|e| e.to_string())?;
                    let word =
                        |i: usize| u32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k]));
                    let count = word(0).min(vt.uploads_per_frame);
                    let offset = t.list.size() as usize / 4;
                    stats.occupied_voxels = word(offset);
                    stats.visible = word(offset + 1);
                    stats.coarse_instances = word(offset + 2);
                    stats.live_particles = word(offset + 3);
                    if self.meshlets.is_some() {
                        stats.visible_meshlets = word(offset + 5);
                        stats.tested_meshlets = word(offset + 8);
                        stats.rejected_frustum = word(offset + 9);
                        stats.rejected_hiz = word(offset + 10);
                        if t.measured_depth {
                            self.depth_history
                                .sample(stats.rejected_hiz, stats.visible_meshlets);
                        }
                        stats.submitted_triangles = word(offset + 11);
                        stats.ordered_triangles = word(offset + 14);
                        stats.micro_samples = word(offset + 15);
                        stats.refined_meshlets = word(offset + 12);
                        stats.meshlet_vertex_slots = word(offset + 13);
                        stats.meshlet_unbinned_slots = word(offset + 4) * stats.visible_meshlets;
                    }
                    let end = t.staging.size() as usize / 4;
                    let draws = end - 2 - self.groups as usize * 4;
                    stats.color_triangles = 0;
                    for level in 0..self.groups as usize {
                        let count = word(draws + 4 * level + 1);
                        stats.visible_per_range[level] = count;
                        stats.color_triangles +=
                            u64::from(count) * u64::from(word(draws + 4 * level) / 3);
                    }
                    if self.meshlets.is_some() {
                        stats.color_triangles = u64::from(stats.submitted_triangles);
                    }
                    stats.sampled_poses = word(end - 2);
                    stats.shared_poses = word(end - 1);
                    stats.missing_pages = word(2);
                    stats.feedback_batches += 1;
                    for i in 1..=count as usize {
                        t.waiting.push(Request {
                            page: word(4 * i),
                            slot: word(4 * i + 1),
                            old: word(4 * i + 2),
                            taps: word(4 * i + 3),
                        });
                    }
                    drop(bytes);
                    t.staging.unmap();
                    t.result = None;
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                _ => {
                    t.result = None;
                    return Err("GPU page feedback unavailable".into());
                }
            }
        }
        if std::mem::take(&mut self.reset_pages) {
            t.waiting.clear();
            t.stalled = 0;
            q.write_buffer(&self.table, 0, &vec![0; self.table.size() as usize]);
            q.write_buffer(&self.slots, 0, &vec![0; self.slots.size() as usize]);
            return Ok(true);
        }
        let mut changed = false;
        // The GPU emits the most requested page first. Keep that order
        // across partial budgets and leave pending I/O in place. A slow
        // provider must not block completion of lower-ranked ready pages.
        let mut deferred = false;
        t.waiting.retain(|r| {
            if deferred {
                return true;
            }
            if !self.lease.admit() {
                stats.upload_deferrals += 1;
                deferred = true;
                return true;
            }
            let bytes = match load(Tile::decode(r.page, vt.side)) {
                Ok(None) => return true,
                Ok(Some(bytes)) if bytes.len() == vt.root.len() => bytes,
                failure => {
                    stats.last_error = Some(
                        failure
                            .err()
                            .unwrap_or_else(|| "invalid virtual page length".into()),
                    );
                    stats.failed_tiles += 1;
                    q.write_buffer(&self.table, u64::from(r.page) * 4, &u32::MAX.to_le_bytes());
                    changed = true;
                    return false;
                }
            };
            upload(q, &self.atlas, r.slot, vt.edge, &bytes);
            self.lease.uploaded();
            // A GPU command's mapping is published only after all of its
            // texels have reached the queue. The old page remains valid while waiting.
            if r.old != 0 {
                q.write_buffer(&self.table, u64::from(r.old) * 4, &0u32.to_le_bytes());
            }
            q.write_buffer(&self.slots, u64::from(r.slot) * 4, &r.page.to_le_bytes());
            q.write_buffer(&self.table, u64::from(r.page) * 4, &r.slot.to_le_bytes());
            stats.uploads += 1;
            stats.uploaded_taps = stats.uploaded_taps.saturating_add(u64::from(r.taps));
            changed = true;
            false
        });
        if changed || deferred {
            t.stalled = 0;
        }
        Ok(changed)
    }
    pub fn prepare(
        &mut self,
        mut ctx: SceneExtensionPrepare<'_>,
        inputs: Inputs<'_>,
        load: &mut ReadTile,
        stats: &mut Statistics,
    ) -> Result<()> {
        let residency = self.sync_assets(&ctx, &inputs, stats)?;
        let frame = self.plan_frame(&mut ctx, &inputs, residency, stats)?;
        let uploads = self.upload_frame(&mut ctx, &inputs, &frame, load, stats)?;
        // Frame parameters and sparse rest-pose patches are now visible.
        // All downstream passes consume the same sampled actor buffer.
        if let Some(motion) = &self.motion {
            if !self.initialized {
                stats.motion_bytes += u64::from(inputs.batch.capacity) * 64;
            } else if !inputs.changes.segments.is_empty() {
                let mut dirty = inputs.changes.segments.iter().copied().peekable();
                let mut data = Vec::new();
                while let Some(first) = dirty.next() {
                    data.clear();
                    inputs.catalog.segments[first].pack(&mut data);
                    let mut end = first + 1;
                    while dirty.next_if_eq(&end).is_some() {
                        inputs.catalog.segments[end].pack(&mut data);
                        end += 1;
                    }
                    ctx.queue
                        .write_buffer(&motion.tracks, first as u64 * 64, &data);
                    stats.motion_bytes += data.len() as u64;
                }
            }
            if !inputs.frame.actors.is_empty() && (frame.moved || !self.initialized) {
                motion.kernel.dispatch(
                    ctx.encoder,
                    0,
                    [(inputs.frame.actors.len() as u32).div_ceil(64), 1, 1],
                );
                stats.motion_dispatches += 1;
            }
        }
        self.record_compute(&mut ctx, &inputs, &frame, &uploads, stats)?;
        self.finish_frame(ctx, inputs, frame, uploads, stats);
        Ok(())
    }

    /// Publish history and transfer ownership to shared lighting only after
    /// every command that reads this frame's parameter blocks has been encoded.
    fn finish_frame(
        &mut self,
        ctx: SceneExtensionPrepare<'_>,
        mut inputs: Inputs<'_>,
        frame: frame::FramePlan,
        uploads: upload::Uploads,
        stats: &mut Statistics,
    ) {
        let t = &mut self.transfer;
        let Inputs {
            batch: _,
            focus,
            frame: f,
            catalog,
            bindings: _,
            changes,
            ref mut picks,
        } = inputs;
        // Keep feedback for exactly the current view. An idle retained
        // frame must not pin a formerly popular page after a camera cut.
        if t.waiting.is_empty() {
            t.stalled = 0;
        } else {
            t.stalled += 1;
            if t.stalled >= 8 {
                // Unpublished slots still contain their original pages.
                // Replan from fresh visibility even if a provider never responds.
                t.waiting.clear();
                stats.tile_replans += 1;
                t.stalled = 0;
                t.needed = true;
            }
        }
        stats.pending_tiles = t.waiting.len() as u32;

        self.last_hiz = frame.hiz;
        t.needed |= frame.feedback_needed(changes, uploads.tiles_changed);
        if t.needed || t.result.is_some() || !t.waiting.is_empty() {
            ctx.frame.request_redraw();
        }
        if let Some(stream) = &self.paging {
            stats.geometry_loading = stream.pending();
            if stats.geometry_loading {
                ctx.frame.request_redraw();
            }
        }

        if !frame.viewport_depth {
            self.pick(ctx.encoder, f.actors.len() as u32, picks);
        }
        let casting = frame.residency.casting;
        self.time = Some(f.seconds);
        stats.grid_origins = frame.grid_origins;
        stats.voxel_lod = catalog.voxel_lod;
        stats.rigid = catalog.rigid;
        stats.lod_scale = catalog.lod_scale;
        self.casting = casting;
        stats.native_shadow_casters = 0;
        if !casting {
            self.caster_index = Default::default();
            self.shadow = None;
        } else if let Some(mut shadow) = self.prepare_shadows(
            &inputs,
            stats,
            frame.moved || changes.material_layout || frame.work.classify && catalog.coarse_hz != 0,
            frame.residency.changed,
        ) {
            if catalog.virtual_shadows {
                shadow.focus = focus.or_else(|| {
                    Some(std::array::from_fn(|axis| {
                        shadow.bounds[0][axis] * 0.5 + shadow.bounds[1][axis] * 0.5
                    }))
                });
                stats.virtual_shadow_draws = shadow.fine_draws.get();
                stats.receiver_shadow_pages = shadow.receiver_pages.get();
            }
            stats.native_shadow_casters = shadow.count;
            ctx.world_casters.push(shadow);
        }

        if let Some(link) = &mut self.linked {
            link.stage(
                uploads.parameters,
                frame.work.levels != 0,
                frame.work.voxels,
                frame.shifted,
                frame.refresh_cache,
            );
        }
        self.probes_suspended = !ctx.voxel_gi && self.linked.is_none();
        self.initialized = true;
        self.viewport = Some(ctx.frame.size);
        self.camera = Some(frame.camera);
    }
    pub fn draw(
        &mut self,
        ctx: WorldColor<'_, '_>,
        weighted: bool,
        single_sided: bool,
    ) -> Result<()> {
        let key = Key {
            ordered: self.use_ordered,
            single_sided,
            color: ctx.color_formats.to_vec(),
            depth: ctx.depth_format,
            samples: ctx.sample_count,
            reverse: ctx.frame.camera.depth_clear() != 1.,
        };
        if self.draw.as_ref().is_none_or(|d| d.key != key) {
            let pipeline = opaque_pipeline(
                ctx.device,
                &self.draw_module,
                &key,
                if self.use_ordered {
                    "ordered_vertex"
                } else if self.meshlets.is_some() {
                    "cluster_vertex"
                } else {
                    "vertex"
                },
                match (self.layers.is_some(), weighted) {
                    (true, true) => "layered_weighted_fragment",
                    (true, false) => "layered_fragment",
                    (false, true) => "weighted_fragment",
                    (false, false) => "fragment",
                },
            );
            let mut entries = vec![];
            for (binding, b) in [
                (0, &self.uniforms),
                (1, &self.actors),
                (2, &self.mesh),
                (3, &self.poses),
                (14, &self.pose_map),
                (15, &self.surfaces),
                (16, &self.material_ids),
                (8, &self.history),
                (9, &self.lights),
                (10, &self.solids),
            ] {
                entries.push(wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                });
            }
            if self.virtual_pages {
                for (binding, data) in [(5, &self.table), (6, &self.demand)] {
                    entries.push(wgpu::BindGroupEntry {
                        binding,
                        resource: data.as_entire_binding(),
                    });
                }
            }
            if let Some(layers) = &self.layers {
                entries.push(wgpu::BindGroupEntry {
                    binding: 18,
                    resource: wgpu::BindingResource::TextureView(&self.data_view),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 17,
                    resource: layers.as_entire_binding(),
                });
            }
            if let Some(p) = &self.meshlets {
                entries.push(wgpu::BindGroupEntry {
                    binding: 12,
                    resource: p.clusters.as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 13,
                    resource: self
                        .ordered
                        .as_ref()
                        .filter(|_| self.use_ordered)
                        .and_then(|(_, p)| p.samples.as_ref())
                        .unwrap_or(&p.order)
                        .as_entire_binding(),
                });
            } else {
                entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.visible.as_entire_binding(),
                });
            }
            if self.voxelizer.is_some() {
                entries.push(wgpu::BindGroupEntry {
                    binding: 11,
                    resource: self
                        .linked
                        .as_ref()
                        .map_or(&self.voxels, |l| &l.combined)
                        .as_entire_binding(),
                });
            }
            entries.push(wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&self.view),
            });
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("World shading"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            self.draw = Some(Draw {
                key: key.clone(),
                pipeline,
                group,
            });
        }
        let plan = self
            .plan
            .and_then(|k| self.plans.get(&k))
            .ok_or("world frame has no render plan")?;
        for &command in &plan.raster {
            match command {
                Opaque => {
                    let draw = self.draw.as_ref().ok_or("missing world pipeline")?;
                    ctx.pass.set_pipeline(&draw.pipeline);
                    ctx.pass.set_bind_group(0, &draw.group, &[]);
                    if self.use_ordered
                        && let Some((_, packet)) = &self.ordered
                    {
                        ctx.pass
                            .set_index_buffer(packet.elements.slice(..), wgpu::IndexFormat::Uint32);
                        ctx.pass.indirect(&packet.args, 0, true);
                    } else if let Some(meshlets) = &self.meshlets {
                        DrawTable::MESHLETS.draw(ctx.pass, &meshlets.args, self.groups, false);
                    } else {
                        if let Some(indices) = &self.indices {
                            ctx.pass.set_index_buffer(
                                indices.buffer.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                        }
                        let indexed = self.indices.is_some();
                        DrawTable::actors(self.groups, indexed).draw(
                            ctx.pass,
                            &self.indirect,
                            self.groups,
                            indexed,
                        );
                    }
                }
                ParticleDraw => {
                    let p = self.particles.as_mut().ok_or("missing particle buffers")?;
                    if p.draw.as_ref().is_none_or(|d| d.key != key) {
                        let pipeline = opaque_pipeline(
                            ctx.device,
                            p.module.graphics(ctx.device),
                            &key,
                            "particle_vertex",
                            "particle_fragment",
                        );
                        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("Particle rendering"),
                            layout: &pipeline.get_bind_group_layout(0),
                            entries: &[(0, &self.uniforms), (7, &p.state), (8, &p.alive)].map(
                                |(binding, b)| wgpu::BindGroupEntry {
                                    binding,
                                    resource: b.as_entire_binding(),
                                },
                            ),
                        });
                        p.draw = Some(Draw {
                            pipeline,
                            group,
                            key: key.clone(),
                        });
                    }
                    let draw = p.draw.as_ref().ok_or("particle draw not ready")?;
                    ctx.pass.set_pipeline(&draw.pipeline);
                    ctx.pass.set_bind_group(0, &draw.group, &[]);
                    ctx.pass.indirect(&p.indirect, 0, false);
                }
                _ => return Err("unexpected compute command in scene color pass".into()),
            }
        }
        Ok(())
    }
}
fn opaque_pipeline(
    device: &Device,
    module: &wgpu::ShaderModule,
    key: &Key,
    vertex: &str,
    fragment: &str,
) -> wgpu::RenderPipeline {
    let weighted = fragment.ends_with("weighted_fragment");
    let targets = key
        .color
        .iter()
        .enumerate()
        .map(|(i, &format)| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: if i == 0 {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::empty()
                },
            })
        })
        .collect::<Vec<_>>();
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("GPU world indirect"),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: (key.single_sided && vertex != "particle_vertex")
                .then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: key.depth,
            depth_write_enabled: Some(!weighted),
            depth_compare: Some(if key.reverse {
                wgpu::CompareFunction::GreaterEqual
            } else {
                wgpu::CompareFunction::LessEqual
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: key.samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            targets: if weighted {
                &crate::scene3d::pipeline::WEIGHTED_TARGETS
            } else {
                &targets
            },
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
