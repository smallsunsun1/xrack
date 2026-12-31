//! Compute kernels that use the same resources through multiple dispatches.
//! Keep reflection, graph uses and bind groups tied to a single mapping.
//! The device-independent cache holds descriptors. It never retains GPU handles.
use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// Immutable inputs shared by every dispatch in an owned packet. An
/// abandoned view never needs a device allocation. A diagnostic capture
/// can request the physical handle before recording for identity tracking.
#[derive(Clone)]
pub(crate) struct Parameters(Arc<Uniform>);
struct Uniform {
    device: wgpu::Device,
    label: &'static str,
    bytes: Vec<u8>,
    buffer: OnceLock<wgpu::Buffer>,
}
impl PartialEq for Parameters {
    fn eq(&self, rhs: &Self) -> bool {
        Arc::ptr_eq(&self.0, &rhs.0)
    }
}
impl Parameters {
    pub(crate) fn matches(&self, device: &wgpu::Device, bytes: &[u8]) -> bool {
        self.0.device == *device && self.0.bytes == bytes
    }
    pub(crate) fn size(&self) -> u64 {
        self.0.bytes.len() as u64
    }
    pub(crate) fn new(device: &wgpu::Device, label: &'static str, bytes: Vec<u8>) -> Self {
        Self(Arc::new(Uniform {
            device: device.clone(),
            label,
            bytes,
            buffer: OnceLock::new(),
        }))
    }
    pub(crate) fn buffer(&self) -> &wgpu::Buffer {
        use wgpu::util::DeviceExt;
        self.0.buffer.get_or_init(|| {
            self.0
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(self.0.label),
                    contents: &self.0.bytes,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_SRC,
                })
        })
    }
}

enum Bound {
    Buffer(wgpu::Buffer),
    Sample(wgpu::TextureView),
    Parameters(Parameters),
}
impl Bound {
    fn argument(&self) -> Argument<'_> {
        match self {
            Self::Buffer(b) => Argument::Buffer(b),
            Self::Sample(t) => Argument::Sample(t),
            Self::Parameters(p) => Argument::Parameters(p),
        }
    }
}

/// A view can keep its last immutable binding for each kernel. An older
/// packet keeps its own Arc when the next frame changes a binding.
pub(crate) type KernelGroups<const N: usize> = [Option<Arc<KernelGroup>>; N];

/// Group-zero layout and resources, independent of the thread that
/// prepared this frame. Keep the actual pipeline layout for specializations.
pub(crate) struct KernelGroup {
    materialized: OnceLock<wgpu::BindGroup>,
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    label: &'static str,
    entries: Vec<(u32, Bound)>,
}
impl KernelGroup {
    fn matches(
        &self,
        d: &wgpu::Device,
        op: &Launch<'_>,
        stage: &Kernel,
        args: &[Argument<'_>],
    ) -> bool {
        &self.device == d
            && &self.layout == op.layout
            && self.entries.len() == stage.bindings.len()
            && self
                .entries
                .iter()
                .zip(stage.bindings)
                .all(|((key, bound), &(binding, index))| {
                    *key == binding && bound.argument() == args[index]
                })
    }
    pub(crate) fn bind(&self) -> &wgpu::BindGroup {
        self.materialized.get_or_init(|| {
            let entries = self
                .entries
                .iter()
                .map(|(number, input)| wgpu::BindGroupEntry {
                    binding: *number,
                    resource: input.argument().binding(),
                })
                .collect::<Vec<_>>();
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(self.label),
                layout: &self.layout,
                entries: &entries,
            })
        })
    }
}

