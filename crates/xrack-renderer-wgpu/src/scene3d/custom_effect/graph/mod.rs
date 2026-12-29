//! Joint scheduling and transient attachment allocation for frame-local
//! effects. No wgpu handles or borrowed shader sources enter the compiler.
use super::*;
use crate::scene3d::xrs_compile::{self, Slot};
use std::sync::Arc;
use xrg_plans::graph::{
    Backend, Op, RenderGraph,
    images::{ImageDesc, ImagePlan},
};

mod spatial;
use crate::viewport_gpu_timing::profile::Probe;
use spatial::{Feedback, KernelProgram, Policy, Variants};
const PLAN_LIMIT: usize = 16;
type TextureClass = ([u32; 2], wgpu::TextureFormat);

#[derive(Clone, PartialEq, Eq, Hash)]
struct PassKey {
    desc: ImageDesc,
    inputs: Vec<usize>,
    effect: Option<Arc<str>>,
    grid: Option<([u32; 2], bool)>,
}

#[derive(Hash, PartialEq, Eq)]
struct Kernel<'a> {
    source: &'a str,
    strength: u32,
    parameters: [u32; 3],
    reads_original: bool,
    // Include holes in the binding table, not just resolved image IDs.
    buffers: Vec<(BufferSampling, bool)>,
}

struct Region {
    passes: Vec<PassKey>,
    textures: Vec<TextureClass>,
}
impl Region {
    fn describe(list: &EffectList<'_>, size: [u32; 2], formats: OutputFormats) -> Option<Self> {
        let chain = list.chain?;
        if chain.passes().len() < 2
            || !chain.history_writers().is_empty()
            || chain.uses_effect_clock()
        {
            return None;
        }
        let mut kernels = HashMap::new();
        let mut classes = HashMap::new();
        let mut passes = Vec::with_capacity(chain.passes().len());
        let mut textures = Vec::with_capacity(chain.passes().len());
        for (index, p) in list.passes().enumerate() {
            if p.depth
                || p.surface
                || p.uniforms.is_some()
                || needs_effect_camera(p.source)
                || has_effect_vertex(p.source)
            {
                return None;
            }
            let route = chain.route(index);
            let input = match route.map(|r| r.input).unwrap_or(Input::Previous) {
                Input::Previous => index.checked_sub(1),
                Input::Original => None,
                Input::Named(id) => Some(id),
            };
            let mut inputs: Vec<_> = input.into_iter().collect();
            let mut buffers = Vec::new();
            if let Some(route) = route {
                for b in &route.buffers {
                    let present = match b.source.as_ref() {
                        Some(BufferSource::Current(id)) => {
                            inputs.push(*id);
                            true
                        }
                        None => false,
                        _ => return None,
                    };
                    buffers.push((b.sampling, present));
                }
            }
            let kernel = Kernel {
                source: p.source,
                strength: p.strength.to_bits(),
                parameters: p.parameters.map(f32::to_bits),
                reads_original: input.is_none(),
                buffers,
            };
            let texture = (effect_size(size, p.scale), formats.sampled(p.format));
            let next = u32::try_from(index + 1).ok()?;
            // Intern exact values locally, including bitwise float identity.
            // The cache only needs the partition into equivalence classes.
            let desc = ImageDesc {
                kernel: *kernels.entry(kernel).or_insert(next),
                storage: *classes.entry(texture).or_insert(next),
            };
            passes.push(PassKey {
                desc,
                inputs,
                effect: None,
                grid: None,
            });
            textures.push(texture);
        }
        Some(Self { passes, textures })
    }
}

fn compile(passes: &[PassKey], backend: Backend, trace: bool) -> Result<Arc<ImagePlan>, String> {
    plan(passes, backend, trace, &vec![false; passes.len()])
}

