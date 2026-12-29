//! Compute kernels that use the same resources through multiple dispatches.
//! Keep reflection, graph uses and bind groups tied to a single mapping.
//! The device-independent cache holds descriptors. It never retains GPU handles.
use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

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
}
impl<'a> Argument<'a> {
    fn kind(self) -> Kind {
        match self {
            Self::Buffer(b) => Kind::Buffer { bytes: b.size() },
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
        observe(self.chain.scope, &self.layout.plan);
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