pub(crate) struct Kernel {
    pub label: &'static str,
    pub entry: &'static str,
    /// Group-zero binding number and resource index.
    pub bindings: &'static [(u32, usize)],
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Argument<'a> {
    Buffer(&'a wgpu::Buffer),
    Sample(&'a wgpu::TextureView),
    Parameters(&'a Parameters),
}
impl<'a> Argument<'a> {
    fn kind(self) -> Kind {
        match self {
            Self::Buffer(b) => Kind::Buffer { bytes: b.size() },
            Self::Parameters(p) => Kind::Buffer { bytes: p.size() },
            Self::Sample(v) => {
                let t = v.texture();
                Kind::Attachment {
                    size: [t.width(), t.height()],
                    format: t.format(),
                    samples: t.sample_count(),
                }
            }
        }
    }
    fn binding(self) -> wgpu::BindingResource<'a> {
        match self {
            Self::Buffer(b) => b.as_entire_binding(),
            Self::Parameters(p) => p.buffer().as_entire_binding(),
            Self::Sample(v) => wgpu::BindingResource::TextureView(v),
        }
    }
}

pub(crate) struct Launch<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    pub layout: &'a wgpu::BindGroupLayout,
    pub grid: [u32; 3],
}

pub(crate) struct ComputeChain<const R: usize, const N: usize> {
    scope: &'static str,
    source: fn() -> String,
    resources: [&'static str; R],
    stages: [Kernel; N],
    shader: OnceLock<Result<ShaderInterface, String>>,
    cache: Mutex<VecDeque<Arc<Layout<R>>>>,
}
struct Layout<const R: usize> {
    key: [Kind; R],
    plan: Plan,
    batch: BatchPlan,
    effects: [Option<Access>; R],
}
pub(crate) struct Invocation<'a, const R: usize, const N: usize> {
    chain: &'a ComputeChain<R, N>,
    layout: Arc<Layout<R>>,
    args: [Argument<'a>; R],
}

impl<const R: usize, const N: usize> ComputeChain<R, N> {
    pub const fn new(
        scope: &'static str,
        source: fn() -> String,
        resources: [&'static str; R],
        stages: [Kernel; N],
    ) -> Self {
        Self {
            scope,
            source,
            resources,
            stages,
            shader: OnceLock::new(),
            cache: Mutex::new(VecDeque::new()),
        }
    }
    fn compile(&self, key: [Kind; R]) -> Result<Layout<R>, String> {
        let interface = self
            .shader
            .get_or_init(|| ShaderInterface::wgsl(&(self.source)()))
            .as_ref()
            .map_err(Clone::clone)?;
        let mut g = FrameGraph::default();
        let ids: [_; R] = std::array::from_fn(|i| g.resource(self.resources[i], key[i], true));
        for stage in &self.stages {
            let entry = interface.entry(stage.entry)?;
            if entry.stage != wgpu::naga::ShaderStage::Compute
                || stage.bindings.is_empty()
                || stage.bindings.len() > R
                || entry.bindings.len() != stage.bindings.len()
                || entry.bindings.iter().any(|b| {
                    b.group != 0
                        || !matches!(
                            b.access,
                            Some(
                                Access::Sample
                                    | Access::StorageWrite
                                    | Access::StorageRead
                                    | Access::StorageReadWrite
                                    | Access::Uniform
                            )
                        )
                })
            {
                return Err(format!("unsupported compute bindings for {}", stage.label));
            }
            g.reflected(
                stage.label,
                entry,
                |b| {
                    let &(_, id) = stage.bindings.iter().find(|(n, _)| *n == b.binding)?;
                    ids.get(id).copied()
                },
                &[],
                true,
            )?;
        }
        let plan = g.compile(false)?;
        let batch = g.recording_plan(&plan, &[])?;
        if batch.physical_count() != 1 || plan.passes.len() != N {
            return Err("compute chain has a mandatory recording boundary".into());
        }
        let mut effects = [None; R];
        for usage in plan.passes.iter().flat_map(|p| &p.uses) {
            let slot = &mut effects[usage.resource.0];
            *slot = Some(match (*slot, usage.access) {
                (None, a) => a,
                (Some(a), b) if a == b => a,
                (Some(Access::StorageWrite), Access::StorageRead | Access::StorageReadWrite) => {
                    Access::StorageWrite
                }
                (
                    Some(Access::StorageRead | Access::StorageReadWrite),
                    Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite,
                ) => Access::StorageReadWrite,
                _ => return Err("mixed binding classes for a compute buffer".into()),
            });
        }
        Ok(Layout {
            key,
            plan,
            batch,
            effects,
        })
    }
    pub fn prepare<'a>(&'a self, args: [Argument<'a>; R]) -> Result<Invocation<'a, R, N>, String> {
        for (i, &a) in args.iter().enumerate() {
            if args[..i].contains(&a) {
                return Err("duplicate compute resource, reuse one argument".into());
            }
            if let Argument::Sample(v) = a
                && (v.texture().mip_level_count() != 1 || v.texture().depth_or_array_layers() != 1)
            {
                return Err("expected a single-view compute sample".into());
            }
        }
        let key = args.map(Argument::kind);
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| "compute graph cache poisoned")?;
        let layout = match cache.iter().find(|p| p.key == key) {
            Some(p) => p.clone(),
            None => {
                let p = Arc::new(self.compile(key)?);
                cache.truncate(7);
                cache.push_front(p.clone());
                p
            }
        };
        Ok(Invocation {
            chain: self,
            layout,
            args,
        })
    }
}

impl<const R: usize, const N: usize> Invocation<'_, R, N> {
    fn trace(&self, uses: impl IntoIterator<Item = (usize, Access)>) {
        if !capturing() {
            return;
        }
        for (i, access) in uses {
            match self.args[i] {
                Argument::Buffer(b) => compute_buffers([(b, access)]),
                Argument::Parameters(p) => compute_buffers([(p.buffer(), access)]),
                Argument::Sample(view) => sample_images([view]),
            }
        }
    }
    pub fn record(
        &self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        label: &str,
        merge: bool,
        ops: [Launch<'_>; N],
    ) {
        self.record_cached(d, enc, label, merge, ops, None)
    }
    pub fn record_cached(
        &self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        label: &str,
        merge: bool,
        ops: [Launch<'_>; N],
        groups: Option<&mut KernelGroups<N>>,
    ) {
        observe(self.chain.scope, &self.layout.plan);
        if crate::viewport_gpu_timing::deferred::accepts(enc) {
            self.defer(d, enc, label, merge, ops, groups);
            return;
        }
        let groups: [_; N] = std::array::from_fn(|i| {
            let stage = &self.chain.stages[i];
            let entries: [_; R] = std::array::from_fn(|j| {
                let (binding, id) = stage.bindings.get(j).copied().unwrap_or((0, 0));
                wgpu::BindGroupEntry {
                    binding,
                    resource: self.args[id].binding(),
                }
            });
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(stage.label),
                layout: ops[i].layout,
                entries: &entries[..stage.bindings.len()],
            })
        });
        let command = |i: usize| Dispatch {
            pipeline: ops[i].pipeline,
            groups: std::slice::from_ref(&groups[i]),
            grid: ops[i].grid,
        };
        if merge {
            self.trace(
                self.layout
                    .effects
                    .iter()
                    .enumerate()
                    .filter_map(|(i, a)| a.map(|a| (i, a))),
            );
            // The plan is validated as a single compute-only group at preparation.
            if self
                .layout
                .batch
                .encode_compute(enc, label, true, command)
                .is_ok()
            {
                return;
            }
        }
        for p in &self.layout.plan.passes {
            self.trace(p.uses.iter().map(|u| (u.resource.0, u.access)));
            dispatches(enc, &p.name, [command(p.index)]);
        }
        event(|| {
            serde_json::json!({"type":"batch","logical":N,"physical":N,"compute":N,
            "passes":self.chain.stages.iter().map(|k|k.label).collect::<Vec<_>>()})
        });
    }