fn plan(
    passes: &[PassKey],
    backend: Backend,
    trace: bool,
    pointwise: &[bool],
) -> Result<Arc<ImagePlan>, String> {
    let mut graph = RenderGraph::default();
    let mut ids = Vec::with_capacity(passes.len());
    let mut descs = Vec::with_capacity(passes.len());
    for (index, p) in passes.iter().enumerate() {
        let inputs = p
            .inputs
            .iter()
            .map(|&id| ids.get(id).copied().ok_or("invalid effect input"))
            .collect::<Result<Vec<_>, _>>()?;
        ids.push(graph.add(format!("effect{index}"), Op::Raster, &inputs)?);
        descs.push(p.desc);
    }
    graph.output(*ids.last().ok_or("empty effect graph")?)?;
    let (plan, t) = graph.plan_local_images(&descs, pointwise, backend, trace)?;
    if trace {
        eprintln!(
            "{}xrg-effects backend={backend:?} declared={} draws={} slots={} ns={}",
            t.dump,
            passes.len(),
            plan.tasks,
            plan.slots,
            t.total_ns
        );
    }
    Ok(Arc::new(plan))
}

pub(super) struct Joined {
    program: KernelProgram,
    pub stages: Vec<usize>,
}
impl Joined {
    pub fn append_uniforms(&self, bytes: &mut Vec<u8>, chain: &Chain) {
        for &stage in &self.stages {
            let pass = &chain.passes()[stage];
            let [x, y, z] = pass.parameters;
            append_floats(bytes, [x, y, z, pass.strength]);
        }
    }
}

#[derive(Clone)]
struct Compiled {
    schedule: Arc<ImagePlan>,
    programs: Arc<HashMap<usize, Joined>>,
}

// Keep the general DAG planner in charge of fan-out, aliases and exports.
// For a verified homogeneous linear chain, alternate two storage classes at
// cost cuts. The Rust and MLIR planners then preserve the same boundaries,
// and non-overlapping outputs two groups apart can still reuse a slot.
fn budgeted_plan(
    device: &wgpu::Device,
    passes: &[PassKey],
    backend: Backend,
    trace: bool,
    eligible: &[bool],
    effects: &[Option<&xrg_plans::graph::naga_ir::PointEffect>],
    raster_only: bool,
) -> Result<Arc<ImagePlan>, String> {
    if passes.len() < 2
        || passes[0].desc.storage == 0
        || !passes[0].inputs.is_empty()
        || passes.iter().enumerate().any(|(i, p)| {
            !eligible[i]
                || p.desc.storage != passes[0].desc.storage
                || i > 0 && p.inputs.as_slice() != [i - 1]
        })
    {
        return plan(passes, backend, trace, eligible);
    }
    let costs: Vec<_> = effects
        .iter()
        .map(|p| p.map(|p| (p.cost(), p.offsets().len())))
        .collect();
    let lanes = device
        .limits()
        .max_compute_invocations_per_workgroup
        .min(256);
    let (widths, _) =
        xrg_plans::graph::images::fusion_widths(&costs, raster_only, u64::from(lanes));
    if widths[0] == passes.len() {
        return plan(passes, backend, trace, eligible);
    }
    let mut keys = passes.to_vec();
    let mut first = 0;
    let mut storage = 1;
    while first < keys.len() {
        let end = first + widths[first];
        for key in &mut keys[first..end] {
            key.desc.storage = storage;
        }
        storage = 3 - storage;
        first = end;
    }
    plan(&keys, backend, trace, eligible)
}

