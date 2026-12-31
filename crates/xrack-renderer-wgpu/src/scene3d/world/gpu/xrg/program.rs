//! Device bindings for the XRS AOT module. Grid parameters and history are
//! always owned by GpuWorld. Only the active experiment allocates caches.
use super::*;
use xrg_plans::Kernel;
use xrg_plans::model::{Decision, Layout, Model, Policy};

fn buffer(d: &Device, name: &str, bytes: u64) -> Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(name),
        size: bytes,
        usage: Use::STORAGE,
        mapped_at_creation: false,
    })
}

pub(super) fn policy() -> Option<Policy> {
    static POLICY: OnceLock<Option<Policy>> = OnceLock::new();
    *POLICY.get_or_init(|| {
        if crate::optimization::world_live() {
            return Some(Policy::Temporal);
        }
        crate::optimization::setting("XRACK_XRG")
            .ok()
            .and_then(|s| Policy::parse(&s))
    })
}

pub(in super::super) fn scratch(d: &Device, bounces: u32, seed: &Buffer) -> Result<[Buffer; 2]> {
    let mut slots = 2;
    let mut bytes = seed.size();
    if let Some(policy) = policy() {
        let layout = Layout::new(bounces, bytes / 16, 1)?.for_policy(policy);
        slots = layout.slots;
        bytes = layout.rgb_bytes;
    }
    // Unused fields in the old encoder hold a handle, never an allocation.
    // No generated stencil binds an absent slot.
    Ok(std::array::from_fn(|i| {
        if i < slots {
            buffer(d, ["Probe A", "Probe B"][i], bytes)
        } else {
            seed.clone()
        }
    }))
}

pub(super) struct Engine {
    solids_class: usize,
    model: Model,
    decision: Decision,
    module: crate::rdg::ComputeModule,
    program: &'static xrg_plans::graph::shader::Program,
    device: Device,
    common: BTreeMap<u32, Buffer>,
    scratch: [Buffer; 2],
    kernels: BTreeMap<(&'static str, Option<usize>, Option<usize>), Compute>,
    dispatches: u32,
}

impl Engine {
    pub fn new(d: &Device, policy: Policy, bounces: u32, b: Bindings<'_>) -> Result<Self> {
        let layout = Layout::new(
            bounces,
            b.injection.size() / 16,
            (b.history.size() / b.injection.size()) as u8,
        )?
        .for_policy(policy);
        let budget = match std::env::var("XRACK_XRG_CACHE_BYTES") {
            Ok(s) => s.parse::<u64>().map_err(|_| "invalid XRG cache size")?,
            Err(_) => 32 * 1024 * 1024,
        };
        const LIBRARY: &str = concat!(
            include_str!("../../shared.wgsl"),
            "\n",
            include_str!("../../visibility.wgsl"),
            "\n",
            include_str!("../../radiance.wgsl")
        );
        use xrg_plans::graph::shader as probes;
        static MODULES: [OnceLock<std::result::Result<probes::Program, String>>; 4] =
            [const { OnceLock::new() }; 4];
        let live = crate::optimization::world_live();
        let aligned = policy == Policy::Aligned;
        let slot = usize::from(aligned) + 2 * usize::from(live);
        let program = MODULES[slot]
            .get_or_init(|| {
                probes::compile(LIBRARY, aligned, live).or_else(|error| {
                    if !live || std::env::var_os("XRACK_XRG").is_some() {
                        return Err(error);
                    }
                    tracing::warn!(%error, "using offline probe kernels");
                    probes::compile(LIBRARY, aligned, false)
                })
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let module = crate::rdg::ComputeModule::new(
            d,
            wgpu::ShaderModuleDescriptor {
                label: Some("XRS probe kernels"),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Borrowed(&program.module)),
            },
        );
        let common = [
            (0, b.uniforms),
            (1, b.lights),
            (2, b.solids),
            (3, b.injection),
            (6, b.history),
            (7, b.actors),
            (11, b.voxels),
        ]
        .into_iter()
        .map(|(id, b)| (id, b.clone()))
        .collect();
        Ok(Self {
            solids_class: 0,
            model: Model::new(policy, layout, budget),
            decision: Decision::default(),
            module,
            program,
            device: d.clone(),
            common,
            scratch: [b.ping.clone(), b.pong.clone()],
            kernels: BTreeMap::new(),
            dispatches: 0,
        })
    }

    pub fn begin(&mut self, solids: usize, active: u8, full: u8, invalid: u8) {
        self.solids_class = solids.next_power_of_two();
        self.dispatches = 0;
        self.decision = self.model.choose(solids, active, full, invalid);
        if active == 0 {
            return;
        }
        let layout = self.model.layout;
        let material = self.decision.material;
        // Stable allocations in steady state. Release references held by bind
        // groups too when the budget no longer permits both kinds of cache.
        if material
            && layout.solution_bytes + layout.rgb_bytes > self.model.budget
            && self.common.remove(&12).is_some()
        {
            self.kernels
                .retain(|(name, _, _), _| !name.starts_with("xrs_record") && *name != "xrs_replay");
        }
        if material {
            self.common
                .entry(8)
                .or_insert_with(|| buffer(&self.device, "XRS material", layout.rgb_bytes));
        } else if layout.solution_bytes + layout.rgb_bytes > self.model.budget
            && self.common.remove(&8).is_some()
        {
            self.kernels
                .retain(|(name, _, _), _| !name.ends_with("_cached"));
        }
        if self.decision.record != 0 {
            self.common.entry(12).or_insert_with(|| {
                buffer(
                    &self.device,
                    "XRS unblended irradiance",
                    layout.solution_bytes,
                )
            });
        }
    }

    fn dispatch(
        &mut self,
        pass: &mut crate::viewport_gpu_timing::RecordedComputePass<'_>,
        kind: Kernel,
        input: Option<usize>,
        output: Option<usize>,
        [x, y, z]: [u32; 3],
        cached: bool,
    ) -> Result<()> {
        let first =
            input.is_none() && matches!(kind, Kernel::Step | Kernel::Finish | Kernel::Record);
        let (name, roles) = self
            .program
            .resolve(kind, first, cached)
            .ok_or("missing XRS kernel")?;
        let key = (name, input, output);
        let kernel = match self.kernels.entry(key) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let mut entries = Vec::with_capacity(roles.len());
                for &role in roles {
                    let resource = match role {
                        9 => input.and_then(|i| self.scratch.get(i)),
                        10 => output.and_then(|i| self.scratch.get(i)),
                        _ => self.common.get(&role),
                    }
                    .ok_or_else(|| format!("missing XRS binding {role} for {name}"))?;
                    entries.push((role, resource));
                }
                e.insert(Compute::new(&self.device, &self.module, name, &[&entries]))
            }
        };
        pass.set_pipeline(&kernel.pipeline);
        pass.set_bind_group(0, &kernel.groups[0], &[]);
        pass.dispatch_workgroups(x, y, z);
        self.dispatches += 1;
        Ok(())
    }