    fn defer(
        &self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        label: &str,
        merge: bool,
        ops: [Launch<'_>; N],
        mut cache: Option<&mut KernelGroups<N>>,
    ) {
        use crate::viewport_gpu_timing::{compute_pass, deferred};
        // Layout construction already proved this is one compute-only
        // batch. A split trial reserves one timestamp pair per dispatch.
        for batch in self
            .layout
            .plan
            .passes
            .chunks(if merge { N.max(1) } else { 1 })
        {
            let _part = (!merge).then(|| deferred::split(batch[0].index, N));
            if merge {
                self.trace(
                    self.layout
                        .effects
                        .iter()
                        .enumerate()
                        .filter_map(|(i, a)| a.map(|a| (i, a))),
                );
            } else {
                self.trace(batch[0].uses.iter().map(|u| (u.resource.0, u.access)));
            }
            let mut pass = compute_pass(
                enc,
                &wgpu::ComputePassDescriptor {
                    label: Some(if merge { label } else { &batch[0].name }),
                    timestamp_writes: None,
                },
            );
            for task in batch {
                let kernel = &self.chain.stages[task.index];
                let op = &ops[task.index];
                let make = || {
                    let entries = kernel
                        .bindings
                        .iter()
                        .map(|&(binding, id)| {
                            let arg = match self.args[id] {
                                Argument::Buffer(b) => Bound::Buffer(b.clone()),
                                Argument::Sample(t) => Bound::Sample(t.clone()),
                                Argument::Parameters(p) => Bound::Parameters(p.clone()),
                            };
                            (binding, arg)
                        })
                        .collect();
                    Arc::new(KernelGroup {
                        device: d.clone(),
                        layout: op.layout.clone(),
                        label: kernel.label,
                        entries,
                        materialized: OnceLock::new(),
                    })
                };
                let group = if let Some(groups) = cache.as_deref_mut() {
                    let last = &mut groups[task.index];
                    if let Some(hit) = last
                        .as_ref()
                        .filter(|g| g.matches(d, op, kernel, &self.args))
                    {
                        hit.clone()
                    } else {
                        let fresh = make();
                        *last = Some(fresh.clone());
                        fresh
                    }
                } else {
                    make()
                };
                pass.set_pipeline(op.pipeline);
                pass.set_kernel_group(group);
                let [x, y, z] = op.grid;
                pass.dispatch_workgroups(x, y, z);
            }
        }
        event(|| {
            serde_json::json!({"type":"batch","logical":N,"physical":if merge {1}else{N},"compute":N,
            "late_bindings":true,"passes":self.chain.stages.iter().map(|k|k.label).collect::<Vec<_>>()})
        });
    }
}
#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_kernel_dropped_packets_never_allocate_parameters() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::viewport_gpu_timing::deferred;
    let r = tests::renderer()?;
    let d = &r.device;
    const SOURCE: &str = r#"
        @group(0) @binding(1) var<uniform> params: vec4u;
        @group(0) @binding(4) var<storage,read_write> result: array<u32>;
        @compute @workgroup_size(1) fn copy() {result[0]=params.y;}
    "#;
    let chain = ComputeChain::new(
        "late binding",
        || SOURCE.into(),
        ["params", "result"],
        [Kernel {
            label: "copy parameter",
            entry: "copy",
            bindings: &[(1, 0), (4, 1)],
        }],
    );
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        label: None,
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("copy"),
        compilation_options: Default::default(),
        cache: None,
    });
    let layout = pipeline.get_bind_group_layout(0);
    let output = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let params = Parameters::new(
        d,
        "lazy uniform",
        [1u32, 913, 3, 4]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect(),
    );
    let mut cached = [None];
    let mut build = |args: [Argument<'_>; 2]| -> Result<_, String> {
        let job = chain.prepare(args)?;
        let mut encoder = d.create_command_encoder(&Default::default());
        let scope = deferred::Scope::start(d, &mut encoder, true, false).ok_or("missing scope")?;
        {
            let _stage = deferred::phase("late kernel");
            job.record_cached(
                d,
                &mut encoder,
                "late kernel",
                true,
                [Launch {
                    pipeline: &pipeline,
                    layout: &layout,
                    grid: [1; 3],
                }],
                Some(&mut cached),
            );
        }
        Ok((
            scope.take(),
            cached[0].as_ref().ok_or("missing cached group")?.clone(),
        ))
    };
    let args = [Argument::Parameters(&params), Argument::Buffer(&output)];
    let (dropped, first) = build(args)?;
    drop(dropped);
    assert!(params.0.buffer.get().is_none());
    assert!(first.materialized.get().is_none());
    let (work, second) = build(args)?;
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(work.len(), 1);
    assert!(params.0.buffer.get().is_none());
    let cmds = work
        .into_iter()
        .map(deferred::Packet::finish)
        .collect::<Vec<_>>();
    assert!(params.0.buffer.get().is_some());
    assert!(first.materialized.get().is_some());
    let (_, warm) = build(args)?;
    assert!(Arc::ptr_eq(&first, &warm));
    // The same descriptor on a different buffer must never retarget an
    // earlier packet. Changing any uniform byte must invalidate the key.
    let other = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let (_, changed) = build([args[0], Argument::Buffer(&other)])?;
    assert!(!Arc::ptr_eq(&first, &changed));
    let mut inputs = params.0.bytes.clone();
    assert!(params.matches(d, &inputs));
    inputs[4] ^= 1;
    assert!(!params.matches(d, &inputs));
    let changed_params = Parameters::new(d, "different data", inputs);
    let (_, replacement) = build([
        Argument::Parameters(&changed_params),
        Argument::Buffer(&other),
    ])?;
    assert!(!Arc::ptr_eq(&changed, &replacement));
    assert!(changed_params.0.buffer.get().is_none());
    let staging = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(&output, 0, &staging, 0, 4);
    r.queue.submit(cmds.into_iter().chain([enc.finish()]));
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    assert_eq!(
        &staging.slice(..).get_mapped_range()?[..],
        &913u32.to_ne_bytes()
    );
    staging.unmap();
    Ok(())
}