fn prepare(
    device: &wgpu::Device,
    passes: &[PassKey],
    backend: Backend,
    trace: bool,
) -> Result<Compiled, String> {
    use xrg_plans::graph::naga_ir::{PointEffect, fuse_effects};
    let plain = || {
        compile(passes, backend, trace).map(|schedule| Compiled {
            schedule,
            programs: Arc::default(),
        })
    };
    if !passes.iter().any(|p| p.effect.is_some()) {
        return plain();
    }
    let mut unique = HashMap::new();
    // The same WGSL can appear twice with different blend strengths. Only
    // specialize when the plan key already contains the unit-strength proof.
    let identity = |p: &PassKey| p.grid.is_some_and(|(_, full)| full);
    for pass in passes {
        let Some(source) = pass.effect.as_deref() else {
            continue;
        };
        let full = identity(pass);
        unique.entry((source, full)).or_insert_with(|| {
            let input = shader(source, DepthInput::None, 0, 0, ShaderTextureKinds::PLANAR);
            PointEffect::parse(&input)
                .map(|effect| if full { effect.full_strength() } else { effect })
                .inspect_err(|error| {
                    if trace {
                        eprintln!("xrs-materialize {error}");
                    }
                })
                .ok()
        });
    }
    let parts: Vec<_> = passes
        .iter()
        .map(|p| {
            p.effect
                .as_deref()
                .and_then(|s| unique.get(&(s, identity(p)))?.as_ref())
        })
        .collect();
    let eligible: Vec<_> = parts.iter().map(Option::is_some).collect();
    let schedule = budgeted_plan(device, passes, backend, trace, &eligible, &parts, true)?;
    let mut programs = HashMap::new();
    for &id in &schedule.order {
        if schedule.previous[id.index()].is_none() {
            continue;
        }
        let stages: Vec<_> = schedule.stages(id).into_iter().map(|v| v.index()).collect();
        let link = || -> Result<Program, String> {
            let effects = stages
                .iter()
                .map(|&i| parts[i].ok_or("missing effect body"))
                .collect::<Result<Vec<_>, _>>()?;
            let fused = fuse_effects(
                &effects,
                device.adapter_info().backend == wgpu::Backend::Metal,
                trace,
            )?;
            if trace {
                eprintln!(
                    "// XRS effects {stages:?}\n{}// XRS fused\n{}",
                    fused.before, fused.after
                );
            }
            Program::from_shader(
                device,
                "",
                (DepthInput::None, false),
                0,
                (0, ShaderTextureKinds::PLANAR),
                HDR_FORMAT,
                wgpu::ShaderSource::Naga(Cow::Owned(fused.module)),
            )
        };
        match link() {
            Ok(program) => {
                programs.insert(
                    id.index(),
                    Joined {
                        program: KernelProgram::Draw(program),
                        stages,
                    },
                );
            }
            Err(error) => {
                // No texture or draw has been issued. Replan with all original
                // materialization points intact on any backend validation error.
                tracing::warn!(%error,"XRS effect fusion fallback");
                return plain();
            }
        }
    }
    Ok(Compiled {
        schedule,
        programs: Arc::new(programs),
    })
}

struct Entry {
    key: Arc<[PassKey]>,
    slot: Slot<Variants>,
    serial: u64,
    published: bool,
}

pub(super) struct Planner {
    backend: Option<Backend>,
    automatic_features: bool,
    fuse: bool,
    policy: Policy,
    budget: u64,
    feedback: Feedback,
    background: bool,
    trace: bool,
    entries: VecDeque<Entry>,
}

impl Default for Planner {
    fn default() -> Self {
        let mode = crate::optimization::setting("XRACK_XRG_EFFECTS");
        let automatic_features = matches!(mode, Err(std::env::VarError::NotPresent));
        let policy = match mode.as_deref() {
            Ok("raster") => Policy::Raster,
            Ok("tile") => Policy::Tile,
            Ok("auto") => Policy::Auto,
            Ok("tune") => Policy::Tune,
            _ if automatic_features && crate::rdg::adaptive() => Policy::Tune,
            _ if automatic_features => Policy::Auto,
            _ => Policy::Point,
        };
        Self {
            policy,
            automatic_features,
            feedback: Feedback::new(),
            budget: std::env::var("XRACK_XRG_EFFECT_BUDGET")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX),
            fuse: mode.as_deref() == Ok("fuse") || policy != Policy::Point,
            backend: match mode.as_deref() {
                Ok("mlir" | "fuse" | "raster" | "tile" | "auto" | "tune") => Some(Backend::Mlir),
                Ok("rust") => Some(Backend::Rust),
                _ => None,
            },
            background: xrs_compile::background(),
            trace: std::env::var_os("XRACK_XRG_DUMP").is_some(),
            entries: VecDeque::new(),
        }
    }
}