    pub fn level(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        level: u8,
        grid: [u32; 3],
        steps: u32,
        slots: Option<&[usize]>,
    ) -> Result<()> {
        let bit = 1 << level;
        let replay = self.decision.replay & bit != 0;
        let record = self.decision.record & bit != 0;
        // Changing how the same material is evaluated must not invalidate or
        // re-enable temporal replay, allocate extra scratch or change bounces.
        let trial = if self.decision.material
            && !replay
            && steps > 1
            && self.model.policy != Policy::Generated
        {
            crate::specialization::Family::new(
                "probe GI",
                1,
                ("stored material", true),
                ("recompute", false),
            )
            .measure(
                [grid[0], grid[1]],
                (
                    grid[2],
                    level,
                    steps,
                    self.solids_class,
                    record,
                    self.model.layout.rgb_bytes,
                    self.model.policy == Policy::Aligned,
                ),
                [1, 1, 0],
            )
        } else {
            None
        };
        let cached = trial.as_ref().map_or(self.decision.material, |s| s.value);
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            enc,
            &wgpu::ComputePassDescriptor {
                label: Some("inject"),
                timestamp_writes: None,
            },
        );
        if replay {
            return self.dispatch(&mut pass, Kernel::Replay, None, None, grid, false);
        }
        self.dispatch(&mut pass, Kernel::Seed, None, None, grid, cached)?;
        let outputs = slots.unwrap_or(self.model.layout.outputs);
        if outputs.len() + 1 != steps as usize {
            return Err("stale XRS layout".into());
        }
        let mut previous = None;
        for &dest in outputs {
            self.dispatch(&mut pass, Kernel::Step, previous, Some(dest), grid, cached)?;
            previous = Some(dest);
        }
        let kind = if record {
            Kernel::Record
        } else {
            Kernel::Finish
        };
        self.dispatch(&mut pass, kind, previous, None, grid, cached)?;
        drop(pass);
        if let Some(probe) = trial.and_then(|s| s.probe) {
            probe.finish(enc);
        }
        if record {
            self.model.recorded(bit);
        }
        Ok(())
    }

    pub fn trace(&self) {
        let scratch = self.model.layout.transient() + self.common.get(&8).map_or(0, Buffer::size);
        let persistent = self.common.get(&12).map_or(0, Buffer::size);
        eprintln!(
            "xrs-plan,{scratch},{persistent},{},{},{},{}",
            self.dispatches,
            self.decision.record,
            self.decision.replay,
            u8::from(self.decision.material)
        );
    }
}