#[test]
fn rdg_kernel_storage_effects_follow_binding_numbers_and_sizes() -> Result<(), String> {
    const WGSL: &str = r#"
        @group(0) @binding(3) var<storage, read_write> data:array<u32>;
        @group(0) @binding(6) var<storage, read_write> result_words:array<u32>;
        @compute @workgroup_size(1) fn seed(){data[0]=2u;}
        @compute @workgroup_size(1) fn use_seed(){result_words[0]=data[0]*2u;}
    "#;
    let valid = ComputeChain::new(
        "two-stage region",
        || WGSL.to_owned(),
        ["input", "output"],
        [
            Kernel {
                label: "seed",
                entry: "seed",
                bindings: &[(3, 0)],
            },
            Kernel {
                label: "consume",
                entry: "use_seed",
                bindings: &[(6, 1), (3, 0)],
            },
        ],
    );
    let key = [Kind::Buffer { bytes: 4 }; 2];
    let region = valid.compile(key)?;
    assert_eq!(region.plan.passes[1].dependencies, [0]);
    assert_eq!(region.effects, [Some(Access::StorageWrite); 2]);
    assert_eq!(region.batch.physical_count(), 1);
    assert!(valid.compile([key[0], Kind::Buffer { bytes: 2 }]).is_err());
    for bindings in [&[(6, 1), (3, 3)][..], &[(6, 1), (6, 0)], &[(8, 1), (3, 0)]] {
        let invalid = ComputeChain::new(
            "invalid",
            || WGSL.to_owned(),
            ["input", "output"],
            [Kernel {
                label: "bad",
                entry: "use_seed",
                bindings,
            }],
        );
        assert!(invalid.compile(key).is_err());
    }
    Ok(())
}