impl Planner {
    pub(super) fn fallback(&self, feature: bool) -> &'static str {
        if self.backend.is_none() && !(feature && self.automatic_features) {
            "sequential policy"
        } else if self.background {
            "background plan unavailable"
        } else {
            "incompatible image graph"
        }
    }
    pub(super) fn route(&self) -> &'static str {
        if self.backend == Some(Backend::Rust) {
            "xrg-rust"
        } else {
            "xrg-mlir"
        }
    }
    pub(super) fn calibration_slots(&self) -> usize {
        self.feedback.calibration_slots
    }

    fn schedule(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        backend: Backend,
        key: Vec<PassKey>,
        textures: &[TextureClass],
        stats: &mut EffectStats,
    ) -> Option<(Compiled, Option<Probe>)> {
        let trace = self.trace;
        let policy = self.policy;
        let entry = self
            .entries
            .iter()
            .position(|e| e.key.as_ref() == key)
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry {
                serial: if policy == Policy::Tune {
                    spatial::signature(&key)
                } else {
                    0
                },
                key: key.into(),
                slot: Slot::default(),
                published: false,
            });
        self.entries.push_front(entry);
        self.entries.truncate(PLAN_LIMIT);
        let entry = self.entries.front_mut()?;
        let result = entry.slot.request(self.background, || {
            let passes = entry.key.clone();
            let device = device.clone();
            move || Variants::build(&device, &passes, backend, policy, trace)
        })?;
        if !entry.published {
            stats.pipelines += result.pipelines();
            entry.published = true;
        }
        self.feedback.select(
            device,
            queue,
            result,
            textures,
            policy,
            entry.serial,
            self.budget,
            trace,
        )
    }
}

pub(super) struct Frame {
    pub probe: Option<Probe>,
    pub schedule: Arc<ImagePlan>,
    pub programs: Arc<HashMap<usize, Joined>>,
    pub textures: Vec<Attachment>,
}
impl Frame {
    pub fn image(&self, i: usize) -> Option<&Attachment> {
        self.textures
            .get(self.schedule.bindings.get(i)?.as_ref()?.slot?)
    }
}

