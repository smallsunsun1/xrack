use super::graph::{Plan, Work};
use super::*;
use crate::scene3d::render_world::draws::DrawTable;
use crate::scene3d::render_world::triangles;
use xrack_painter::renderer::programs::DevicePrograms as _;
pub(super) mod cloth;
mod index;
pub(crate) mod lighting;
pub(crate) mod meshlet;
mod paging;
mod particles;
pub(crate) mod pick;
pub mod resolve;
pub(crate) mod shadow;
mod view;
#[cfg(xrg_experiment)]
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
    module: wgpu::ShaderModule,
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
fn shader(device: &Device, label: &str, body: &str) -> wgpu::ShaderModule {
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(
            format!("{}\n{}", include_str!("../shared.wgsl"), body).into(),
        ),
    })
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

struct Compute {
    pipeline: wgpu::ComputePipeline,
    groups: Vec<wgpu::BindGroup>,
    label: &'static str,
}
impl Compute {
    fn pipeline(
        device: &Device,
        module: &wgpu::ShaderModule,
        label: &'static str,
    ) -> wgpu::ComputePipeline {
        device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: None,
            module,
            entry_point: Some(label),
            compilation_options: Default::default(),
            cache: None,
        })
    }
    fn new(
        device: &Device,
        module: &wgpu::ShaderModule,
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
    voxels: Buffer,
    linked: Option<lighting::Link>,
    damage_mask: Buffer,
    damage_jobs: Buffer,
    clear_bricks: Option<Compute>,
    view_geometry: view::ViewGeometryCache,
    voxelizer: Option<VoxelPipelines>,
    particles: Option<ParticleBuffers>,
    plans: BTreeMap<Work, Plan>,
    plan: Option<Work>,
    groups: u32,
    viewport: Option<[u32; 2]>,
    compact: Compute,
    assemble: Option<Compute>,
    #[cfg(xrg_experiment)]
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
        let pose_bytes = if catalog.rigid {
            64
        } else {
            n * u64::from(b.skin.joints()) * 64
        };
        let light_bytes = 128 * 32 + LIGHT_GRID_BYTES + catalog.shadow_storage(probes);
        if [
            pose_bytes,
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
        #[cfg(not(xrg_experiment))]
        let fixed = fixed - 3 * probes;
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
            8 + 8 * n,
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
        let lanes = if limits.max_compute_invocations_per_workgroup >= 256
            && limits.max_compute_workgroup_size_x >= 256
            && limits.max_compute_workgroup_storage_size >= 1024
        {
            256
        } else {
            64
        };
        let compact_source = format!("const LANES={lanes}u;\n{}", include_str!("../compact.wgsl"));
        let compact = Compute::new(
            d,
            &shader(d, "Stable draw bins", &compact_source),
            "compact",
            &[&[
                (0, &uniforms),
                (1, &flags),
                (2, &ranges),
                (3, &visible),
                (4, &indirect),
            ]],
        );
        let (pose, assemble) = if let Some(bones) = &rig {
            if (b.capacity * b.skin.joints()).div_ceil(64)
                > limits.max_compute_workgroups_per_dimension
            {
                return Err("raw animation exceeds fixed dispatch limit, split the batch".into());
            }
            let local = alloc("GPU local joint transforms", pose_bytes, storage);
            let sample = Compute::new(
                d,
                &animation,
                "animate_rig",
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
            let propagate = Compute::new(
                d,
                &animation,
                "assemble",
                &[&[
                    (0, &uniforms),
                    (3, &poses),
                    (8, &flags),
                    (10, &pose_map),
                    (6, bones),
                    (7, &local),
                ]],
            );
            (sample, Some(propagate))
        } else {
            let sample = Compute::new(
                d,
                &animation,
                "animate",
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
        #[cfg(not(xrg_experiment))]
        let [injection, ping, pong] = lease.scratch(d, probes)?;
        #[cfg(xrg_experiment)]
        let injection = alloc("Probe injection", probes, storage);
        #[cfg(xrg_experiment)]
        let [ping, pong] = xrg::scratch(d, b.volume.bounces, &injection)?;
        #[cfg(not(xrg_experiment))]
        let history_usage = storage;
        #[cfg(xrg_experiment)]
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
        #[cfg(xrg_experiment)]
        let xrg_kernels = xrg::Kernels::new(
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
        )?;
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
            plan: None,
            viewport: None,
            compact,
            assemble,
            #[cfg(xrg_experiment)]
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
                shader(d, "World draw", &program)
            },
            draw: None,
            initialized: false,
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
        ctx: SceneExtensionPrepare<'_>,
        inputs: Inputs<'_>,
        load: &mut ReadTile,
        stats: &mut Statistics,
    ) -> Result<()> {
        let q = ctx.queue;

        let camera = ctx.frame.camera.clip_rows();
        let Inputs {
            batch: b,
            focus,
            frame: f,
            catalog,
            bindings,
            changes,
            picks,
        } = inputs;
        let first = !self.initialized;
        if !first
            && (changes.layers
                || changes.material_layout
                || changes.material_span.is_some()
                || (catalog.native_shadows && !self.casting))
        {
            let reserved = WorldReservation::calculate(b, catalog).buffer_bytes;
            #[cfg(not(xrg_experiment))]
            let reserved =
                reserved - b.volume.size.into_iter().map(u64::from).product::<u64>() * 48;
            // Palette storage grows in place. Retain the maximum charge
            // while the backing buffers outlive a shortened material list.
            let shared = if catalog.arena.is_some() {
                (catalog.vertices
                    + catalog
                        .stream
                        .as_ref()
                        .map_or(0, GeometryStream::vertex_capacity)) as u64
                    * 112
            } else {
                0
            };
            self.lease.grow_batch(reserved - shared)?;
        }
        if first || changes.layers {
            self.draw = None;
            self.layers = (!catalog.palette.layers.is_empty()).then(|| {
                let bytes = catalog.palette.layer_bytes();
                stats.layer_bytes += bytes.len() as u64;
                buffer(&self.device, "PBR layer palette", &bytes, Use::STORAGE)
            });
        }
        if first || changes.material_layout {
            self.indices = index::Indices::build(&self.device, b, catalog);
            stats.indexed_vertices = self.indices.as_ref().map_or(0, |i| i.unique);
            stats.index_bytes = self.indices.as_ref().map_or(0, |i| i.buffer.size());
        }
        if first {
            if !catalog.palette.surfaces.is_empty() {
                stats.material_uploads += 1;
                stats.material_bytes += (1 + catalog.palette.surfaces.len() as u64) * 48;
            }
            stats.material_index_uploads += u64::from(!catalog.palette.triangles.is_empty());
        } else {
            let mut patch = |buf: &mut Buffer, offset: u64, data: Vec<u8>| {
                if offset + data.len() as u64 > buf.size() {
                    // Only replacing the entire table can increase capacity.
                    debug_assert_eq!(offset, 0);
                    *buf = buffer(
                        ctx.device,
                        "Expanded world material data",
                        &data,
                        Use::STORAGE | Use::COPY_DST,
                    );
                    self.draw = None;
                } else {
                    q.write_buffer(buf, offset, &data);
                }
            };
            if let Some(span) = changes.material_span.clone() {
                stats.material_uploads += 1;
                stats.material_bytes += span.len() as u64 * 48;
                patch(
                    &mut self.surfaces,
                    span.start as u64 * 48,
                    catalog.palette.encode(span),
                );
            }
            if changes.material_layout {
                stats.material_index_uploads += 1;
                patch(&mut self.material_ids, 0, catalog.palette.indices());
            }
        }
        let casting = ctx.native_shadows && catalog.native_shadows && catalog.opacity == 1.;
        if casting && (!self.casting || first || changes.material_layout) {
            self.shadow_indices =
                index::Indices::shadows(&self.device, b, catalog, self.indices.as_ref());
            stats.shadow_vertices = self.shadow_indices.as_ref().map_or(0, |i| i.unique);
            stats.shadow_index_bytes = self.shadow_indices.as_ref().map_or(0, |i| i.buffer.size());
        } else if !catalog.native_shadows {
            self.shadow_indices = None;
            stats.shadow_vertices = 0;
            stats.shadow_index_bytes = 0;
        }
        let residency_changed = if let Some(stream) = self.paging.as_mut() {
            if self.reset_pages {
                stream.retry();
            }
            stream.update(q, catalog, b, &self.mesh, &self.ranges, stats)?
        } else {
            false
        };
        let changed = first || changes.geometry || casting != self.casting;
        let moved = changed
            || ((changes.animated > 0 || catalog.response.windy()) && self.time != Some(f.seconds));
        let levels = catalog.scene.light_levels;
        let grid_origins = scene::grids(
            b.volume,
            focus.or_else(|| {
                catalog
                    .scene
                    .follow_camera
                    .then(|| ctx.frame.camera.eye_position())
            }),
        );
        let mut shifted = 0u8;
        for (i, &grid) in grid_origins.iter().take(levels as usize).enumerate() {
            if !finite(grid) {
                return Err("invalid grid origin".into());
            }
            if first || grid != stats.grid_origins[i] {
                shifted |= 1 << i;
            }
        }
        let classify = changed
            || residency_changed
            || shifted != 0
            || self.camera != Some(camera)
            || self.viewport != Some(ctx.frame.size);
        let mut damage = changes.damage.clone();
        if catalog.scene.voxelize && catalog.scene.include_view {
            self.view_geometry.prepare(
                &ctx,
                &self.uniforms,
                &self.voxels,
                (&self.indirect, &self.damage_mask),
                &mut damage,
                stats,
                &mut self.lease,
            )?;
        }
        let eligible = !catalog.scene.occluders.is_empty() && ctx.single_sample;
        let adaptive_hiz = catalog.cluster_occlusion == ClusterOcclusion::Adaptive;
        let viewport_depth = eligible
            && catalog.cluster_occlusion == ClusterOcclusion::Viewport
            && ctx.frame.size != [1, 1];
        let hiz = eligible
            && (!adaptive_hiz
                || if moved || classify {
                    self.depth_history.schedule(stats.draws, &self.lease)
                } else {
                    self.last_hiz
                });
        let reverse = ctx.frame.camera.depth_clear() != 1.;
        if let Some(pass) = &mut self.meshlets {
            // Keep shared scratch hot between probes. Its contents are
            // overwritten before the next batch consumes them.
            pass.resize(
                &self.device,
                ctx.frame.size,
                reverse,
                eligible,
                &mut self.lease,
            )?;
        }
        let ordered = self.ordered.is_some()
            && ctx.single_sample
            && !catalog.single_sided
            && catalog.opacity == 1.
            && self.layers.is_none()
            && ctx.frame.size.iter().all(|&v| v <= 65535);
        let retest = self.meshlets.is_some()
            && (moved || classify || self.last_hiz != hiz || ordered != self.use_ordered);
        self.use_ordered = ordered;
        self.depth_dirty = retest;
        let enc = ctx.encoder;
        if let (Some(panel), Some(step)) = (&self.cloth, &changes.cloth) {
            panel.step(enc, q, step);
            stats.cloth_steps += 1;
        }
        let all = (1u8 << levels) - 1;
        let repair = if catalog.scene.voxelize {
            if self.time != Some(f.seconds) {
                damage.animate(b, f, bindings, changes.animated_voxels);
            }
            damage.plan(b.volume, &grid_origins, levels, shifted)
        } else {
            damage::Repair::default()
        };
        let voxel_levels = repair.layers;
        let voxels = voxel_levels != 0;
        // A changed list may enter the grid path even when every edited
        // light is outside the probe volume (e.g. crossing 8 -> 9 lights).
        let refresh_cache = catalog.shadow_acceleration()
            && (first || changes.light_bounds || changes.disk_radius || shifted != 0);
        let mut dirty_levels = if first || changes.integrate || refresh_cache {
            all
        } else {
            shifted | voxel_levels
        };
        let mut regions = [scene::ProbeRegion {
            low: [0; 3],
            high: b.volume.size,
        }; 4];
        if let Some(area) = changes.footprint {
            for i in 0..usize::from(levels) {
                if dirty_levels & (1 << i) == 0 {
                    regions[i] = area.region(b.volume, grid_origins[i]);
                    if regions[i].cells() != 0 {
                        dirty_levels |= 1 << i;
                    }
                }
            }
        }
        let light = dirty_levels != 0;
        if self.linked.is_some() {
            // Other occupants may invalidate any probe, even on a static local frame.
            regions.fill(scene::ProbeRegion {
                low: [0; 3],
                high: b.volume.size,
            });
        }
        let clock = (f64::from(f.seconds).max(0.) * 120.).round() as u64;
        let target_tick = self
            .particles
            .as_ref()
            .map_or(0, |p| clock.min(p.last_tick));
        let expired = self
            .particles
            .as_ref()
            .is_some_and(|p| target_tick == p.last_tick);
        let current = self.particles.as_ref().map_or(0, |p| p.tick);
        let rewind = first || target_tick < current;
        let tick = if rewind { 0 } else { current };
        let steps = if expired {
            0
        } else {
            (target_tick - tick).min(16)
        };
        let simulate = self.particles.is_some() && (rewind || current != target_tick);
        let grid_enabled = catalog.use_light_grid(&f.lights);
        let work = Work {
            light_grid: grid_enabled && (changes.light_bounds || first),
            // Reconstruct the unoccluded cut even for a static member. A
            // moving or removed peer may have hidden it on the last frame.
            meshlets: retest || viewport_depth,
            hiz: hiz && retest && !viewport_depth,
            classify,
            pose: !catalog.rigid && (moved || classify),
            rig: self.assemble.is_some(),
            view: self.view_geometry.present(),
            voxels,
            bounces: if light && self.linked.is_none() {
                b.volume.bounces
            } else {
                0
            },
            levels: dirty_levels,
            particles: self.particles.is_some(),
            simulate,
            feedback: false,
        };
        let vt = &b.texture;
        let v = b.volume;
        let uploaded = self.ingest(q, vt, load, stats)?;
        let mut data = Vec::new();
        for row in camera {
            floats(&mut data, row);
        }
        words(
            &mut data,
            [
                f.actors.len() as u32,
                b.skin.joints(),
                f.lights.len() as u32,
                f.solids.len() as u32,
            ],
        );
        words(
            &mut data,
            [
                vt.edge,
                vt.side,
                self.lease.slots,
                vt.uploads_per_frame.min(self.lease.slots - 1),
            ],
        );
        floats(&mut data, grid_origins[0]);
        words(&mut data, v.size);
        words(&mut data, [(vt.side * vt.side * 4 - 1) / 3]);
        floats(
            &mut data,
            [
                f.seconds,
                if shifted & 1 != 0 { 0. } else { f.history },
                v.reflectance,
                f.indirect_gain,
            ],
        );
        xyz(&mut data, f.ambient, catalog.opacity);
        words(
            &mut data,
            [
                b.capacity,
                self.groups,
                u32::from(catalog.scene.voxelize),
                catalog.count(),
            ],
        );
        floats(
            &mut data,
            [
                ctx.frame.size[1] as f32 * 0.5 * catalog.lod_scale,
                catalog.scene.hysteresis,
                forces::STEP_SECONDS,
                steps as f32,
            ],
        );
        words(
            &mut data,
            [
                ctx.frame.size[0],
                ctx.frame.size[1],
                u32::from(reverse),
                u32::from(hiz),
            ],
        );
        words(
            &mut data,
            [
                self.meshlets.as_ref().map_or(0, |p| p.stride),
                vt.feedback_lanes(),
                catalog.coarse_hz,
                u32::from(!catalog.palette.triangles.is_empty())
                    | (u32::from(casting) << 1)
                    | (u32::from(catalog.single_sided) << 2)
                    | (u32::from(grid_enabled) << 3)
                    | (u32::from(catalog.rigid) << 4)
                    | (u32::from(catalog.cache_shadows && grid_enabled) << 5)
                    | (u32::from(self.paging.as_ref().is_some_and(|p| p.clustered())) << 6)
                    | (u32::from(catalog.uniform_stream_material) << 7)
                    | (u32::from(catalog.voxel_lod) << 8),
            ],
        );
        let max_radius = f.lights.iter().map(|l| l.radius).fold(0., f32::max);
        if let Some(p) = &catalog.scene.particles {
            xyz(&mut data, p.gravity, p.drag);
            floats(
                &mut data,
                [
                    p.restitution,
                    if expired { 1. } else { 0. },
                    f32::from(catalog.shadow_lod),
                    max_radius,
                ],
            );
        } else {
            floats(&mut data, [0.; 6]);
            floats(&mut data, [f32::from(catalog.shadow_lod), max_radius]);
        }
        const PARAMS: usize = lighting::PARAMS;
        let cell_count = v.size.iter().product::<u32>();
        let [x, y, z] = damage::edges(v.size).map(u32::ilog2);
        let brick_shift = (x << 12) | (y << 14) | (z << 16);
        words(
            &mut data,
            [
                levels.into(),
                0,
                cell_count,
                u32::from(voxel_levels) | (u32::from(repair.partial) << 8) | brick_shift,
            ],
        );
        for origin in grid_origins {
            floats(&mut data, origin);
        }
        let lens = ctx.frame.camera;
        let viewer = lens.custom_world_viewer().unwrap_or_else(|| {
            if lens.is_orthographic() {
                let [x, y, z, _] = lens.depth_row();
                [x, y, z, 0.]
            } else {
                let [x, y, z] = lens.eye_position();
                [x, y, z, 1.]
            }
        });
        let scale = crate::scene3d::transparency_weight_scale(&lens);
        let depth = lens.depth_row().map(|x| x * scale);
        let response = catalog.response;
        let [x, z] = response.wind_xz;
        xyz(&mut data, changes.actor_offset, x.hypot(z));
        floats(&mut data, [x, z, response.bend_height, response.wind_hz]);
        floats(
            &mut data,
            [
                response.transmission,
                response.sheen,
                response.light_radius,
                response.indirect_response,
            ],
        );
        words(&mut data, regions[0].words(v));
        floats(&mut data, viewer);
        floats(&mut data, depth);
        debug_assert_eq!(data.len(), PARAMS);
        // One upload, with immutable per-level blocks. Command-ordered copies
        // let all levels share the compute bindings and scratch buffers.
        for (level, origin) in grid_origins
            .iter()
            .take(levels as usize)
            .enumerate()
            .skip(1)
        {
            let base = data.len();
            data.extend_from_within(0..PARAMS - 64);
            words(&mut data, regions[level].words(v));
            floats(&mut data, viewer);
            floats(&mut data, depth);
            for (i, n) in origin.iter().enumerate() {
                data[base + 96 + i * 4..base + 100 + i * 4].copy_from_slice(&n.to_le_bytes());
            }
            let mix = if shifted & (1 << level) != 0 {
                0.
            } else {
                f.history
            };
            data[base + 132..base + 136].copy_from_slice(&mix.to_le_bytes());
            data[base + 260..base + 264].copy_from_slice(&(level as u32).to_le_bytes());
        }
        let parameters = buffer(&self.device, "World frame upload", &data, Use::COPY_SRC);
        let select_grid = |enc: &mut wgpu::CommandEncoder, i: u8| {
            enc.copy_buffer_to_buffer(
                &parameters,
                u64::from(i) * PARAMS as u64,
                &self.uniforms,
                0,
                PARAMS as u64,
            );
        };
        select_grid(enc, 0);
        let len = f.actors.len();
        let entire = 0..len;
        let dirty = if first {
            std::slice::from_ref(&entire)
        } else {
            changes.actors.as_slice()
        };
        let pack = |data: &mut Vec<u8>, idx: usize| {
            let a = &f.actors[idx];
            let binding = bindings[idx];
            let storage = std::array::from_fn(|i| a.position[i] - changes.actor_offset[i]);
            xyz(data, storage, a.scale);
            floats(data, a.orientation);
            floats(data, [a.first as f32, a.samples as f32, a.fps, a.phase]);
            let group = (catalog.roots[binding.mesh as usize] + 1) as f32;
            xyz(
                data,
                binding.emission,
                if binding.voxelize && catalog.opacity == 1. {
                    group
                } else {
                    -group
                },
            );
            xyz(data, a.tint, a.radius);
        };
        if !first && !changes.fragmented.is_empty() {
            let pipeline = self
                .scatter
                .as_ref()
                .ok_or("missing sparse instance pipeline")?;
            // Each dispatch uploads a bounded immutable buffer. Reusing one
            // queue-written staging area would overwrite earlier dispatches.
            let scatter = |bytes: &[u8], enc: &mut wgpu::CommandEncoder, stats: &mut Statistics| {
                let rows = (bytes.len() / 84) as u32;
                let updates = buffer(&self.device, "Sparse instance updates", bytes, Use::STORAGE);
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("World scatter"),
                    layout: &pipeline.pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: updates.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.actors.as_entire_binding(),
                        },
                    ],
                });
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    enc,
                    &wgpu::ComputePassDescriptor {
                        label: Some(pipeline.label),
                        timestamp_writes: None,
                    },
                );
                pass.set_pipeline(&pipeline.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(rows.div_ceil(64), 1, 1);
                stats.actor_uploads += 1;
                stats.actor_bytes += u64::from(rows) * 80;
                stats.actor_index_bytes += u64::from(rows) * 4;
            };
            data.clear();
            let chunk = ((self.device.limits().max_storage_buffer_binding_size / 84) as usize)
                .clamp(1, 4096);
            for (word, &bits) in changes.fragmented.iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    let idx = word * 64 + bits.trailing_zeros() as usize;
                    if idx >= len {
                        break;
                    }
                    bits &= bits - 1;
                    words(&mut data, [idx as u32]);
                    pack(&mut data, idx);
                    if data.len() == chunk * 84 {
                        scatter(&data, enc, stats);
                        data.clear();
                    }
                }
            }
            if !data.is_empty() {
                scatter(&data, enc, stats);
            }
        } else {
            for span in dirty {
                let end = span.end.min(len);
                if span.start >= end {
                    continue;
                }
                data.clear();
                for idx in span.start..end {
                    pack(&mut data, idx);
                }
                q.write_buffer(&self.actors, span.start as u64 * 80, &data);
                stats.actor_uploads += 1;
                stats.actor_bytes += data.len() as u64;
            }
        }
        if changes.lights || first {
            data.clear();
            for l in &f.lights {
                xyz(&mut data, l.position, l.radius);
                xyz(&mut data, l.power, 0.);
            }
            if !data.is_empty() {
                q.write_buffer(&self.lights, 0, &data);
            }
            data.clear();
            for s in &f.solids {
                xyz(&mut data, s.min, 0.);
                xyz(&mut data, s.max, 0.);
                xyz(&mut data, s.albedo, 0.);
                xyz(&mut data, s.emission, 0.);
            }
            if !data.is_empty() {
                q.write_buffer(&self.solids, 0, &data);
            }
        }
        let work = Work {
            feedback: (self.transfer.needed || adaptive_hiz && hiz && retest)
                && self.transfer.result.is_none()
                && self.transfer.waiting.is_empty(),
            ..work
        };
        #[cfg(xrg_experiment)]
        let plan_start = std::time::Instant::now();
        let entry = self.plans.entry(work);
        #[cfg(xrg_experiment)]
        let missed = matches!(&entry, std::collections::btree_map::Entry::Vacant(_));
        let plan = match entry {
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(work.compile()?),
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        };
        #[cfg(xrg_experiment)]
        let plan_ns = plan_start.elapsed().as_nanos();
        self.plan = Some(work);
        stats.passes.clear();
        stats.passes.extend_from_slice(&plan.commands);
        stats.passes.extend_from_slice(&plan.raster);
        let count = f.actors.len() as u32;
        let pose_grid = if self.assemble.is_some() {
            [(count * b.skin.joints()).div_ceil(64), 1, 1]
        } else {
            [count, 1, 1]
        };
        let mut grid = v.size.map(|n| n.div_ceil(4));
        let t = &mut self.transfer;
        let mut level = 0u8;
        #[cfg(xrg_experiment)]
        let encode_start = {
            let start = std::time::Instant::now();
            // Multi-level shadows may depend on occupancy from another layer.
            let invalid = if first || changes.lights || voxel_levels != 0 {
                all
            } else {
                shifted
            };
            self.xrg_kernels
                .begin(f.solids.len(), dirty_levels, invalid, &regions, v);
            start
        };
        for &command in &plan.commands {
            #[cfg(xrg_experiment)]
            if let Some(schedule) = &plan.xrg
                && matches!(command, ProbeGrid(_) | Inject | Bounce(_) | Accumulate)
            {
                if matches!(command, ProbeGrid(i) if u32::from(i) == work.levels.trailing_zeros()) {
                    xrg::encode(
                        schedule,
                        enc,
                        &select_grid,
                        (
                            [&self.inject, &self.bounce, &self.accumulate],
                            &mut self.xrg_kernels,
                        ),
                        &regions,
                        v,
                        stats,
                    )?;
                }
                continue;
            }
            match command {
                BuildLightGrid => {
                    enc.clear_buffer(&self.lights, 128 * 32, Some(LIGHT_GRID_BYTES));
                    let grid = self.light_grid.get_or_insert_with(|| {
                        Compute::new(
                            &self.device,
                            &shader(
                                &self.device,
                                "Point light coverage",
                                concat!(
                                    include_str!("../visibility.wgsl"),
                                    "\n",
                                    include_str!("../light_grid.wgsl")
                                ),
                            ),
                            "build_light_grid",
                            &[&[(0, &self.uniforms), (1, &self.lights)]],
                        )
                    });
                    grid.dispatch(enc, 0, [f.lights.len() as u32, 1, 1]);
                    stats.light_grid_updates += 1;
                }
                Classify => {
                    enc.clear_buffer(&self.pose_map, 0, None);
                    if let Some(stream) = self.paging.as_ref().filter(|p| !p.clustered()) {
                        enc.clear_buffer(&stream.demand, 0, None);
                    }
                    self.classify.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
                    if let Some(stream) = self.paging.as_mut().filter(|p| !p.clustered()) {
                        stream.readback(enc);
                    }
                }
                Animate => {
                    if !classify {
                        enc.clear_buffer(&self.pose_map, 0, Some(8));
                    }
                    self.pose.dispatch(enc, 0, pose_grid);
                }
                Compact => {
                    enc.clear_buffer(&self.indirect, 4, Some(8));
                    self.compact.dispatch(enc, 0, [self.groups, 1, 1]);
                }
                Assemble => self
                    .assemble
                    .as_ref()
                    .ok_or("missing hierarchy pass")?
                    .dispatch(enc, 0, pose_grid),
                Occluders => {
                    if let Some(stream) = self.paging.as_mut().filter(|p| p.clustered()) {
                        let m = self
                            .meshlets
                            .as_ref()
                            .ok_or("missing cluster depth resources")?;
                        stream.select_clusters(enc, m, count, retest)?;
                    }
                    self.meshlets
                        .as_mut()
                        .ok_or("missing depth producer")?
                        .depth(&self.device, enc, ctx.targets, &self.indirect, &[])?;
                    stats.depth_builds += 1;
                }
                DepthPyramid => self.meshlets.as_mut().ok_or("missing Hi-Z")?.reduce(
                    &self.device,
                    enc,
                    stats,
                )?,
                MeshletCull => {
                    let m = self.meshlets.as_ref().ok_or("missing meshlet culling")?;
                    if let Some(stream) = self.paging.as_mut().filter(|p| p.clustered()) {
                        if hiz && !viewport_depth {
                            m.occlude_cut(enc, count)?;
                        } else {
                            stream.select_clusters(enc, m, count, retest)?;
                        }
                    } else {
                        m.cull(enc, count)?;
                    }
                    if !viewport_depth
                        && self.use_ordered
                        && let Some((pipelines, packet)) = &self.ordered
                    {
                        pipelines.record(
                            &self.device,
                            enc,
                            packet,
                            count * m.stride,
                            &[
                                (0, &self.uniforms),
                                (1, &self.actors),
                                (2, &self.mesh),
                                (3, &self.poses),
                                (14, &self.pose_map),
                                (4, &m.clusters),
                            ],
                        );
                        enc.copy_buffer_to_buffer(&packet.args, 20, &m.args, 40, 8);
                    }
                }
                ProbeGrid(next) => {
                    level = next;
                    grid = regions[level as usize].groups(v);
                    if level != 0 {
                        select_grid(enc, level);
                    }
                }
                ClearVoxels => {
                    let bytes = u64::from(cell_count) * 4;
                    let full = voxel_levels & !repair.partial;
                    for layer in 0..levels {
                        if full & (1 << layer) != 0 {
                            enc.clear_buffer(&self.voxels, u64::from(layer) * bytes, Some(bytes));
                        }
                    }
                    if full & 1 != 0 {
                        enc.clear_buffer(&self.indirect, 0, Some(4));
                    }
                    if !repair.jobs.is_empty() {
                        let mut upload = Vec::new();
                        words(&mut upload, repair.bits);
                        let offset = upload.len() as u64;
                        words(&mut upload, repair.jobs.iter().copied());
                        let staging =
                            buffer(&self.device, "Voxel repair upload", &upload, Use::COPY_SRC);
                        enc.copy_buffer_to_buffer(&staging, 0, &self.damage_mask, 0, offset);
                        enc.copy_buffer_to_buffer(
                            &staging,
                            offset,
                            &self.damage_jobs,
                            0,
                            (upload.len() as u64) - offset,
                        );
                        self.clear_bricks
                            .as_ref()
                            .ok_or("missing brick kernel")?
                            .dispatch(enc, 0, [repair.jobs.len() as u32, 1, 1]);
                        stats.partial_voxel_updates += 1;
                        stats.cleared_voxel_tiles += repair.jobs.len() as u64;
                    }
                    stats.cleared_voxel_cells += u64::from(repair.cells);
                }
                Voxelize => {
                    if count > 0 {
                        let voxel = self.voxelizer.as_ref().ok_or("missing voxel pass")?;
                        if repair.partial != 0 {
                            enc.clear_buffer(&voxel.grid, 4, Some(4));
                            voxel.select.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
                            let mut pass = crate::viewport_gpu_timing::compute_pass(
                                enc,
                                &wgpu::ComputePassDescriptor {
                                    label: Some("voxelize"),
                                    timestamp_writes: None,
                                },
                            );
                            pass.set_pipeline(&voxel.raster.pipeline);
                            pass.set_bind_group(0, &voxel.raster.groups[1], &[]);
                            pass.dispatch_workgroups_indirect(&voxel.grid, 0);
                        } else if let Some(packed) = &voxel.packed {
                            packed.dispatch(enc, 0, [1, count.div_ceil(8), 1]);
                            stats.packed_voxel_updates += 1;
                        } else {
                            voxel.raster.dispatch(
                                enc,
                                0,
                                [catalog.voxel_triangles.div_ceil(64), count, 1],
                            );
                        }
                    }
                    stats.voxel_updates += 1;
                }
                ViewGeometry => self.view_geometry.dispatch(enc),
                Inject => self.inject.dispatch(enc, 0, grid),
                Bounce(i) => self.bounce.dispatch(enc, (i % 2) as usize, grid),
                Accumulate => {
                    self.accumulate.dispatch(enc, 0, grid);
                    stats.probe_updates += 1;
                    stats.updated_probe_cells += u64::from(regions[level as usize].cells());
                    stats.level_updates[level as usize] += 1;
                    if level != 0 {
                        select_grid(enc, 0);
                    }
                }
                Particles => {
                    let p = self.particles.as_mut().ok_or("missing simulation pass")?;
                    if p.program != catalog.program {
                        if p.program.kernel() != catalog.program.kernel() {
                            p.step = Compute::new(
                                &self.device,
                                &p.module,
                                catalog.program.kernel(),
                                &[&[
                                    (0, &self.uniforms),
                                    (1, &p.state),
                                    (2, &self.voxels),
                                    (3, &self.solids),
                                    (9, &p.force_table),
                                ]],
                            );
                        }
                        q.write_buffer(&p.force_table, 0, &catalog.program.pack());
                        p.program = catalog.program.clone();
                    }
                    if rewind {
                        enc.copy_buffer_to_buffer(&p.seed, 0, &p.state, 0, p.seed.size());
                    }
                    if expired || steps != 0 {
                        p.step
                            .dispatch(enc, 0, [catalog.count().div_ceil(64), 1, 1]);
                    }
                    stats.parallel_particle_pack = p.pack.dispatch(enc, catalog.count());
                    stats.linear_particle_program = p.program.is_linear();
                    p.tick = if expired { target_tick } else { tick + steps };
                    stats.particle_steps += steps;
                    if p.tick < target_tick {
                        ctx.frame.request_redraw();
                    }
                }
                Feedback => {
                    self.resolve.dispatch(enc, 0, [1; 3]);
                    enc.copy_buffer_to_buffer(
                        &self.pose_map,
                        0,
                        &t.staging,
                        t.staging.size() - 8,
                        8,
                    );
                    enc.copy_buffer_to_buffer(&t.list, 0, &t.staging, 0, t.list.size());
                    enc.copy_buffer_to_buffer(&self.indirect, 0, &t.staging, t.list.size(), 16);
                    let bins = u64::from(self.groups) * 16;
                    enc.copy_buffer_to_buffer(
                        &self.indirect,
                        16,
                        &t.staging,
                        t.staging.size() - 8 - bins,
                        bins,
                    );
                    if !viewport_depth && let Some(pass) = &self.meshlets {
                        enc.copy_buffer_to_buffer(
                            &pass.args,
                            0,
                            &t.staging,
                            t.list.size() + 16,
                            48,
                        );
                    }
                    let (tx, rx) = mpsc::sync_channel(1);
                    enc.map_buffer_on_submit(&t.staging, wgpu::MapMode::Read, .., move |r| {
                        let _ = tx.send(r);
                    });
                    t.measured_depth = adaptive_hiz && hiz && retest;
                    t.result = Some(rx);
                    t.needed = false;
                }
                ClearDemand => enc.clear_buffer(&self.demand, 0, None),
                Opaque | ParticleDraw | MergeVoxels | ShareProbes => {
                    return Err("unexpected raster pass in compute graph".into());
                }
            }
        }
        #[cfg(xrg_experiment)]
        xrg::report(encode_start, &self.xrg_kernels, plan_ns, missed);
        #[cfg(xrg_experiment)]
        if stats.draws == 16 {
            xrg::capture(&self.device, enc, &self.history);
        }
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
        self.last_hiz = hiz;
        t.needed |= retest
            || moved
            || classify
            || simulate
            || uploaded
            || voxels
            || changes.material_span.is_some()
            || changes.material_layout;
        if t.needed || t.result.is_some() || !t.waiting.is_empty() {
            ctx.frame.request_redraw();
        }
        if let Some(stream) = &self.paging {
            stats.geometry_loading = stream.pending();
            if stats.geometry_loading {
                ctx.frame.request_redraw();
            }
        }
        if !viewport_depth {
            self.pick(enc, count, picks);
        }
        self.time = Some(f.seconds);
        stats.grid_origins = grid_origins;
        stats.voxel_lod = catalog.voxel_lod;
        stats.rigid = catalog.rigid;
        stats.lod_scale = catalog.lod_scale;
        self.casting = casting;
        stats.native_shadow_casters = 0;
        if !casting {
            self.shadow = None;
        } else if let Some(mut shadow) = self.prepare_shadows(
            f,
            bindings,
            catalog,
            moved || changes.material_layout || classify && catalog.coarse_hz != 0,
            residency_changed,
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
            link.stage(parameters, light, voxels, shifted, refresh_cache);
        }
        self.initialized = true;
        self.viewport = Some(ctx.frame.size);
        self.camera = Some(camera);
        Ok(())
    }
    pub fn draw(
        &mut self,
        ctx: SceneExtensionPreColor<'_, '_>,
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
                        ctx.pass.draw_indexed_indirect(&packet.args, 0);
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
                            &p.module,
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
                    ctx.pass.draw_indirect(&p.indirect, 0);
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
