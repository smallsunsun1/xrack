//! Same-frame, conservative hierarchical depth. No visibility readback
//! participates in choosing the geometry sent to the color pass.
use super::*;

#[derive(Default)]
pub(super) struct History {
    active: bool,
    next: u64,
}
impl History {
    // Only the decision to spend work is historical. Every rejection
    // uses the current resident cut, camera, and freshly written depth.
    pub fn sample(&mut self, hidden: u32, visible: u32) {
        let total = hidden + visible;
        let factor = if self.active { 8 } else { 4 };
        self.active = total >= 32 && hidden * factor >= total;
    }
    pub fn schedule(&mut self, draws: u64, lease: &budget::Lease) -> bool {
        if self.active {
            return true;
        }
        if draws < self.next || !lease.admit_depth_probe() {
            return false;
        }
        self.next = draws.saturating_add(96);
        true
    }
}
#[cfg(test)]
#[test]
fn adaptive_occlusion_hysteresis_is_relative_to_the_drawn_cut() {
    let mut state = History::default();
    state.sample(16, 0);
    assert!(!state.active);
    state.sample(24, 76);
    assert!(!state.active);
    state.sample(25, 75);
    assert!(state.active);
    state.sample(13, 87);
    assert!(state.active);
    state.sample(12, 88);
    assert!(!state.active);
}

pub(super) struct Inputs<'a> {
    pub masks: Option<&'a Buffer>,
    pub uniforms: &'a Buffer,
    pub actors: &'a Buffer,
    pub mesh: &'a Buffer,
    pub poses: &'a Buffer,
    pub pose_map: &'a Buffer,
    pub visible: &'a Buffer,
    pub ranges: &'a Buffer,
}

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

// A level records the first output extent of one dispatch. The shader
// emits one to four adjacent levels, preserving every packed offset.
struct ReductionPlan {
    steps: Vec<usize>,
    split: Option<Vec<usize>>,
    values: u64,
}

impl ReductionPlan {
    fn new(d: &Device, size: [u32; 2]) -> Result<Self> {
        let mut dim = size;
        let mut values = 0;
        let mut count = 0;
        loop {
            dim = dim.map(|n| n.div_ceil(2));
            count += 1;
            values += u64::from(dim[0]) * u64::from(dim[1]);
            if dim == [1, 1] {
                break;
            }
        }
        if values > u64::from(u32::MAX) {
            return Err("depth pyramid overflow".into());
        }
        let mode = std::env::var("XRACK_HIZ_REDUCTION").ok();
        let steps = if count == 1 || mode.as_deref() == Some("split") {
            vec![1; count]
        } else {
            depth_steps(count)?
        };
        let tune = mode.as_deref() == Some("auto")
            && steps.len() < count
            && count <= 16
            && d.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        Ok(Self {
            steps,
            split: tune.then(|| vec![1; count]),
            values,
        })
    }

    fn bytes(&self, shared: bool) -> u64 {
        let tables = self.steps.len() + self.split.as_ref().map_or(0, Vec::len);
        let intervals = if shared { 0 } else { self.values * 8 };
        // At most three private measurement slots (resolve, readback).
        intervals + 32 * tables as u64 + if self.split.is_some() { 3 * 512 } else { 0 }
    }
}

fn depth_steps(count: usize) -> Result<Vec<usize>> {
    #[cfg(xrg_experiment)]
    {
        #[cfg(xrg_live)]
        use xrg_plans::graph::Backend;
        use xrg_plans::graph::RenderGraph;
        let backend = crate::optimization::world_backend();
        #[cfg(xrg_live)]
        let backend =
            backend.or_else(|| crate::scene3d::render_world::use_mlir().then_some(Backend::Mlir));
        if let Some(backend) = backend {
            let dump = std::env::var_os("XRACK_XRG_DUMP").is_some();
            let (steps, timing) = RenderGraph::depth_reductions(backend, count, dump)?;
            if dump {
                eprintln!("xrg-hiz {backend:?} {steps:?}\n{}", timing.dump);
            }
            return Ok(steps);
        }
    }
    Ok((0..count).step_by(4).map(|i| (count - i).min(4)).collect())
}