impl Effects {
    pub(super) fn trim_graph_pool(&mut self) {
        if (self.graph.backend.is_none() && self.graph.entries.is_empty())
            || self.graph.budget == u64::MAX
        {
            return;
        }
        let mut room = self.graph.budget;
        self.outputs.retain(|a| {
            let bytes = texture_bytes(a.size, a.view.texture().format());
            if bytes > room {
                return false;
            }
            room -= bytes;
            true
        });
    }
    pub(super) fn plan_effects(
        &mut self,
        ctx: &GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        list: &EffectList<'_>,
        original: &wgpu::TextureView,
        (leases, final_target): (&DisplayLeases, Option<&Attachment>),
        capacity: usize,
        stats: &mut EffectStats,
    ) -> Option<Frame> {
        // Opt in only registered, validated image graphs. Existing authored
        // effects keep their default path and explicit overrides still win.
        if list.compiled.is_some() {
            return None;
        }
        let backend = self
            .graph
            .backend
            .or_else(|| (list.feature && self.graph.automatic_features).then_some(Backend::Mlir))?;
        let mut region = Region::describe(list, ctx.size, self.formats)?;
        if let Some(target) = final_target {
            if target.view.texture() == original.texture()
                || target.view.texture() != ctx.target.texture()
                || region.textures.last() != Some(&(target.size, target.view.texture().format()))
            {
                return None;
            }
            region.passes.last_mut()?.desc.storage = 0;
        }
        let chain = list.chain?;
        if self.graph.fuse {
            for (i, key) in region.passes.iter_mut().enumerate() {
                let source = &chain.passes()[i].source;
                if region.textures[i].1 == HDR_FORMAT
                    && key.desc.storage != 0
                    && chain.route(i).is_none_or(|r| r.buffers.is_empty())
                    && effect_uniform_fields(source).is_empty()
                {
                    key.effect = Some(Arc::clone(source));
                    if self.graph.policy != Policy::Point {
                        let size = key.inputs.first().map_or(
                            [original.texture().width(), original.texture().height()],
                            |&dep| region.textures[dep].0,
                        );
                        if size == region.textures[i].0
                            && original.texture().mip_level_count() == 1
                            && original.texture().sample_count() == 1
                        {
                            let params = chain.passes()[i].parameters;
                            // A size divisor and a parameter read are both required for
                            // a parameter-dependent tap. This is a cache discriminator;
                            // Naga still proves every coordinate on the worker.
                            key.grid = Some((
                                if source.contains("scene_effect_parameters")
                                    && (source.contains("scene_size")
                                        || source.contains("scene_input_size"))
                                {
                                    [params[0].to_bits(), params[1].to_bits()]
                                } else {
                                    [0; 2]
                                },
                                chain.passes()[i].strength == 1.,
                            ));
                        }
                    }
                }
            }
        }
        let (Compiled { schedule, programs }, probe) = self.graph.schedule(
            ctx.device,
            queue,
            backend,
            region.passes,
            &region.textures,
            stats,
        )?;
        // Validate live programs before recording anything. A rejected shader
        // may change which draw is "previous" in the sequential renderer.
        let mut targets = Vec::with_capacity(schedule.slots);
        for id in &schedule.order {
            let i = id.index();
            let p = EffectSettings::from_pass(&chain.passes()[i]);
            let texture = region.textures[i];
            let count = chain.route(i).map_or(0, |r| r.buffers.len());
            if !programs.contains_key(&i) {
                let program = effect_program(
                    &mut self.pipelines,
                    ctx.device,
                    ShaderInput::Authored(p.source),
                    (DepthInput::None, false),
                    (count, 0, ShaderTextureKinds::PLANAR),
                    texture.1,
                    capacity,
                    stats,
                )?;
                if !program.uniforms.is_empty() {
                    return None;
                }
            }
            let Some(slot) = schedule.bindings[i]?.slot else {
                if i + 1 == chain.passes().len() && final_target.is_some() {
                    continue;
                }
                return None;
            };
            if slot == targets.len() {
                targets.push((texture, false));
            }
            if targets.get(slot)?.0 != texture {
                return None;
            }
            targets[slot].1 |= programs.get(&i).is_some_and(|p| p.fragment().is_none());
        }
        if targets.len() != schedule.slots {
            return None;
        }
        // Remove each allocation from the free list once per graph. This also
        // keeps two overlapping intervals out of the same physical texture.
        let textures = targets
            .into_iter()
            .map(|((size, format), storage)| {
                let mut usage =
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
                if storage {
                    usage |= wgpu::TextureUsages::STORAGE_BINDING;
                }
                let reuse = self.outputs.iter().position(|a| {
                    a.size == size
                        && a.view.texture().usage().contains(usage)
                        // Keep the raster baseline on normal render targets.
                        // Storage-capable textures can change Metal pass costs.
                        && (self.graph.policy != Policy::Tune ||
                            a.view.texture().usage().contains(wgpu::TextureUsages::STORAGE_BINDING) == storage)
                        && a.view.texture().format() == format
                        && a.view.texture() != original.texture()
                        && a.view.texture() != ctx.target.texture()
                        && !leases.contains(&a.view)
                });
                reuse
                    .and_then(|i| self.outputs.remove(i))
                    .unwrap_or_else(|| {
                        stats.allocations += 1;
                        stats.allocated_bytes += texture_bytes(size, format);
                        Attachment {
                            size,
                            view: attachment_view(
                                ctx.device,
                                size,
                                format,
                                1,
                                usage,
                                "XRG transient image",
                            ),
                        }
                    })
            })
            .collect();
        Some(Frame {
            probe,
            schedule,
            textures,
            programs,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