fn levels(
    d: &Device,
    size: [u32; 2],
    reverse: bool,
    steps: &[usize],
    reduce: &wgpu::ComputePipeline,
    data: &Buffer,
) -> Vec<Level> {
    let mut dim = size;
    let (mut read, mut write) = (0u32, 0u32);
    let mut result = Vec::with_capacity(steps.len());
    for &n in steps {
        let [w, h] = dim;
        let mut bytes = Vec::with_capacity(32);
        words(
            &mut bytes,
            [w, h, read, write, u32::from(reverse), n as u32, 0, 0],
        );
        let parameters = buffer(d, "Hi-Z levels", &bytes, Use::UNIFORM);
        let group = (!result.is_empty()).then(|| {
            bind(
                d,
                &reduce.get_bind_group_layout(0),
                &[(0, &parameters), (1, data)],
            )
        });
        result.push(Level {
            parameters,
            size: dim.map(|v| v.div_ceil(2)),
            group,
        });
        for _ in 0..n {
            dim = dim.map(|v| v.div_ceil(2));
            read = write;
            write += dim[0] * dim[1];
        }
    }
    result
}

struct Level {
    parameters: Buffer,
    size: [u32; 2],
    group: Option<wgpu::BindGroup>,
}
struct Pyramid {
    size: [u32; 2],
    reverse: bool,
    data: Buffer,
    _scratch: Option<Rc<budget::DepthScratch>>,
    levels: Vec<Level>,
    split: Option<Vec<Level>>,
    schedule: crate::viewport_gpu_timing::profile::Pair,
    charged: u64,
    test: wgpu::BindGroup,
    select: wgpu::BindGroup,
    cut: Option<wgpu::BindGroup>,
}
impl Pyramid {
    fn new(
        d: &Device,
        size: [u32; 2],
        reverse: bool,
        pass: &Meshlets,
        lease: &budget::Lease,
        plan: ReductionPlan,
    ) -> Result<Self> {
        let charged = plan.bytes(pass.cut.is_some() && size != [1, 1]);
        let bytes = 8 * plan.values;
        if bytes
            > d.limits()
                .max_storage_buffer_binding_size
                .min(d.limits().max_buffer_size)
        {
            return Err("depth pyramid exceeds hardware storage limit".into());
        }
        let scratch = if pass.cut.is_some() && size != [1, 1] {
            Some(lease.cluster_depth(d, bytes)?)
        } else {
            None
        };
        let data = scratch.as_ref().map_or_else(
            || storage(d, "Depth interval pyramid", bytes, Use::empty()),
            |v| v.buffer.clone(),
        );
        let split = plan
            .split
            .as_ref()
            .map(|steps| levels(d, size, reverse, steps, &pass.reduce, &data));
        let levels = levels(d, size, reverse, &plan.steps, &pass.reduce, &data);
        let mut resources = pass.inputs.iter().map(|(k, b)| (*k, b)).collect::<Vec<_>>();
        resources.push((7, &data));
        let test = bind(d, &pass.test.get_bind_group_layout(0), &resources);
        let mut requested = pass
            .selection
            .iter()
            .map(|(k, b)| (*k, b))
            .collect::<Vec<_>>();
        requested.push((7, &data));
        let select = bind(d, &pass.select.get_bind_group_layout(0), &requested);
        let cut = pass.cut.as_ref().map(|pipeline| {
            resources.retain(|(k, _)| *k != 5);
            resources.push((10, &pass.order));
            bind(d, &pipeline.get_bind_group_layout(0), &resources)
        });
        Ok(Self {
            cut,
            select,
            size,
            reverse,
            data,
            _scratch: scratch,
            levels,
            split,
            charged,
            schedule: Default::default(),
            test,
        })
    }
}

// Ordinary geometry can reuse the native prepass attachment. Only the
// packed reduction buffers persist; depth itself is always from this frame.
pub(crate) struct ScenePyramid {
    size: [u32; 2],
    reverse: bool,
    samples: u32,
    intervals: Buffer,
    seed: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    levels: Vec<Level>,
}

impl ScenePyramid {
    pub(crate) fn record(
        slot: &mut Option<Self>,
        d: &Device,
        enc: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: [u32; 2],
        reverse: bool,
    ) -> Option<ViewDepth> {
        let tex = view.texture();
        let samples = tex.sample_count();
        if [tex.width(), tex.height()] != size
            || size.contains(&0)
            || !tex.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
            || tex.format() != crate::scene3d::DEPTH_FORMAT
            || d.limits().max_compute_workgroup_size_y < 8
            || d.limits().max_compute_workgroup_storage_size < 512
        {
            return None;
        }
        if slot
            .as_ref()
            .is_none_or(|s| s.size != size || s.reverse != reverse || s.samples != samples)
        {
            let plan = ReductionPlan::new(d, size).ok()?;
            let bytes = plan.values * 8;
            if bytes
                > (32u64 << 20)
                    .min(d.limits().max_storage_buffer_binding_size)
                    .min(d.limits().max_buffer_size)
            {
                return None;
            }
            let module = shader(d, "Scene Hi-Z", include_str!("../hiz.wgsl"));
            let make = |name| {
                d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: None,
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            let seed = make(if samples > 1 { "seed_ms" } else { "seed" });
            let reduce = make("reduce_depth");
            let intervals = storage(d, "Scene depth intervals", bytes, Use::empty());
            let levels = levels(d, size, reverse, &plan.steps, &reduce, &intervals);
            *slot = Some(Self {
                size,
                samples,
                reverse,
                intervals,
                seed,
                reduce,
                levels,
            });
        }
        let p = slot.as_ref()?;
        record_levels(d, enc, &p.seed, &p.reduce, view, &p.intervals, &p.levels);
        Some(ViewDepth {
            view: view.clone(),
            intervals: p.intervals.clone(),
            size,
            reverse,
            dirty: true,
        })
    }
}

pub(crate) struct ViewDepth {
    pub view: wgpu::TextureView,
    pub intervals: Buffer,
    pub dirty: bool,
    pub size: [u32; 2],
    pub reverse: bool,
}
pub(crate) struct DepthBatch(pub(in crate::scene3d::world) Rc<RefCell<State>>);
pub(super) struct DepthDraw {
    pipeline: wgpu::RenderPipeline,
    raster: wgpu::BindGroup,
    args: Buffer,
}

// The viewport owns this barrier. An ordinary local reduction may have
// overwritten scratch while preparing other extensions. Rebuild it from
// all participating batches before any of their occlusion kernels run.
pub(crate) fn finish_depth(
    d: &Device,
    enc: &mut wgpu::CommandEncoder,
    targets: &mut crate::transient_textures::TransientTextures,
    members: Vec<DepthBatch>,
    redraw: &std::cell::Cell<bool>,
) -> Option<ViewDepth> {
    let mut states = members.iter().map(|m| m.0.borrow_mut()).collect::<Vec<_>>();
    let n = states.len();
    let dirty = states.iter().any(|s| {
        s.gpu
            .as_ref()
            .is_some_and(|r| r.depth_dirty || r.depth_members != n)
    });
    let result = combined_depth(d, enc, targets, &mut states);
    for mut s in states {
        let State {
            gpu: Some(resources),
            frame,
            picks,
            stats,
            ..
        } = &mut *s
        else {
            continue;
        };
        let count = frame.actors.len() as u32;
        let Some(mesh) = &resources.meshlets else {
            continue;
        };
        let outcome = result
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|_| mesh.occlude_cut(enc, count));
        match outcome {
            Ok(()) => stats.viewport_depth_tests += 1,
            Err(error) => stats.last_error = Some(error),
        }
        if resources.use_ordered
            && let Some((pipelines, packet)) = &resources.ordered
        {
            pipelines.record(
                d,
                enc,
                packet,
                count * mesh.stride,
                &[
                    (0, &resources.uniforms),
                    (1, &resources.actors),
                    (2, &resources.mesh),
                    (3, &resources.poses),
                    (14, &resources.pose_map),
                    (4, &mesh.clusters),
                ],
            );
            enc.copy_buffer_to_buffer(&packet.args, 20, &mesh.args, 40, 8);
        }
        let readback = resources.plan.is_some_and(|p| p.feedback);
        let t = &mut resources.transfer;
        if readback {
            // The staging buffer maps only after command submission.
            enc.copy_buffer_to_buffer(&mesh.args, 0, &t.staging, t.list.size() + 16, 48);
        } else if dirty {
            t.needed = true;
            redraw.set(true);
        }
        resources.depth_members = n;
        resources.pick(enc, count, picks);
    }
    result.ok().map(|depth| ViewDepth { dirty, ..depth })
}
fn combined_depth(
    d: &Device,
    enc: &mut wgpu::CommandEncoder,
    targets: &mut crate::transient_textures::TransientTextures,
    states: &mut [std::cell::RefMut<'_, State>],
) -> Result<ViewDepth> {
    let Some((first, peers)) = states.split_first_mut() else {
        return Err("empty occlusion group".into());
    };
    let State {
        gpu: Some(resources),
        stats,
        ..
    } = &mut **first
    else {
        return Err("missing depth source".into());
    };
    let mesh = resources.meshlets.as_mut().ok_or("missing depth prepass")?;
    let p = mesh.pyramid.as_ref().ok_or("missing viewport pyramid")?;
    let mut draws = Vec::with_capacity(peers.len());
    for peer in peers.iter() {
        let next = peer
            .gpu
            .as_ref()
            .and_then(|r| r.meshlets.as_ref())
            .ok_or("missing depth peer")?;
        let q = next.pyramid.as_ref().ok_or("missing depth target")?;
        if p.size != q.size || p.reverse != q.reverse || p.data != q.data || next.cut.is_none() {
            return Err("incompatible viewport depth resources".into());
        }
        let k = usize::from(p.reverse);
        draws.push(DepthDraw {
            pipeline: next.depth[k].clone(),
            raster: next.raster[k].clone(),
            args: next.args.clone(),
        });
    }
    let (intervals, size, reverse) = (p.data.clone(), p.size, p.reverse);
    mesh.depth(d, enc, targets, &resources.indirect, &draws)?;
    let surface = mesh.view.as_ref().ok_or("missing receiver depth")?.clone();
    mesh.reduce(d, enc, stats)?;
    stats.depth_builds += 1;
    Ok(ViewDepth {
        view: surface,
        intervals,
        size,
        reverse,
        dirty: false,
    })
}

pub(super) struct Meshlets {
    period: f32,
    pub stride: u32,
    pub clusters: Buffer,
    pub order: Buffer,
    pub args: Buffer,
    occluders: Vec<u64>,
    depth: [wgpu::RenderPipeline; 2],
    raster: [wgpu::BindGroup; 2],
    seed: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    test: wgpu::ComputePipeline,
    select: wgpu::ComputePipeline,
    cut: Option<wgpu::ComputePipeline>,
    selection: Vec<(u32, Buffer)>,
    grid: Buffer,
    pack: Compute,
    parallel_pack: Option<[Compute; 4]>,
    inputs: Vec<(u32, Buffer)>,
    pyramid: Option<Pyramid>,
    view: Option<wgpu::TextureView>,
}
fn storage(device: &Device, name: &str, bytes: u64, usage: Use) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(name),
        size: bytes,
        usage: Use::STORAGE | usage,
        mapped_at_creation: false,
    })
}
fn bind(
    device: &Device,
    layout: &wgpu::BindGroupLayout,
    buffers: &[(u32, &Buffer)],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Meshlet resources"),
        layout,
        entries: &buffers
            .iter()
            .map(|&(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect::<Vec<_>>(),
    })
}
fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    label: &str,
    [x, y]: [u32; 2],
) {
    let mut pass = crate::viewport_gpu_timing::compute_pass(
        encoder,
        &wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        },
    );
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(x, y, 1);
}
impl Meshlets {
    pub fn new(
        device: &Device,
        period: f32,
        catalog: &Catalog,
        capacity: u32,
        i: Inputs<'_>,
    ) -> Result<Self> {
        let stride = catalog.max_triangles.div_ceil(64);
        let count = u64::from(stride) * u64::from(capacity);
        let limits = device.limits();
        if count > 1_048_576
            || count * 16
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
            || limits.max_storage_buffers_per_shader_stage < 8
            || stride > limits.max_compute_workgroups_per_dimension
        {
            return Err("meshlet working set exceeds device budget, split this batch".into());
        }
        let mut occluders = Vec::new();
        for &key in &catalog.scene.occluders {
            let &start = catalog
                .roots
                .get(key as usize)
                .ok_or("unknown occluder mesh")?;
            for k in start..catalog.ranges[start as usize][3] {
                occluders.push(16 * u64::from(k + 1));
            }
        }
        occluders.sort_unstable();
        occluders.dedup();
        let clusters = storage(device, "Meshlet descriptors", count * 16, Use::empty());
        let bins = catalog.ranges.len() as u64;
        let order = storage(
            device,
            "Visible meshlet indices",
            (count + bins) * 4,
            Use::empty(),
        );
        let args = storage(
            device,
            "Meshlet draw and statistics",
            48 + bins * 16,
            Use::COPY_SRC | Use::COPY_DST | Use::INDIRECT,
        );
        let src = shader(
            device,
            "Meshlet visibility",
            concat!(
                include_str!("../geometry.wgsl"),
                "\n",
                include_str!("../meshlet.wgsl"),
                "\n",
                include_str!("../../render_world/depth.wgsl")
            ),
        );
        let clustered =
            !occluders.is_empty() && catalog.stream.as_ref().is_some_and(|s| s.tree.is_some());
        let depth = [false, true].map(|reverse| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Occluder depth"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &src,
                    entry_point: Some(if clustered {
                        "cut_depth"
                    } else {
                        "depth_vertex"
                    }),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if reverse {
                        wgpu::CompareFunction::GreaterEqual
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
        });
        let raster = std::array::from_fn(|k| {
            let mut inputs = vec![
                (0, i.uniforms),
                (1, i.actors),
                (2, i.mesh),
                (3, i.poses),
                (14, i.pose_map),
            ];
            if clustered {
                inputs.extend([(12, &clusters), (13, &order)]);
            } else {
                inputs.push((4, i.visible));
            }
            bind(device, &depth[k].get_bind_group_layout(0), &inputs)
        });
        let hz = shader(device, "Hi-Z reduction", include_str!("../hiz.wgsl"));
        let make = |module: &wgpu::ShaderModule, name: &str| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let seed = make(&hz, "seed");
        let reduce = make(&hz, "reduce_depth");
        let test = make(&src, "test_meshlets");
        let select = make(&src, "select_meshlets");
        let grid = storage(
            device,
            "Meshlet refinement dispatch",
            12,
            Use::INDIRECT | Use::COPY_DST,
        );
        let refine = storage(
            device,
            "Partial actor jobs",
            u64::from(capacity) * 16,
            Use::empty(),
        );
        let selection = [
            (0, i.uniforms),
            (1, i.actors),
            (4, i.visible),
            (5, &refine),
            (6, i.ranges),
            (8, &clusters),
            (9, &args),
            (11, &grid),
        ]
        .map(|(k, b)| (k, b.clone()))
        .to_vec();
        let parallel_pack = i
            .masks
            .filter(|_| count >= u64::from(PARALLEL_CLUSTERS))
            .map(|masks| {
                debug_assert!(masks.size() >= count.div_ceil(32) * 8);
                let kernel = |name, bindings: &[(u32, &Buffer)]| {
                    Compute::new(device, &src, name, &[bindings])
                };
                [
                    kernel(
                        "mark_meshlets",
                        &[(0, i.uniforms), (8, &clusters), (9, &args), (15, masks)],
                    ),
                    kernel(
                        "prefix_meshlets",
                        &[(0, i.uniforms), (9, &args), (15, masks)],
                    ),
                    kernel(
                        "scatter_meshlets",
                        &[(0, i.uniforms), (10, &order), (15, masks)],
                    ),
                    kernel(
                        "publish_meshlets",
                        &[
                            (0, i.uniforms),
                            (6, i.ranges),
                            (8, &clusters),
                            (9, &args),
                            (10, &order),
                        ],
                    ),
                ]
            });
        let pack = Compute::new(
            device,
            &src,
            "pack_meshlets",
            &[&[
                (0, i.uniforms),
                (6, i.ranges),
                (8, &clusters),
                (9, &args),
                (10, &order),
            ]],
        );
        let inputs = [
            (0, i.uniforms),
            (1, i.actors),
            (2, i.mesh),
            (3, i.poses),
            (14, i.pose_map),
            (5, &refine),
            (8, &clusters),
            (9, &args),
        ]
        .map(|(k, b)| (k, b.clone()))
        .to_vec();
        Ok(Self {
            select,
            selection,
            cut: clustered.then(|| make(&src, "occlude_cut")),
            grid,
            stride,
            clusters,
            order,
            args,
            occluders,
            depth,
            raster,
            seed,
            reduce,
            period,
            test,
            pack,
            parallel_pack,
            inputs,
            pyramid: None,
            view: None,
        })
    }
    pub fn resize(
        &mut self,
        d: &Device,
        size: [u32; 2],
        reverse: bool,
        enabled: bool,
        lease: &mut budget::Lease,
    ) -> Result<()> {
        let size = if enabled { size } else { [1, 1] };
        if self
            .pyramid
            .as_ref()
            .is_none_or(|p| p.size != size || p.reverse != reverse)
        {
            let plan = ReductionPlan::new(d, size)?;
            let bytes = plan.bytes(self.cut.is_some() && size != [1, 1]);
            let old = self.pyramid.as_ref().map_or(0, |p| p.charged);
            lease.charge(budget::Storage::Depth, bytes)?;
            match Pyramid::new(d, size, reverse, self, lease, plan) {
                Ok(p) => self.pyramid = Some(p),
                Err(e) => {
                    lease.charge(budget::Storage::Depth, old)?;
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    pub fn depth(
        &mut self,
        d: &Device,
        enc: &mut wgpu::CommandEncoder,
        targets: &mut crate::transient_textures::TransientTextures,
        indirect: &Buffer,
        peers: &[DepthDraw],
    ) -> Result<()> {
        let p = self.pyramid.as_ref().ok_or("depth pyramid unavailable")?;
        let (texture, _) = targets.acquire_render_view(d, p.size, DEPTH);
        let view = texture.create_view(&Default::default());
        let pass = crate::viewport_gpu_timing::render_pass(
            enc,
            &wgpu::RenderPassDescriptor {
                label: Some("Occluder depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if p.reverse { 0. } else { 1. }),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        let k = usize::from(p.reverse);
        let mut raw = pass.untracked();
        raw.set_pipeline(&self.depth[k]);
        raw.set_bind_group(0, &self.raster[k], &[]);
        if self.cut.is_some() {
            raw.draw_indirect(&self.args, 0);
            for peer in peers {
                raw.set_pipeline(&peer.pipeline);
                raw.set_bind_group(0, &peer.raster, &[]);
                raw.draw_indirect(&peer.args, 0);
            }
        } else {
            for &offset in &self.occluders {
                raw.draw_indirect(indirect, offset);
            }
        }
        drop(raw);
        self.view = Some(view);
        Ok(())
    }
    pub fn reduce(
        &mut self,
        d: &Device,
        enc: &mut wgpu::CommandEncoder,
        stats: &mut Statistics,
    ) -> Result<()> {
        let p = self.pyramid.as_mut().ok_or("missing depth levels")?;
        let view = self.view.take().ok_or("missing occluder pass")?;
        let (stages, probe) = if let Some(split) = &p.split {
            let family = crate::specialization::Family::new(
                "depth pyramid",
                1,
                ("combined", 0),
                ("split", 1),
            );
            let counts = [p.levels.len(), split.len()];
            let (choice, probe, medians) =
                p.schedule
                    .managed(d, self.period, family, p.size, (p.reverse, counts), counts);
            if let Some(times) = medians {
                stats.depth_profile_ns = times;
                stats.depth_profile_decisions += 1;
            }
            (if choice == 0 { &p.levels } else { split }, probe)
        } else {
            (&p.levels, None)
        };
        record_levels(d, enc, &self.seed, &self.reduce, &view, &p.data, stages);
        if let Some(probe) = probe {
            probe.finish(enc);
        }
        stats.depth_dispatches += stages.len() as u64;
        Ok(())
    }

    pub(super) fn occlude_cut(&self, enc: &mut wgpu::CommandEncoder, count: u32) -> Result<()> {
        let (Some(kernel), Some(group)) = (
            &self.cut,
            self.pyramid.as_ref().and_then(|p| p.cut.as_ref()),
        ) else {
            return Err("missing cluster Hi-Z resources".into());
        };
        if count != 0 {
            dispatch(
                enc,
                kernel,
                group,
                "Occlude resident cut",
                [(count * self.stride).div_ceil(64), 1],
            );
        }
        // Recompute the longest surviving piece and draw counters, keeping
        // the selection and rejection statistics from the two prior passes.
        enc.clear_buffer(&self.args, 0, Some(16));
        enc.clear_buffer(&self.args, 36, Some(4));
        self.pack_selected(enc, count);
        Ok(())
    }
    pub(super) fn pack_selected(&self, enc: &mut wgpu::CommandEncoder, count: u32) {
        let n = count * self.stride;
        if n >= PARALLEL_CLUSTERS
            && let Some([mark, prefix, scatter, publish]) = &self.parallel_pack
        {
            mark.dispatch(enc, 0, [n.div_ceil(32), 1, 1]);
            prefix.dispatch(enc, 0, [1; 3]);
            scatter.dispatch(enc, 0, [n.div_ceil(64), 1, 1]);
            publish.dispatch(enc, 0, [1; 3]);
        } else {
            self.pack.dispatch(enc, 0, [1; 3]);
        }
    }
    pub fn cull(&self, enc: &mut wgpu::CommandEncoder, count: u32) -> Result<()> {
        let p = self.pyramid.as_ref().ok_or("missing meshlet pyramid")?;
        enc.clear_buffer(&self.args, 0, None);
        if count > 0 {
            enc.clear_buffer(&self.grid, 0, None);
            dispatch(
                enc,
                &self.select,
                &p.select,
                "Meshlet bounds",
                [count.div_ceil(64), 1],
            );
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                enc,
                &wgpu::ComputePassDescriptor {
                    label: Some("Meshlet test"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&self.test);
            pass.set_bind_group(0, &p.test, &[]);
            pass.dispatch_workgroups_indirect(&self.grid, 0);
        }
        self.pack_selected(enc, count);
        Ok(())
    }
}

fn record_levels(
    d: &Device,
    enc: &mut wgpu::CommandEncoder,
    seed_pipeline: &wgpu::ComputePipeline,
    reduce: &wgpu::ComputePipeline,
    view: &wgpu::TextureView,
    data: &Buffer,
    stages: &[Level],
) {
    let seed = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Hi-Z input"),
        layout: &seed_pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: stages[0].parameters.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: data.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: if view.texture().sample_count() > 1 {
                    3
                } else {
                    2
                },
                resource: wgpu::BindingResource::TextureView(view),
            },
        ],
    });
    for l in stages {
        let (pipeline, group) = l
            .group
            .as_ref()
            .map_or((seed_pipeline, &seed), |g| (reduce, g));
        dispatch(
            enc,
            pipeline,
            group,
            "Hi-Z reduce",
            l.size.map(|n| n.div_ceil(8)),
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn fused_depth_preserves_every_interval() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn plane(@builtin(vertex_index) vertex:u32)->@builtin(position) vec4f{
              let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
              return vec4f(p[vertex],select(0.25,0.75,vertex==1u),1.);
            }
        "#
            .into(),
        ),
    });
    let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("plane"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });

    let module = super::shader(&device, "intervals", include_str!("../hiz.wgsl"));
    let [seed, reduce] = ["seed", "reduce_depth"].map(|name| {
        device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(name),
            layout: None,
            module: &module,
            entry_point: Some(name),
            compilation_options: Default::default(),
            cache: None,
        })
    });
    for size in [[1, 1], [17, 1], [1, 67], [258, 515], [1025, 511]] {
        let depth = crate::scene3d::attachment_view(
            &device,
            size,
            DEPTH,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            "test interval depth",
        );
        let plan = ReductionPlan::new(&device, size)?;
        let n = plan.steps.iter().sum();
        let bytes = plan.values * 8;
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 2 * bytes,
            usage: Use::COPY_DST | Use::MAP_READ,
            mapped_at_creation: false,
        });
        let out = storage(&device, "test pyramid", bytes, Use::COPY_SRC);
        for reverse in [false, true] {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(if reverse { 0. } else { 1. }),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_scissor_rect(0, 0, (size[0] - size[0] / 7).max(1), size[1]);
                pass.draw(0..3, 0..1);
            }
            for (i, steps) in [depth_steps(n)?, vec![1; n]].iter().enumerate() {
                let batch = levels(&device, size, reverse, steps, &reduce, &out);
                record_levels(&device, &mut enc, &seed, &reduce, &depth, &out, &batch);
                enc.copy_buffer_to_buffer(&out, 0, &read, bytes * i as u64, bytes);
            }
            queue.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |s| tx.send(s).unwrap());
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let data = read.slice(..).get_mapped_range()?;
            let (a, b) = data.split_at(bytes as usize);
            assert!(
                a == b,
                "mismatched {size:?}, reverse={reverse}, first byte {:?}",
                a.iter().zip(b).position(|(a, b)| a != b)
            );
            assert!(a.iter().any(|&v| v != 0));
            drop(data);
            read.unmap();
        }
    }
    Ok(())
}
